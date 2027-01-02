//! Host-owned and mediated `Store` parity helpers for [`ExtensionStoreAdapter`].
//!
//! Every untrusted payload returned by QuickJS (`store.wishlist_ids`,
//! `store.rescan_local`, `store.client_action`, `store.launch_options`,
//! `store.achievements`, `store.achievement_summaries`, `store.remote_playtime`,
//! `store.remote_last_played`, `store.extras`, `store.extra_url`) is bounded
//! and validated on the Rust host before crossing into `crates/services`.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::{
    Achievement, AchievementSummary, ClientAction, Event, ExecutableCandidate, ExecutableSource,
    ExtraFile, InstallPlatform, LaunchOption, SandboxProblem, SandboxUnavailable, Store as _,
    cmd_spec::{CancellationToken, CommandSpec},
    util,
};
use irori_core_io::{
    exe_detect::{self, DetectOptions},
    store_helpers::{self, ChosenExecutable, blocking, blocking_try},
};
use serde_json::json;

use crate::ExtensionStoreAdapter;
use crate::install::{validate_allowed_url, validate_extension_dir};
use crate::launch::{build_uri_command, confine_inside_install_dir, validate_launch_uri};
use crate::records::{
    ExtensionClientActionPayload, ExtensionExtraUrlPayload, ExtensionGameRecord, InstalledRecord,
    LibraryCache, save_library,
};

const MAX_WISHLIST_IDS: usize = 10_000;
const MAX_RESCAN_GAMES: usize = 50_000;
const MAX_LAUNCH_OPTIONS: usize = 32;
const MAX_ACHIEVEMENTS: usize = 2_048;
const MAX_EXTRAS: usize = 256;
const MAX_REMOTE_PLAYTIME_MINS: u64 = 10_000_000;
const MAX_ID_BYTES: usize = 256;
const MAX_LABEL_BYTES: usize = 128;
const MAX_PARAMS_BYTES: usize = 512;

fn valid_short_text(s: &str, max_bytes: usize) -> Option<String> {
    let t = s.trim();
    if t.is_empty() || t.len() > max_bytes || t.chars().any(char::is_control) {
        return None;
    }
    Some(t.to_owned())
}

fn client_action_name(action: ClientAction) -> &'static str {
    match action {
        ClientAction::Install => "install",
        ClientAction::Uninstall => "uninstall",
        ClientAction::Verify => "verify",
        ClientAction::Show => "show",
    }
}

fn relative_in_install(root: &Path, target: &Path) -> Result<String> {
    let canon_root = std::fs::canonicalize(root).context("install directory missing")?;
    let rel = target
        .strip_prefix(&canon_root)
        .context("executable escaped install directory")?;
    let text = rel.to_string_lossy().replace('\\', "/");
    ensure!(!text.is_empty(), "executable path empty");
    Ok(text)
}

fn validate_game_record(game: &ExtensionGameRecord) -> Result<()> {
    ensure!(
        !game.app_name.trim().is_empty()
            && game.app_name.len() <= MAX_ID_BYTES
            && !game.app_name.chars().any(char::is_control)
            && !game.title.trim().is_empty()
            && game.title.len() <= 1024
            && !game.title.chars().any(char::is_control)
            && game.platforms.len() <= 32
            && game.genres.len() <= 128,
        "invalid extension store game record"
    );
    Ok(())
}

impl ExtensionStoreAdapter {
    pub(crate) async fn resolve_post_download_executable(
        &self,
        install_dir: &Path,
        title: &str,
        platform: InstallPlatform,
        plan_exe: Option<&str>,
        previous: Option<&InstalledRecord>,
    ) -> ChosenExecutable {
        if let Some(prev) = previous
            && prev.executable_user_chosen
            && !prev.executable.trim().is_empty()
        {
            let dir = install_dir.to_path_buf();
            let exe = prev.executable.clone();
            let ok = blocking(move || confine_inside_install_dir(&dir, &exe, false).is_ok())
                .await
                .unwrap_or(false);
            if ok {
                return ChosenExecutable {
                    path: prev.executable.clone(),
                    source: ExecutableSource::UserChosen,
                    ambiguous: false,
                    user_chosen: true,
                };
            }
        }
        if let Some(exe) = plan_exe.map(str::trim).filter(|s| !s.is_empty()) {
            return ChosenExecutable {
                path: exe.to_owned(),
                source: ExecutableSource::Manifest,
                ambiguous: false,
                user_chosen: false,
            };
        }
        if !self.supports_executable_picker() {
            return ChosenExecutable {
                path: String::new(),
                source: ExecutableSource::Unknown,
                ambiguous: false,
                user_chosen: false,
            };
        }
        let dir = install_dir.to_path_buf();
        let title = title.to_owned();
        let prev_tuple = previous.map(|r| {
            (
                r.executable.clone(),
                r.executable_source,
                r.executable_ambiguous,
                r.executable_user_chosen,
            )
        });
        blocking(move || {
            let det = exe_detect::detect(
                &dir,
                &DetectOptions::for_platform(platform).with_title(title),
            );
            let prev_ref = prev_tuple
                .as_ref()
                .map(|(p, s, a, u)| (p.as_str(), *s, *a, *u));
            store_helpers::pick_updated_executable(&dir, prev_ref, &det, false)
        })
        .await
        .unwrap_or(ChosenExecutable {
            path: String::new(),
            source: ExecutableSource::Unknown,
            ambiguous: false,
            user_chosen: false,
        })
    }

    pub(crate) async fn set_version_pinned_inner(
        &self,
        app_name: &str,
        pinned: bool,
    ) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        self.persist_installed(|installed| {
            installed
                .get_mut(app_name)
                .with_context(|| format!("game `{app_name}` is not installed"))?
                .pinned_version = pinned;
            Ok(())
        })
        .await
    }

    pub(crate) async fn ranked_executables(
        &self,
        app_name: &str,
    ) -> Result<Vec<ExecutableCandidate>> {
        if !self.supports_executable_picker() {
            return Ok(Vec::new());
        }
        let rec = self
            .state
            .read()
            .installed
            .get(app_name)
            .cloned()
            .with_context(|| format!("game `{app_name}` is not installed"))?;
        let dir = PathBuf::from(&rec.install_path);
        validate_extension_dir(&dir, &self.ctx.paths)?;
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| rec.title.clone());
        let platform = rec.platform;
        blocking(move || {
            exe_detect::detect(
                &dir,
                &DetectOptions::for_platform(platform).with_title(title),
            )
            .candidates
        })
        .await
    }

    pub(crate) async fn apply_executable_choice(
        &self,
        app_name: &str,
        executable: Option<String>,
    ) -> Result<()> {
        ensure!(
            self.supports_executable_picker(),
            "{} manages its own game executable",
            self.descriptor().display_name
        );
        let _guard = self.files_lock.lock().await;
        let rec = self
            .state
            .read()
            .installed
            .get(app_name)
            .cloned()
            .with_context(|| format!("game `{app_name}` is not installed"))?;
        let dir = PathBuf::from(&rec.install_path);
        validate_extension_dir(&dir, &self.ctx.paths)?;
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| rec.title.clone());
        let platform = rec.platform;
        let chosen = if let Some(raw) = executable
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
        {
            blocking_try(move || {
                let target = confine_inside_install_dir(&dir, &raw, false)?;
                let rel = relative_in_install(&dir, &target)?;
                Ok(ChosenExecutable {
                    path: rel,
                    source: ExecutableSource::UserChosen,
                    ambiguous: false,
                    user_chosen: true,
                })
            })
            .await?
        } else {
            blocking(move || {
                let det = exe_detect::detect(
                    &dir,
                    &DetectOptions::for_platform(platform).with_title(title),
                );
                store_helpers::pick_updated_executable(&dir, None, &det, false)
            })
            .await?
        };
        self.persist_installed(|installed| {
            let entry = installed
                .get_mut(app_name)
                .with_context(|| format!("game `{app_name}` is not installed"))?;
            entry.executable = chosen.path;
            entry.executable_source = chosen.source;
            entry.executable_ambiguous = chosen.ambiguous;
            entry.executable_user_chosen = chosen.user_chosen;
            Ok(())
        })
        .await
    }

    pub(crate) async fn fetch_wishlist_ids(&self) -> Result<Vec<String>> {
        if self.ctx.is_suppressed() {
            return Ok(Vec::new());
        }
        let Some(val) = self
            .invoke_optional_hook(
                "store.wishlist_ids",
                json!({ "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(Vec::new());
        };
        let raw: Vec<String> =
            serde_json::from_value(val).context("invalid store.wishlist_ids payload")?;
        ensure!(raw.len() <= MAX_WISHLIST_IDS, "too many wishlist IDs");
        let mut seen = HashSet::new();
        let mut out = Vec::with_capacity(raw.len());
        for item in raw {
            let id = valid_short_text(&item, MAX_ID_BYTES)
                .context("invalid wishlist ID from extension store")?;
            if seen.insert(id.clone()) {
                out.push(id);
            }
        }
        Ok(out)
    }

    pub(crate) async fn run_rescan_local(&self) -> Result<bool> {
        if self.manages_installs() || self.ctx.is_suppressed() {
            return Ok(false);
        }
        let Some(val) = self
            .invoke_optional_hook(
                "store.rescan_local",
                json!({ "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(false);
        };
        let games: Vec<ExtensionGameRecord> =
            serde_json::from_value(val).context("invalid store.rescan_local catalog")?;
        ensure!(games.len() <= MAX_RESCAN_GAMES, "too many rescan records");
        let mut seen = HashSet::new();
        for game in &games {
            validate_game_record(game)?;
            ensure!(
                seen.insert(game.app_name.as_str()),
                "duplicate app_name in store.rescan_local"
            );
        }
        if self.state.read().catalog == games {
            return Ok(false);
        }
        let layout = self.layout.clone();
        let games = blocking_try(move || {
            let cache = LibraryCache { games };
            save_library(&layout, &cache)?;
            Ok(cache.games)
        })
        .await?;
        {
            let mut st = self.state.write();
            st.catalog = games;
            st.recompose(&self.runner);
        }
        self.bus.emit(Event::LibraryChanged(self.runner.clone()));
        Ok(true)
    }

    pub(crate) async fn resolve_client_action_command(
        &self,
        app_name: &str,
        action: ClientAction,
    ) -> Result<CommandSpec> {
        let caps = self.descriptor().capabilities;
        ensure!(
            !caps.manages_installs && caps.has_client,
            "{} has no external client to hand this to",
            self.descriptor().display_name
        );
        let val = self
            .invoke_hook(
                "store.client_action",
                json!({
                    "app_name": app_name,
                    "action": client_action_name(action),
                    "slot_id": self.slot_id,
                }),
                CancellationToken::new(),
            )
            .await?;
        ensure!(
            !val.is_null(),
            "{} does not support client action `{}`",
            self.descriptor().display_name,
            client_action_name(action)
        );
        let payload: ExtensionClientActionPayload =
            serde_json::from_value(val).context("invalid store.client_action payload")?;
        let scheme = validate_launch_uri(
            &payload.uri,
            &self.ctx.manifest.permissions.launch_uri_schemes,
        )?;
        let app_settings = (self.settings)();
        if app_settings.game.sandbox.is_enabled() {
            return Err(SandboxUnavailable {
                problem: SandboxProblem::ExternalLauncher {
                    detail: format!("{scheme}:"),
                },
            }
            .into());
        }
        Ok(build_uri_command(&payload.uri))
    }

    pub(crate) async fn fetch_launch_options(&self, app_name: &str) -> Result<Vec<LaunchOption>> {
        if self.ctx.is_suppressed() {
            return Ok(Vec::new());
        }
        let Some(val) = self
            .invoke_optional_hook(
                "store.launch_options",
                json!({ "app_name": app_name, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(Vec::new());
        };
        let raw: Vec<LaunchOption> =
            serde_json::from_value(val).context("invalid store.launch_options payload")?;
        ensure!(raw.len() <= MAX_LAUNCH_OPTIONS, "too many launch options");
        let install_dir = self
            .state
            .read()
            .installed
            .get(app_name)
            .map(|r| PathBuf::from(&r.install_path))
            .filter(|p| !p.as_os_str().is_empty());
        let mut out = Vec::with_capacity(raw.len());
        for opt in raw {
            match opt {
                LaunchOption::Basic { name, parameters } => {
                    let name = valid_short_text(&name, MAX_LABEL_BYTES)
                        .context("invalid Basic launch option name")?;
                    let params = parameters.trim();
                    ensure!(
                        params.len() <= MAX_PARAMS_BYTES && !params.chars().any(char::is_control),
                        "invalid Basic launch option parameters"
                    );
                    out.push(LaunchOption::Basic {
                        name,
                        parameters: params.to_owned(),
                    });
                }
                LaunchOption::AltExe { executable } => {
                    let exe = valid_short_text(&executable, MAX_PARAMS_BYTES)
                        .context("invalid AltExe launch option path")?;
                    ensure!(
                        !Path::new(&exe)
                            .components()
                            .any(|c| c == Component::ParentDir),
                        "AltExe launch option must not contain `..`"
                    );
                    if let Some(dir) = &install_dir {
                        let (d, e) = (dir.clone(), exe.clone());
                        blocking_try(move || confine_inside_install_dir(&d, &e, false).map(|_| ()))
                            .await?;
                    }
                    out.push(LaunchOption::AltExe { executable: exe });
                }
                LaunchOption::Dlc {
                    dlc_app_name,
                    dlc_title,
                } => {
                    let dlc_app_name = valid_short_text(&dlc_app_name, MAX_ID_BYTES)
                        .context("invalid DLC launch option app_name")?;
                    let dlc_title = valid_short_text(&dlc_title, MAX_LABEL_BYTES)
                        .context("invalid DLC launch option title")?;
                    ensure!(
                        self.game(&dlc_app_name).is_some(),
                        "DLC launch option `{dlc_app_name}` is not in this store's catalog"
                    );
                    out.push(LaunchOption::Dlc {
                        dlc_app_name,
                        dlc_title,
                    });
                }
            }
        }
        Ok(out)
    }

    pub(crate) async fn fetch_achievements(
        &self,
        app_name: &str,
        language: &str,
    ) -> Result<Vec<Achievement>> {
        if self.ctx.is_suppressed() {
            return Ok(Vec::new());
        }
        let Some(val) = self
            .invoke_optional_hook(
                "store.achievements",
                json!({ "app_name": app_name, "language": language, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(Vec::new());
        };
        let mut items: Vec<Achievement> =
            serde_json::from_value(val).context("invalid store.achievements payload")?;
        ensure!(items.len() <= MAX_ACHIEVEMENTS, "too many achievements");
        let hosts = &self.ctx.manifest.permissions.hosts;
        for ach in &mut items {
            if !ach.image_unlocked.trim().is_empty()
                && validate_allowed_url(hosts, ach.image_unlocked.trim()).is_err()
            {
                ach.image_unlocked.clear();
            }
            if !ach.image_locked.trim().is_empty()
                && validate_allowed_url(hosts, ach.image_locked.trim()).is_err()
            {
                ach.image_locked.clear();
            }
            if let Some(ts) = &ach.unlocked_at
                && util::parse_rfc3339(ts).is_none()
            {
                ach.unlocked_at = None;
            }
            if let Some(ts) = &ach.hardcore_unlocked_at
                && util::parse_rfc3339(ts).is_none()
            {
                ach.hardcore_unlocked_at = None;
            }
            if let Some(p) = ach.progress {
                ach.progress = p.is_finite().then(|| p.clamp(0.0, 1.0));
            }
            if !ach.rarity.is_finite() {
                ach.rarity = 0.0;
            } else {
                ach.rarity = ach.rarity.clamp(0.0, 100.0);
            }
        }
        Ok(items)
    }

    pub(crate) async fn fetch_achievement_summaries(
        &self,
        app_names: &[String],
    ) -> Result<HashMap<String, AchievementSummary>> {
        if app_names.is_empty() || self.ctx.is_suppressed() {
            return Ok(HashMap::new());
        }
        let Some(val) = self
            .invoke_optional_hook(
                "store.achievement_summaries",
                json!({ "app_names": app_names, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(HashMap::new());
        };
        let raw: HashMap<String, AchievementSummary> =
            serde_json::from_value(val).context("invalid store.achievement_summaries payload")?;
        let allowed: HashSet<&str> = app_names.iter().map(String::as_str).collect();
        let mut out = HashMap::new();
        for (app, mut summary) in raw {
            if !allowed.contains(app.as_str()) {
                continue;
            }
            summary.unlocked = summary.unlocked.min(summary.total);
            summary.hardcore = summary.hardcore.min(summary.unlocked);
            out.insert(app, summary);
        }
        Ok(out)
    }

    pub(crate) async fn fetch_remote_playtime(&self) -> Result<HashMap<String, u64>> {
        if self.ctx.is_suppressed() {
            return Ok(HashMap::new());
        }
        let Some(val) = self
            .invoke_optional_hook(
                "store.remote_playtime",
                json!({ "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(HashMap::new());
        };
        let raw: HashMap<String, u64> =
            serde_json::from_value(val).context("invalid store.remote_playtime payload")?;
        let known: HashSet<String> = self
            .state
            .read()
            .by_app
            .values()
            .filter(|g| !g.is_dlc)
            .map(|g| g.app_name.clone())
            .collect();
        Ok(raw
            .into_iter()
            .filter(|(app, _)| known.contains(app))
            .map(|(app, mins)| (app, mins.min(MAX_REMOTE_PLAYTIME_MINS)))
            .collect())
    }

    pub(crate) async fn fetch_remote_last_played(&self) -> Result<HashMap<String, String>> {
        if self.ctx.is_suppressed() {
            return Ok(HashMap::new());
        }
        let Some(val) = self
            .invoke_optional_hook(
                "store.remote_last_played",
                json!({ "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(HashMap::new());
        };
        let raw: HashMap<String, String> =
            serde_json::from_value(val).context("invalid store.remote_last_played payload")?;
        let known: HashSet<String> = self
            .state
            .read()
            .by_app
            .values()
            .filter(|g| !g.is_dlc)
            .map(|g| g.app_name.clone())
            .collect();
        Ok(raw
            .into_iter()
            .filter(|(app, ts)| known.contains(app) && util::parse_rfc3339(ts).is_some())
            .collect())
    }

    pub(crate) fn cached_play_count(&self, app_name: &str) -> Option<u32> {
        self.state
            .read()
            .catalog
            .iter()
            .find(|g| g.app_name == app_name && !g.is_dlc)
            .and_then(|g| g.play_count)
    }

    pub(crate) async fn fetch_extras(&self, app_name: &str) -> Result<Vec<ExtraFile>> {
        if self.ctx.is_suppressed() {
            return Ok(Vec::new());
        }
        let Some(val) = self
            .invoke_optional_hook(
                "store.extras",
                json!({ "app_name": app_name, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(Vec::new());
        };
        let raw: Vec<ExtraFile> =
            serde_json::from_value(val).context("invalid store.extras payload")?;
        ensure!(raw.len() <= MAX_EXTRAS, "too many extra files");
        let mut seen = HashSet::new();
        let mut out = Vec::with_capacity(raw.len());
        for mut file in raw {
            let id = valid_short_text(&file.id, MAX_ID_BYTES)
                .filter(|s| !s.contains('|'))
                .context("invalid extra file id")?;
            let name =
                valid_short_text(&file.name, MAX_ID_BYTES).context("invalid extra file name")?;
            ensure!(
                file.size > 0,
                "extra file `{id}` must declare a positive byte size"
            );
            ensure!(seen.insert(id.clone()), "duplicate extra file id `{id}`");
            file.id = id;
            file.name = name;
            out.push(file);
        }
        Ok(out)
    }

    pub(crate) async fn resolve_extra_url(
        &self,
        app_name: &str,
        file: &ExtraFile,
    ) -> Result<(String, String)> {
        let val = self
            .invoke_hook(
                "store.extra_url",
                json!({ "app_name": app_name, "file_id": file.id, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?;
        if val.is_null() {
            bail!("this store offers no download URL for extra `{}`", file.id);
        }
        let payload: ExtensionExtraUrlPayload =
            serde_json::from_value(val).context("invalid store.extra_url payload")?;
        let parsed = validate_allowed_url(&self.ctx.manifest.permissions.hosts, &payload.url)?;
        let raw_name = if payload.filename.trim().is_empty() {
            file.name.as_str()
        } else {
            payload.filename.as_str()
        };
        let safe_name = irori_extensions::sanitize_extra_filename(raw_name)?;
        Ok((parsed.into(), safe_name))
    }
}

#[cfg(test)]
#[path = "parity_tests.rs"]
mod tests;

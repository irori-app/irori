//! Epic build manifest caching, service overrides, third-party launcher
//! helpers, and file deletion helpers for [`EpicStore`].

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use irori_core::{
    GameInfo, InstallProgress, LaunchPlan, Notice, NoticeLevel, Outcome, Paths, SdlOption,
    Store as _, UserInfo, WineLaunch,
};
use irori_core_io::http;
use irori_epic_api::Manifest;
use irori_epic_api::library::GameRecord;
use irori_settings_schema::{LaunchRequest, OpContext};
use serde_json::Value;
use tokio::io::AsyncWriteExt as _;

use crate::state::{InstalledGame, real_prefix};
use crate::ubisoft::{self, ThirdPartyTarget};
use crate::{
    BUILD_TTL, CachedBuild, EA_INSTALLER, EpicStore, FetchedBuild, MAX_CACHED_BUILDS,
    OVERRIDES_URL, SDL_URL, STATUS_TTL, UBISOFT_CONNECT_EXE, UBISOFT_INSTALLER, UMU_API, deploy,
    extra, install_info, launch, state,
};

impl EpicStore {
    // ---- network helpers ---------------------------------------------

    /// Whether Epic's status page reports a major store outage (cached for a
    /// minute). Network failures count as online.
    pub async fn epic_service_offline(&self) -> bool {
        let cached = *self.service_status.lock();
        if let Some((at, offline)) = cached
            && at.elapsed() < STATUS_TTL
        {
            return offline;
        }
        let offline = extra::fetch_service_offline().await;
        *self.service_status.lock() = Some((Instant::now(), offline));
        if offline {
            self.bus.notice(
                Notice::new(NoticeLevel::Warning, "Epic Games Store offline")
                    .message("Epic reports a major outage; some features may not work."),
            );
        }
        offline
    }

    /// legendary's version service: `game_overrides` and `egl_config`,
    /// cached for a week.
    async fn version_info(&self) -> Option<Value> {
        if let Some(v) = self.overrides.get::<Value>("versionInfo").await {
            return Some(v);
        }
        let v: Value = match http::get_json(OVERRIDES_URL).await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("fetching legendary game overrides: {e:#}");
                return None;
            }
        };
        self.overrides.set("versionInfo", &v).await;
        Some(v)
    }

    async fn game_overrides(&self) -> Option<Value> {
        self.version_info().await?.get("game_overrides").cloned()
    }

    pub(crate) async fn egl_config(&self) -> Option<Value> {
        self.version_info().await?.get("egl_config").cloned()
    }

    /// An executable to use instead of the manifest's for games whose
    /// launcher does not work under Wine (legendary's workarounds).
    pub(crate) async fn executable_override(&self, app: &str) -> Option<String> {
        let os = if cfg!(windows) {
            "win32"
        } else if cfg!(target_os = "macos") {
            "darwin"
        } else {
            "linux"
        };
        let builtin = (app.eq_ignore_ascii_case("kinglet") && os != "win32")
            .then(|| "Base/Binaries/Win64EOS/CivilizationVI.exe".to_string());
        self.game_overrides()
            .await
            .and_then(|o| {
                o.get("executable_override")?
                    .get(app.to_lowercase())?
                    .get(os)?
                    .as_str()
                    .map(str::to_string)
            })
            .or(builtin)
    }

    /// Selective-download options of games Epic splits into components.
    pub(crate) async fn sdl_options(&self, app: &str) -> Vec<SdlOption> {
        let has_sdl = self.game_overrides().await.is_some_and(|o| {
            o.pointer(&format!("/sdl_config/{app}"))
                .is_some_and(|v| !v.is_null() && v != &Value::Bool(false))
        });
        if !has_sdl {
            return Vec::new();
        }
        let resp = match http::client()
            .get(format!("{SDL_URL}/{app}.json"))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            Ok(_) => return Vec::new(),
            Err(e) => {
                tracing::warn!("fetching SDL definitions of {app}: {e}");
                return Vec::new();
            }
        };
        let is_json = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.starts_with("application/json"));
        if !is_json {
            return Vec::new();
        }
        match resp.text().await {
            Ok(text) => install_info::parse_sdl(&text),
            Err(_) => Vec::new(),
        }
    }

    /// The current build of `app` on `platform` (cached briefly, bounded by TTL and LRU).
    pub(crate) async fn fetch_build(&self, app: &str, platform: &str) -> Result<Arc<FetchedBuild>> {
        let key = format!("{app}:{platform}");
        {
            let mut builds = self.builds.lock();
            builds.retain(|_, entry| entry.fetched_at.elapsed() < BUILD_TTL);
            if let Some(entry) = builds.get_mut(&key) {
                entry.last_used = Instant::now();
                return Ok(Arc::clone(&entry.build));
            }
        }
        let record = self.require_record(app).await?;
        let asset = record
            .asset_infos
            .get(platform)
            .with_context(|| format!("{} has no {platform} build", record.app_title))?;
        let session = self.session().await?;
        let client = self.client().await?;
        let info = client
            .manifest_info(
                &session,
                &asset.namespace,
                &asset.catalog_item_id,
                app,
                platform,
            )
            .await?;
        let bytes = client.download_manifest(&info).await?;
        let secrets = info.secrets.clone();
        let (bytes, manifest) = Self::blocking(move || {
            let manifest = Manifest::parse(&bytes, &secrets)?;
            Ok::<_, anyhow::Error>((bytes, manifest))
        })
        .await??;
        let build = Arc::new(FetchedBuild {
            info,
            bytes,
            manifest,
        });
        let now = Instant::now();
        let mut builds = self.builds.lock();
        builds.retain(|_, entry| entry.fetched_at.elapsed() < BUILD_TTL);
        while builds.len() >= MAX_CACHED_BUILDS {
            let oldest = builds
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => {
                    builds.remove(&k);
                }
                None => break,
            }
        }
        builds.insert(
            key,
            CachedBuild {
                fetched_at: now,
                last_used: now,
                build: Arc::clone(&build),
            },
        );
        Ok(build)
    }

    /// The manifest of the installed build, if Irori has it.
    pub(crate) async fn installed_manifest(&self, installed: &InstalledGame) -> Option<Manifest> {
        let path = self.layout.build_manifest(&installed.app_name);
        let secrets = installed.secrets();
        Self::blocking(move || -> Option<Manifest> {
            let bytes = std::fs::read(path).ok()?;
            Manifest::parse(&bytes, &secrets)
                .map_err(|e| tracing::warn!("stored Epic manifest: {e:#}"))
                .ok()
        })
        .await
        .ok()
        .flatten()
    }

    /// Download the EA app / Ubisoft Connect installer if missing.
    pub(crate) async fn ensure_redist(
        &self,
        (file, url): (&str, &str),
        ctx: &OpContext,
    ) -> Result<PathBuf> {
        let dir = self.layout.redist_dir();
        let path = dir.join(file);
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return Ok(path);
        }
        tokio::fs::create_dir_all(&dir)
            .await
            .with_context(|| format!("creating {}", dir.display()))?;
        (ctx.step)(&format!("Downloading {file}"));
        let mut resp = http::client()
            .get(url)
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .with_context(|| format!("downloading {file}"))?;
        let total = resp.content_length();
        let tmp = path.with_extension("part");
        let mut out = tokio::fs::File::create(&tmp).await?;
        let mut done = 0u64;
        loop {
            tokio::select! {
                _ = ctx.cancel.cancelled() => {
                    drop(out);
                    let _ = tokio::fs::remove_file(&tmp).await;
                    bail!("canceled");
                }
                chunk = resp.chunk() => match chunk.with_context(|| format!("downloading {file}"))? {
                    Some(bytes) => {
                        out.write_all(&bytes).await?;
                        done += bytes.len() as u64;
                        (ctx.progress)(InstallProgress {
                            percent: total.filter(|t| *t > 0).map(|t| done as f32 * 100.0 / t as f32),
                            bytes_done: Some(done),
                            bytes_total: total,
                            ..Default::default()
                        });
                    }
                    None => break,
                }
            }
        }
        out.flush().await?;
        drop(out);
        tokio::fs::rename(&tmp, &path).await?;
        Ok(path)
    }

    /// umu database id of an Epic game (cached, including misses).
    pub(crate) async fn umu_id(&self, app: &str) -> Option<String> {
        if let Some(cached) = self.umu.get::<Option<String>>(app).await {
            return cached;
        }
        let resp = http::client()
            .get(UMU_API)
            .query(&[("codename", app.to_lowercase().as_str()), ("store", "egs")])
            .send()
            .await
            .ok()?;
        let v: Value = resp.json().await.ok()?;
        let id = v
            .get(0)
            .and_then(|e| e.get("umu_id"))
            .and_then(Value::as_str)
            .map(str::to_string);
        self.umu.set(app, &id).await;
        id
    }

    // ---- install helpers ---------------------------------------------

    pub(crate) async fn install_third_party(
        &self,
        game: &GameInfo,
        platform: &str,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        let installer = if game.is_ea_managed {
            EA_INSTALLER
        } else if game.is_ubisoft_managed {
            UBISOFT_INSTALLER
        } else {
            let app = game.third_party_managed_app.clone().unwrap_or_default();
            return Ok(Outcome::Error(format!(
                "Third party app {app} not supported"
            )));
        };
        if let Err(e) = self.ensure_redist(installer, ctx).await {
            if ctx.cancel.is_cancelled() {
                return Ok(Outcome::Abort);
            }
            return Ok(Outcome::Error(format!("{e:#}")));
        }
        let layout = self.layout.clone();
        let (app, platform) = (game.app_name.clone(), platform.to_string());
        Self::blocking(move || state::add_third_party(&layout, &app, &platform)).await??;
        self.reload_installed().await;
        Ok(Outcome::Done)
    }

    // ---- launch helpers -----------------------------------------------

    /// Copy the fake `EpicGamesLauncher.exe` into the prefix when the user
    /// set `USE_FAKE_EPIC_EXE`; returns its Windows path to start the game
    /// through.
    pub(crate) async fn install_fake_exe(
        &self,
        wine: &WineLaunch,
        env: &BTreeMap<String, String>,
    ) -> Option<&'static str> {
        let value = env
            .get("USE_FAKE_EPIC_EXE")
            .cloned()
            .or_else(|| std::env::var("USE_FAKE_EPIC_EXE").ok());
        if !launch::env_enabled(value.as_deref()) {
            return None;
        }
        let src = launch::find_fake_exe(&Paths::get().bin_dir())?;
        let pfx = real_prefix(&wine.prefix)?;
        let dst = launch::fake_exe_in_prefix(&pfx);
        if !tokio::fs::try_exists(&dst).await.unwrap_or(false) {
            if let Some(dir) = dst.parent() {
                let _ = tokio::fs::create_dir_all(dir).await;
            }
            if let Err(e) = tokio::fs::copy(&src, &dst).await {
                tracing::warn!("copying EpicGamesLauncher.exe into the prefix: {e}");
                return None;
            }
        }
        Some(launch::FAKE_EXE_WIN_PATH)
    }

    /// Start an EA app / Ubisoft Connect title through its launcher in the
    /// game's prefix.
    pub(crate) async fn third_party_plan(
        &self,
        game: &GameInfo,
        record: &GameRecord,
        request: &LaunchRequest,
        env: BTreeMap<String, String>,
        offline: bool,
    ) -> Result<LaunchPlan> {
        let wine = request.environment.wine.as_ref();
        anyhow::ensure!(
            wine.is_some() || cfg!(windows),
            "No Wine runtime is configured for this game"
        );
        let target = if game.is_ea_managed {
            let code = self.exchange_code_for_launch(offline).await?;
            let user = self.user_or_empty();
            ThirdPartyTarget::Uri(irori_epic_api::launch::origin_uri(
                &game.app_name,
                code.as_deref(),
                &user.display_name,
                &user.account_id,
                &self.language(request),
                record.additional_command_line(),
            ))
        } else if game.is_ubisoft_managed {
            let resolved = self
                .resolve_ubisoft_launch(game, record, wine, offline)
                .await;
            if let Some(game_id) = resolved.game_id {
                let code = self.exchange_code_for_launch(offline).await?;
                let user = self.user_or_empty();
                ThirdPartyTarget::Uri(irori_epic_api::launch::ubisoft_uri(
                    &game_id,
                    code.as_deref(),
                    &user.display_name,
                    &user.account_id,
                    &self.language(request),
                    resolved.additional_command_line.as_deref(),
                ))
            } else {
                tracing::warn!(
                    "No Ubisoft Connect product ID found for {} ({}); falling back to Ubisoft Connect",
                    game.title,
                    game.app_name
                );
                ThirdPartyTarget::Exe(UBISOFT_CONNECT_EXE.to_string())
            }
        } else {
            ThirdPartyTarget::Exe(UBISOFT_CONNECT_EXE.to_string())
        };
        ubisoft::build_third_party_plan(
            target,
            wine,
            ubisoft::native_ubisoft_connect_exe(),
            env,
            request,
        )
    }

    async fn exchange_code_for_launch(&self, offline: bool) -> Result<Option<String>> {
        if offline {
            return Ok(None);
        }
        let session = self.session().await?;
        Ok(Some(self.client().await?.exchange_code(&session).await?))
    }

    fn user_or_empty(&self) -> UserInfo {
        self.user().unwrap_or(UserInfo {
            account_id: String::new(),
            display_name: String::new(),
        })
    }

    pub(crate) fn language(&self, request: &LaunchRequest) -> String {
        let lang = if request.settings.language.is_empty() {
            (self.settings)().ui_language.clone()
        } else {
            request.settings.language.clone()
        };
        if lang.is_empty() { "en".into() } else { lang }
    }

    /// Delete the files of an install listed by its manifest (and the
    /// folders left empty); without a manifest the whole folder goes.
    pub(crate) async fn delete_install_files(&self, installed: &InstalledGame) -> Result<()> {
        let dir = PathBuf::from(&installed.install_path);
        if installed.install_path.is_empty() || !dir.is_dir() {
            return Ok(());
        }
        let settings = (self.settings)();
        let Some(manifest) = self.installed_manifest(installed).await else {
            if installed.is_dlc {
                // A DLC shares its game's folder: never delete it wholesale.
                tracing::warn!("no manifest for {}; leaving its files", installed.app_name);
                return Ok(());
            }
            return irori_core_io::store_helpers::remove_dir_protected_async(dir, settings).await;
        };
        let tags = installed.install_tags.clone();
        let keep_root = installed.is_dlc;
        Self::blocking(move || {
            if !keep_root {
                let egstore = irori_epic_api::egl::egstore_dir(&dir);
                irori_core_io::store_helpers::remove_dir_protected(&egstore, &settings)?;
            }
            deploy::delete_listed(&dir, &manifest, &tags, keep_root)
        })
        .await?
    }
}

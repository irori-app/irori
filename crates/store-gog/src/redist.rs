//! Galaxy common redistributables (`gog-redist`) and the one-time setup of a
//! Windows game inside its prefix (support scripts, ScriptInterpreter,
//! redistributable installers, the GalaxyCommunication dummy for comet).
//!
//! The services layer is store-agnostic, so this runs from the store's own
//! `install`/`update` (downloads) and `launch` (prefix setup).

mod plan;

pub use plan::{
    ISI, PrefixSetup, RedistDepot, RedistRecord, SetupInputs, missing_redist, redist_command,
    required_redist_list, setup_commands, setup_key,
};

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};

use irori_core::{
    InstallPlatform, Outcome, PrepareMode, PrepareReport, PrepareStepOutcome,
    classify_installer_exit,
};
use irori_settings_schema::OpContext;

use irori_gog_api::content::{Client, Repository};
use irori_gog_api::plan::{self as gplan, BuildFiles};

use crate::installed::InstalledRecord;
use crate::manifest;
use crate::wine::WineContext;
#[cfg(test)]
use crate::wine::to_windows_path;
use crate::{GogStore, load_json, save_json};

type PrefixSetupFile = HashMap<String, PrefixSetup>;

impl GogStore {
    async fn redist_record(&self) -> Option<RedistRecord> {
        let path = self.paths.redist_record();
        irori_core::task::spawn_blocking(move || {
            serde_json::from_slice(&std::fs::read(path).ok()?).ok()
        })
        .await
        .ok()
        .flatten()
    }

    async fn required_redist(&self) -> Vec<String> {
        let dir = self.paths.builds_dir();
        irori_core::task::spawn_blocking(move || required_redist_list(&dir))
            .await
            .unwrap_or_else(|_| vec![ISI.into()])
    }

    /// Whether the downloaded redistributables are missing or outdated.
    pub(crate) async fn redist_needs_update(&self) -> bool {
        let Some(m) = self.redist_record().await else {
            return true;
        };
        let required: Vec<String> = self
            .required_redist()
            .await
            .into_iter()
            .filter(|r| m.depot(r).is_some_and(RedistDepot::is_global))
            .collect();
        if !missing_redist(&m, &required).is_empty() {
            return true;
        }
        let client = match self.content_client() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("checking GOG redistributables: {e:#}");
                return false;
            }
        };
        match client.repository_build().await {
            Ok(b) => !b.is_empty() && b != m.build_id,
            Err(e) => {
                tracing::warn!("checking GOG redistributables: {e:#}");
                false
            }
        }
    }

    /// Download (or update) the redistributables needed by every installed game plus `extra`.
    pub(crate) async fn update_redist(&self, extra: &[String], ctx: &OpContext) -> Result<Outcome> {
        let mut ids: BTreeSet<String> = self.required_redist().await.into_iter().collect();
        ids.extend(extra.iter().filter(|s| !s.is_empty()).cloned());
        let client = self.content().await?;
        (ctx.step)("Downloading GOG redistributables");
        match self.download_redist(&client, ids, ctx).await {
            Ok(outcome) => Ok(outcome),
            Err(_) if ctx.cancel.is_cancelled() => Ok(Outcome::Abort),
            Err(e) => Ok(Outcome::Error(format!("{e:#}"))),
        }
    }

    async fn download_redist(
        &self,
        client: &Client,
        ids: BTreeSet<String>,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        let repo = client.repository().await?;
        let wanted: Vec<String> = ids
            .into_iter()
            .filter(|id| {
                repo.depots
                    .iter()
                    .any(|d| &d.dependency_id == id && d.is_global())
            })
            .collect();
        let new = BuildFiles {
            generation: 2,
            items: gplan::resolve_dependencies(client, &repo, &wanted, true).await?,
            ..Default::default()
        };
        let old = match self.redist_record().await {
            Some(o) => {
                let old_repo = Repository {
                    build_id: o.build_id.clone(),
                    depots: o.depots.clone(),
                };
                gplan::resolve_dependencies(client, &old_repo, &o.installed, true)
                    .await
                    .ok()
                    .map(|items| BuildFiles {
                        generation: 2,
                        items,
                        ..Default::default()
                    })
            }
            None => None,
        };
        let root = self.paths.redist.clone();
        let plan = {
            let exists = |_: bool, rel: &str| irori_depot::path::join(&root, rel).is_file();
            gplan::plan(&new, old.as_ref(), &exists)?
        };
        let opts = self.redist_depot_options(client, ctx);
        let finished = irori_depot::download(
            &Client::download_client()?,
            irori_depot::Job {
                root: &root,
                files: &plan.game,
                remove: &plan.remove_game,
            },
            &opts,
            crate::install::progress_sink(ctx),
            &ctx.cancel,
        )
        .await?;
        if finished == irori_depot::Finished::Cancelled {
            return Ok(Outcome::Abort);
        }
        let record = RedistRecord {
            build_id: repo.build_id,
            depots: repo.depots,
            installed: wanted,
        };
        save_json(self.paths.redist_record(), record).await?;
        Ok(Outcome::Done)
    }

    fn redist_depot_options(&self, client: &Client, ctx: &OpContext) -> irori_depot::Options {
        let settings = (self.settings)();
        irori_depot::Options {
            workers: 0,
            max_bytes_per_sec: u64::from(settings.max_download_speed) * 1024,
            journal: Some(self.paths.resume_file(crate::library::REDIST_APP)),
            signer: Some(irori_depot::Signer(Arc::new(gplan::Signer::new(
                client.clone(),
            )))),
            rate_limiter: ctx
                .rate_limiter
                .clone()
                .map(irori_depot::SharedRateLimiter::from_hook),
            ..Default::default()
        }
    }

    /// Make sure `deps` (and the script interpreter) are downloaded.
    pub(crate) async fn ensure_redist(&self, deps: &[String], ctx: &OpContext) -> Result<()> {
        let mut wanted: Vec<String> = vec![ISI.into()];
        wanted.extend(deps.iter().cloned());
        let needed = match self.redist_record().await {
            None => true,
            Some(m) => !missing_redist(&m, &wanted).is_empty(),
        };
        if !needed {
            return Ok(());
        }
        match self.update_redist(deps, ctx).await? {
            Outcome::Done | Outcome::Abort => Ok(()),
            Outcome::Error(e) => anyhow::bail!("Could not download the GOG redistributables: {e}"),
        }
    }

    async fn load_prefix_setup(&self, prefix: &Path) -> PrefixSetup {
        let all: PrefixSetupFile = load_json(self.paths.prefix_setup_file()).await;
        all.get(&prefix.to_string_lossy().into_owned())
            .cloned()
            .unwrap_or_default()
    }

    async fn store_prefix_setup(&self, prefix: &Path, setup: PrefixSetup) {
        let path = self.paths.prefix_setup_file();
        let mut all: PrefixSetupFile = load_json(path.clone()).await;
        all.insert(prefix.to_string_lossy().into_owned(), setup);
        if let Err(e) = save_json(path, all).await {
            tracing::warn!("{e:#}");
        }
    }

    /// Whether `app_name` still has GOG setup commands, redistributables, or
    /// the GalaxyCommunication service pending in `prefix` (local only).
    pub(crate) async fn game_needs_prepare(&self, app_name: &str, prefix: Option<&Path>) -> bool {
        let Some(rec) = self.record(app_name) else {
            return false;
        };
        if rec.platform != InstallPlatform::Windows {
            return false;
        }
        if prefix.is_none() && rec.imported_from_galaxy {
            return false;
        }
        let setup_path = prefix.map(Path::to_path_buf).unwrap_or_else(|| rec.path());
        let setup = self.load_prefix_setup(&setup_path).await;
        let key = setup_key(&rec);
        let manifest = self.build_record(&rec.app_name).await.map(|b| b.meta);
        if let Some(m) = &manifest {
            if setup.games.get(&rec.app_name) != Some(&key) {
                let support = self.paths.support_dir(&rec.app_name);
                if !setup_commands(&SetupInputs {
                    manifest: m,
                    rec: &rec,
                    support_dir: &support,
                    redist_dir: &self.paths.redist,
                })
                .is_empty()
                {
                    return true;
                }
            }
            let deps = manifest::manifest_dependencies(m);
            if deps.iter().any(|d| !setup.redist.contains(d)) {
                return true;
            }
        }
        (self.settings)().comet_support && !setup.comet && prefix.is_some()
    }

    /// Download missing GOG redistributables for `app_name` during install or update.
    pub(crate) async fn prefetch_game_dependencies(
        &self,
        app_name: &str,
        ctx: &OpContext,
    ) -> Result<()> {
        let Some(rec) = self.record(app_name) else {
            return Ok(());
        };
        if rec.platform != InstallPlatform::Windows {
            return Ok(());
        }
        let deps = self
            .build_record(app_name)
            .await
            .map(|b| manifest::manifest_dependencies(&b.meta))
            .unwrap_or_default();
        self.ensure_redist(&deps, ctx).await
    }

    /// Prepare a Windows game's prefix before launch: download missing
    /// redistributables, run the game's setup once per build and location,
    /// install redistributables not yet in this prefix and register the
    /// GalaxyCommunication dummy service for comet.
    pub(crate) async fn prepare_prefix(
        &self,
        rec: &InstalledRecord,
        wine: Option<&WineContext>,
        ctx: &OpContext,
        log_file: &Path,
        mode: PrepareMode,
        step_timeout: Duration,
    ) -> Result<PrepareReport> {
        let mut report = PrepareReport {
            steps: Vec::new(),
            log_file: Some(log_file.to_path_buf()),
        };
        if !self.paths.build_file(&rec.app_name).exists()
            && let Err(e) = self.restore_build_record(&rec.app_name).await
        {
            tracing::warn!("recording the installed build of {}: {e:#}", rec.app_name);
        }
        let manifest = self.build_record(&rec.app_name).await.map(|b| b.meta);
        let deps = manifest
            .as_ref()
            .map(manifest::manifest_dependencies)
            .unwrap_or_default();
        if let Err(e) = self.ensure_redist(&deps, ctx).await {
            tracing::warn!("{e:#}");
            report.push(
                "GOG redistributables download",
                PrepareStepOutcome::Failed {
                    reason: format!("{e:#}"),
                },
            );
        }

        let setup_path = wine.map(|w| w.prefix.clone()).unwrap_or_else(|| rec.path());
        let mut setup = self.load_prefix_setup(&setup_path).await;
        let key = setup_key(rec);
        let skip_native_uac = cfg!(windows) && wine.is_none() && mode == PrepareMode::Background;

        if setup.games.get(&rec.app_name) != Some(&key)
            && let Some(m) = &manifest
        {
            let support = self.paths.support_dir(&rec.app_name);
            let cmds = setup_commands(&SetupInputs {
                manifest: m,
                rec,
                support_dir: &support,
                redist_dir: &self.paths.redist,
            });
            if !cmds.is_empty() && skip_native_uac {
                report.push_interactive_skipped(
                    "Game setup script",
                    "Windows setup requires user elevation and is skipped in background mode",
                );
            } else if !cmds.is_empty() {
                (ctx.step)("Setting up the game");
                let mut complete = true;
                for c in cmds {
                    let label = c
                        .exe
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "Game setup script".into());
                    if !c.exe.is_file() {
                        tracing::warn!("setup executable {} is missing", c.exe.display());
                        complete = false;
                        report.push(
                            label,
                            PrepareStepOutcome::Failed {
                                reason: format!("missing setup executable {}", c.exe.display()),
                            },
                        );
                        continue;
                    }
                    let res = crate::wine::run_windows_with_timeout(
                        wine,
                        &c.exe.to_string_lossy(),
                        &c.args,
                        Some(&rec.path()),
                        Some(ctx.cancel.clone()),
                        Some(log_file),
                        step_timeout,
                    )
                    .await;
                    match res {
                        Ok((r, false)) if r.aborted => anyhow::bail!("aborted"),
                        Ok((_, true)) => {
                            complete = false;
                            let reason =
                                format!("timed out after {} seconds", step_timeout.as_secs());
                            tracing::warn!("setup of {}: {reason}", rec.app_name);
                            report.push(label, PrepareStepOutcome::Failed { reason });
                        }
                        Ok((r, false)) => {
                            if let Some(outcome) = classify_installer_exit(r.code) {
                                report.push(label, outcome);
                            } else {
                                complete = false;
                                let reason = r.error_summary();
                                tracing::warn!("setup of {}: {reason}", rec.app_name);
                                report.push(label, PrepareStepOutcome::Failed { reason });
                            }
                        }
                        Err(e) => {
                            complete = false;
                            let reason = format!("{e:#}");
                            tracing::warn!("setup of {}: {reason}", rec.app_name);
                            report.push(label, PrepareStepOutcome::Failed { reason });
                        }
                    }
                }
                if complete {
                    setup.games.insert(rec.app_name.clone(), key);
                    self.store_prefix_setup(&setup_path, setup.clone()).await;
                }
            } else {
                setup.games.insert(rec.app_name.clone(), key);
                self.store_prefix_setup(&setup_path, setup.clone()).await;
            }
        }

        let pending: Vec<String> = deps
            .iter()
            .filter(|d| !setup.redist.contains(*d))
            .cloned()
            .collect();
        if !pending.is_empty()
            && let Some(rm) = self.redist_record().await
        {
            for dep in pending {
                let Some(depot) = rm.depot(&dep) else {
                    tracing::warn!("redistributable {dep} is not in the GOG repository");
                    setup.redist.insert(dep);
                    self.store_prefix_setup(&setup_path, setup.clone()).await;
                    continue;
                };
                let label = if depot.readable_name.is_empty() {
                    dep.clone()
                } else {
                    depot.readable_name.clone()
                };
                let Some((exe, args)) = redist_command(&self.paths.redist, depot) else {
                    setup.redist.insert(dep);
                    self.store_prefix_setup(&setup_path, setup.clone()).await;
                    continue;
                };
                if skip_native_uac {
                    report.push_interactive_skipped(
                        label,
                        "Windows redistributable requires elevation and is skipped in background mode",
                    );
                    continue;
                }
                (ctx.step)(&format!("Installing {label}"));
                match crate::wine::run_windows_with_timeout(
                    wine,
                    &exe,
                    &args,
                    Some(&self.paths.redist),
                    Some(ctx.cancel.clone()),
                    Some(log_file),
                    step_timeout,
                )
                .await
                {
                    Ok((r, false)) if r.aborted => anyhow::bail!("aborted"),
                    Ok((_, true)) => {
                        let reason = format!("timed out after {} seconds", step_timeout.as_secs());
                        tracing::warn!("installing {dep}: {reason}");
                        report.push(label, PrepareStepOutcome::Failed { reason });
                    }
                    Ok((r, false)) => {
                        if let Some(outcome) = classify_installer_exit(r.code) {
                            setup.redist.insert(dep);
                            self.store_prefix_setup(&setup_path, setup.clone()).await;
                            report.push(label, outcome);
                        } else {
                            let reason = r.error_summary();
                            tracing::warn!("installing {dep}: {reason}");
                            report.push(label, PrepareStepOutcome::Failed { reason });
                        }
                    }
                    Err(e) => {
                        let reason = format!("{e:#}");
                        tracing::warn!("installing {dep}: {reason}");
                        report.push(label, PrepareStepOutcome::Failed { reason });
                    }
                }
            }
        }

        if (self.settings)().comet_support
            && !setup.comet
            && let Some(wine) = wine
        {
            match self.install_galaxy_communication(wine).await {
                Ok(()) => {
                    setup.comet = true;
                    self.store_prefix_setup(&setup_path, setup.clone()).await;
                    report.push("GalaxyCommunication service", PrepareStepOutcome::Installed);
                }
                Err(e) => {
                    let reason = format!("{e:#}");
                    tracing::warn!("GalaxyCommunication dummy: {reason}");
                    report.push(
                        "GalaxyCommunication service",
                        PrepareStepOutcome::Failed { reason },
                    );
                }
            }
        }

        Ok(report)
    }

    /// Copy `GalaxyCommunication.exe` into the prefix and register it as a
    /// service so games' Galaxy SDK reaches comet.
    async fn install_galaxy_communication(&self, wine: &WineContext) -> Result<()> {
        const WIN_PATH: &str = "C:\\ProgramData\\GOG.com\\Galaxy\\redists\\GalaxyCommunication.exe";
        let dest = wine.to_unix(WIN_PATH);
        if !dest.is_file() {
            let src = galaxy_communication_exe()
                .context("GalaxyCommunication.exe was not found (it ships with Heroic)")?;
            if let Some(dir) = dest.parent() {
                tokio::fs::create_dir_all(dir).await?;
            }
            tokio::fs::copy(&src, &dest)
                .await
                .with_context(|| format!("copying {}", src.display()))?;
            wine.run(
                "sc",
                &[
                    "create".into(),
                    "GalaxyCommunication".into(),
                    format!("binpath={WIN_PATH}"),
                ],
                None,
                None,
                None,
            )
            .await?;
        }
        wine.run(
            "reg",
            &[
                "add".into(),
                "HKLM\\SOFTWARE\\WOW6432Node\\GOG.com\\GalaxyClient\\paths".into(),
                "/v".into(),
                "client".into(),
                "/t".into(),
                "REG_SZ".into(),
                "/d".into(),
                "C:\\Program Files\\GOG Galaxy".into(),
                "/f".into(),
            ],
            None,
            None,
            None,
        )
        .await?;
        Ok(())
    }
}

/// Locate the GalaxyCommunication dummy service binary (Irori's bin dir or a
/// Heroic installation).
fn galaxy_communication_exe() -> Option<PathBuf> {
    const NAME: &str = "GalaxyCommunication.exe";
    const SUFFIX: &str = "resources/app.asar.unpacked/build/bin/x64/win32";
    let own = irori_core::Paths::get().bin_dir().join(NAME);
    if own.is_file() {
        return Some(own);
    }
    let user_root = dirs::home_dir().map(|home| {
        home.join(
            ".local/share/flatpak/app/com.heroicgameslauncher.hgl/current/active/files/bin/heroic",
        )
    });
    [
        "/usr/lib64/heroic",
        "/usr/lib/heroic",
        "/opt/Heroic",
        "/opt/heroic",
        "/usr/share/heroic",
        "/var/lib/flatpak/app/com.heroicgameslauncher.hgl/current/active/files/bin/heroic",
    ]
    .into_iter()
    .map(PathBuf::from)
    .chain(user_root)
    .map(|r| r.join(SUFFIX).join(NAME))
    .find(|p| p.is_file())
}

#[cfg(test)]
mod tests;

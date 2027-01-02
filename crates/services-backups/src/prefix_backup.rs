//! Wine and Proton prefix backup, inspection, and restore orchestration.
//!
//! Wraps [`irori_runtime::prefix::archive`] and [`irori_runtime::prefix::wineserver`]
//! with library metadata, running-prefix safety checks, throttled progress
//! tracking in [`irori_services::local_tasks`], and optional post-restore reattachment
//! of game prefixes and settings.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{Event, GameId, Notice, NoticeLevel, Runner, WineKind, util};
pub use irori_runtime::prefix::PrefixBackupOptions;
use irori_runtime::prefix::{
    ExternalSymlinkEntry, PREFIX_BACKUP_FORMAT, PREFIX_BACKUP_VERSION, PrefixBackupEstimate,
    PrefixManifest, PrefixManifestGame, detect_prefix_arch, estimate_prefix_backup,
    is_ignored_external_symlink, is_prefix_active, pack_prefix, prefix_layout_tag,
    read_prefix_manifest, recreate_external_symlinks, resolve_restore_link_target,
    scan_external_symlinks, stop_prefix_servers, unpack_prefix, validate_resolved_prefix_path,
};
use irori_settings_schema::WineInstallation;

use crate::Svc;
use crate::backup::game_id;
pub use crate::prefix_snapshots::PrefixSnapshot;
use irori_services::backup_paths::BackupOrigin;
use irori_services::game_settings_io::{
    GAME_SETTINGS_FORMAT, GAME_SETTINGS_VERSION, GameSettingsExport,
};
use irori_services::local_tasks::{LocalTaskId, LocalTaskKind, LocalTaskState};
use irori_services::prefixes::resolve;

/// Pre-backup inspection report for a Wine/Proton prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixBackupInspection {
    pub prefix: PathBuf,
    pub name: String,
    pub layout: String,
    pub arch: Option<String>,
    pub estimate: PrefixBackupEstimate,
    /// Installed games that currently use this prefix.
    pub games: Vec<(GameId, String)>,
    /// True when a `wineserver` process is currently live for this prefix.
    pub wineserver_running: bool,
    /// Active Irori game sessions running inside this prefix.
    pub running_games: Vec<(GameId, String)>,
    /// User-created external symlinks recorded by path/target only (payloads not copied).
    pub external_symlinks: Vec<ExternalSymlinkEntry>,
}

impl PrefixBackupInspection {
    pub fn is_busy(&self) -> bool {
        self.wineserver_running || !self.running_games.is_empty()
    }
}

/// Request to back up a Wine/Proton prefix to a `.tar.zst` archive.
#[derive(Debug, Clone)]
pub struct PrefixBackupRequest {
    pub prefix: PathBuf,
    pub dest_archive: PathBuf,
    pub options: PrefixBackupOptions,
    /// When true, stop active `wineserver` processes for this prefix first.
    pub stop_running: bool,
}

/// One game listed in a prefix backup manifest, matched against the local library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixRestoreGameMatch {
    pub game_id: Option<GameId>,
    pub raw_id: String,
    pub title: String,
    pub in_library: bool,
    pub has_settings: bool,
}

/// One external symlink recorded in a prefix backup manifest, inspected
/// against this host before restore so the user can opt in to recreating it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreExternalSymlink {
    pub rel_path: String,
    pub target: String,
    pub effective_target: PathBuf,
    pub target_exists: bool,
}

/// Pre-restore inspection report read from a `.tar.zst` prefix archive.
#[derive(Debug, Clone, PartialEq)]
pub struct PrefixRestorePlan {
    pub archive: PathBuf,
    pub manifest: PrefixManifest,
    /// Original path when free, else a fresh folder in `default_wine_prefix_dir`.
    pub suggested_dest: PathBuf,
    pub suggested_dest_exists: bool,
    pub matched_games: Vec<PrefixRestoreGameMatch>,
    pub wine_build_installed: bool,
    pub external_symlinks: Vec<RestoreExternalSymlink>,
}

/// Request to restore a `.tar.zst` prefix archive to `dest_dir`.
#[derive(Debug, Clone)]
pub struct PrefixRestoreRequest {
    pub archive: PathBuf,
    pub dest_dir: PathBuf,
    pub overwrite: bool,
    /// Library games whose `winePrefix` override will be pointed at `dest_dir`.
    pub attach_games: Vec<GameId>,
    /// Library games that will also receive their settings from the manifest.
    pub apply_settings_games: Vec<GameId>,
    /// Relative paths of external symlinks from the manifest that the user
    /// explicitly opted in to recreate after restore (default empty).
    pub recreate_external_symlinks: Vec<String>,
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn current_username() -> Option<String> {
    std::env::var("USER")
        .ok()
        .or_else(|| std::env::var("LOGNAME").ok())
        .filter(|s| !s.trim().is_empty())
}

impl Svc {
    /// Resolve the effective Wine/Proton prefix folder for `id`.
    pub fn game_prefix_path(&self, id: &GameId) -> Option<PathBuf> {
        let game = self.game(id)?;
        let app = self.settings.app();
        if id.runner == Runner::Steam {
            let steam_dir = irori_runtime::locations::steam_path(&app);
            if app.steam_use_aurelia && app.steam_aurelia_launch {
                return None;
            }
            return irori_runtime::protontricks::resolve_prefix(
                game.install_path().as_deref(),
                &steam_dir,
                &id.app_name,
            )
            .ok()
            .flatten();
        }
        Some(irori_runtime::prefix_path(
            &app,
            &self.settings.game(id),
            &game,
        ))
    }

    /// Inspect `prefix` prior to backup: linked games, install folders inside
    /// the prefix, size breakdown, and whether any `wineserver` or game is active.
    pub async fn inspect_prefix_for_backup(&self, prefix: &Path) -> Result<PrefixBackupInspection> {
        let canonical = resolve(prefix);
        let entries = self.wine_prefixes().await;
        let games = entries
            .into_iter()
            .find(|e| resolve(&e.path) == canonical)
            .map(|e| e.games)
            .unwrap_or_default();

        let install_dirs: Vec<PathBuf> = games
            .iter()
            .filter_map(|(id, _)| self.game(id)?.install_path())
            .collect();

        let running_ids: Vec<GameId> = self.running_games();
        let running_games: Vec<(GameId, String)> = games
            .iter()
            .filter(|(id, _)| running_ids.contains(id))
            .cloned()
            .collect();

        let prefix_owned = canonical.clone();
        let (estimate, layout, arch, wineserver_running, external_symlinks) = self
            .spawn_blocking(move || -> Result<_> {
                let estimate = estimate_prefix_backup(&prefix_owned, &install_dirs)?;
                let layout = prefix_layout_tag(&prefix_owned).to_string();
                let arch = detect_prefix_arch(&prefix_owned);
                let active = is_prefix_active(&prefix_owned);
                let links = scan_external_symlinks(&prefix_owned)
                    .into_iter()
                    .map(|l| ExternalSymlinkEntry {
                        rel_path: l.rel_path,
                        target: l.target.display().to_string(),
                    })
                    .collect();
                Ok((estimate, layout, arch, active, links))
            })
            .await??;

        Ok(PrefixBackupInspection {
            name: folder_name(&canonical),
            prefix: canonical,
            layout,
            arch,
            estimate,
            games,
            wineserver_running,
            running_games,
            external_symlinks,
        })
    }

    /// Stop active `wineserver` processes running in `prefix`.
    pub async fn stop_prefix_for_backup(&self, prefix: &Path) -> Result<()> {
        let wine = self.resolve_wine_for_prefix(prefix).await;
        stop_prefix_servers(wine.as_ref(), prefix).await
    }

    async fn resolve_wine_for_prefix(&self, prefix: &Path) -> Option<WineInstallation> {
        let canonical = resolve(prefix);
        let entries = self.wine_prefixes().await;
        if let Some(entry) = entries.into_iter().find(|e| resolve(&e.path) == canonical) {
            for (id, _) in &entry.games {
                let gs = self.settings.game(id);
                if gs.wine_version.is_set() {
                    return Some(gs.wine_version);
                }
            }
        }
        let app_wine = self.settings.app().game.wine_version.clone();
        app_wine.is_set().then_some(app_wine)
    }

    /// Check off the UI thread whether a prefix destination path already exists
    /// (including broken symlinks) on disk.
    pub async fn prefix_destination_exists(&self, path: PathBuf) -> bool {
        self.spawn_blocking(move || std::fs::symlink_metadata(&path).is_ok())
            .await
            .unwrap_or(false)
    }

    /// Start backing up a Wine/Proton prefix in the background, tracked in
    /// [`Backend::local_tasks`]. Returns the created task ID immediately once
    /// pre-flight checks pass.
    pub async fn start_prefix_backup(&self, req: PrefixBackupRequest) -> Result<LocalTaskId> {
        let inspection = self.inspect_prefix_for_backup(&req.prefix).await?;
        if inspection.is_busy() {
            if !req.stop_running {
                bail!(
                    "Wine processes are still running in {}; stop them before backing up",
                    inspection.name
                );
            }
            self.stop_prefix_for_backup(&inspection.prefix).await?;
            let check_path = inspection.prefix.clone();
            let still_active = self
                .spawn_blocking(move || is_prefix_active(&check_path))
                .await
                .unwrap_or(false);
            if still_active {
                bail!(
                    "Could not stop the running wineserver for {}; close the game first",
                    inspection.name
                );
            }
        }

        let wine_version = self.resolve_wine_for_prefix(&inspection.prefix).await;
        let uses_umu = inspection.games.first().map_or_else(
            || {
                wine_version
                    .as_ref()
                    .is_some_and(|w| w.kind == WineKind::Proton)
                    && !self.settings.app().game.disable_umu
            },
            |(id, _)| {
                let gs = self.settings.game(id);
                gs.wine_version.kind == WineKind::Proton && !gs.disable_umu
            },
        );
        let manifest_games: Vec<PrefixManifestGame> = inspection
            .games
            .iter()
            .map(|(id, title)| PrefixManifestGame {
                game_id: id.key(),
                title: title.clone(),
                settings: self.settings.overrides(id).0,
            })
            .collect();

        let (prefix_name, prefix_settings) = self
            .extension::<irori_services::extensions::PrefixHooks>()
            .and_then(|h| (h.export_meta)(&inspection.prefix))
            .map(|(n, s)| (Some(n), s))
            .unwrap_or_default();

        let manifest = PrefixManifest {
            format: PREFIX_BACKUP_FORMAT.into(),
            version: PREFIX_BACKUP_VERSION,
            created: util::now_rfc3339(),
            irori_version: env!("CARGO_PKG_VERSION").into(),
            layout: inspection.layout.clone(),
            arch: inspection.arch.clone(),
            original_path: inspection.prefix.display().to_string(),
            origin_user: current_username(),
            origin_home: dirs::home_dir().map(|p| p.display().to_string()),
            wine_version,
            uses_umu,
            games: manifest_games,
            skipped_install_dirs: Vec::new(),
            skipped_caches: req.options.skip_caches,
            payload_bytes: inspection.estimate.estimated_bytes(&req.options),
            prefix_name,
            prefix_settings,
            external_symlinks: inspection.external_symlinks.clone(),
        };

        let title = inspection.name.clone();
        let (task_id, cancel) = self.start_local_task(LocalTaskKind::PrefixBackup, title.clone());
        let b = self.clone();
        let prefix = inspection.prefix;
        let install_dirs = inspection.estimate.install_dirs;
        let dest_archive = req.dest_archive;
        let options = req.options;

        self.spawn(async move {
            let lock = b.prefix_lock(&prefix);
            let _prefix_guard = lock.lock_owned().await;
            let progress_b = b.clone();
            let res = b
                .spawn_blocking(move || {
                    pack_prefix(
                        &prefix,
                        &dest_archive,
                        &manifest,
                        &install_dirs,
                        &options,
                        &cancel,
                        &mut |p| {
                            progress_b.report_local_task_progress(
                                task_id,
                                p.bytes_done,
                                p.bytes_total,
                            );
                        },
                    )
                })
                .await;

            match res {
                Ok(Ok(_bytes)) => {
                    b.finish_local_task(task_id, LocalTaskState::Done, None);
                    b.bus.notice(
                        Notice::new(NoticeLevel::Success, format!("Backed up prefix {title}"))
                            .keys("shell.notice.prefix_backup_done", None, &[("name", &title)]),
                    );
                }
                Ok(Err(e)) if irori_runtime::is_cancelled(&e) => {
                    b.finish_local_task(task_id, LocalTaskState::Canceled, None);
                }
                Ok(Err(e)) => {
                    let msg = format!("{e:#}");
                    b.finish_local_task(task_id, LocalTaskState::Failed, Some(msg.clone()));
                    b.bus.notice(
                        Notice::new(
                            NoticeLevel::Error,
                            format!("Couldn’t back up prefix {title}"),
                        )
                        .message(msg)
                        .keys(
                            "shell.notice.prefix_backup_failed",
                            None,
                            &[("name", &title)],
                        ),
                    );
                }
                Err(join_err) => {
                    b.finish_local_task(
                        task_id,
                        LocalTaskState::Failed,
                        Some(join_err.to_string()),
                    );
                }
            }
        });

        Ok(task_id)
    }

    /// Inspect a `.tar.zst` prefix backup archive without extracting its files.
    pub async fn inspect_prefix_archive(&self, archive: &Path) -> Result<PrefixRestorePlan> {
        let path = archive.to_path_buf();
        let manifest = self
            .spawn_blocking(move || read_prefix_manifest(&path))
            .await??;

        let app = self.settings.app();
        let archive_owned = archive.to_path_buf();
        let manifest_for_dest = manifest.clone();
        let (suggested_dest, suggested_dest_exists) = self
            .spawn_blocking(move || {
                let dest = suggest_restore_destination(&app, &manifest_for_dest, &archive_owned);
                let exists = std::fs::symlink_metadata(&dest).is_ok();
                (dest, exists)
            })
            .await?;

        let matched_games: Vec<PrefixRestoreGameMatch> = manifest
            .games
            .iter()
            .map(|g| {
                let parsed = game_id(&g.game_id);
                let lib_game = parsed.as_ref().and_then(|id| self.game(id));
                PrefixRestoreGameMatch {
                    in_library: lib_game.is_some(),
                    title: lib_game.map_or_else(|| g.title.clone(), |lg| lg.title.clone()),
                    game_id: parsed,
                    raw_id: g.game_id.clone(),
                    has_settings: !g.settings.is_empty(),
                }
            })
            .collect();

        let builds = self.wine_builds().await;
        let wine_build_installed = manifest.wine_version.as_ref().is_some_and(|wanted| {
            builds
                .iter()
                .any(|b| b.installation.name == wanted.name && b.installation.kind == wanted.kind)
        });

        let manifest_links = manifest.external_symlinks.clone();
        let origin_home = manifest.origin_home.clone();
        let external_symlinks = self
            .spawn_blocking(move || {
                let current_home = dirs::home_dir();
                manifest_links
                    .into_iter()
                    .filter_map(|e| {
                        let effective_target = resolve_restore_link_target(
                            &e.target,
                            origin_home.as_deref(),
                            current_home.as_deref(),
                        );
                        let target_is_dir = std::fs::metadata(&effective_target)
                            .ok()
                            .map(|m| m.is_dir());
                        if is_ignored_external_symlink(
                            Path::new(&e.rel_path),
                            &effective_target,
                            target_is_dir,
                        ) {
                            return None;
                        }
                        let target_exists = target_is_dir.is_some();
                        Some(RestoreExternalSymlink {
                            rel_path: e.rel_path,
                            target: e.target,
                            effective_target,
                            target_exists,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();

        Ok(PrefixRestorePlan {
            archive: archive.to_path_buf(),
            manifest,
            suggested_dest,
            suggested_dest_exists,
            matched_games,
            wine_build_installed,
            external_symlinks,
        })
    }

    /// Start restoring a `.tar.zst` prefix archive in the background, tracked
    /// in [`Backend::local_tasks`].
    pub async fn start_prefix_restore(&self, req: PrefixRestoreRequest) -> Result<LocalTaskId> {
        self.restore_protected(req, None).await
    }

    pub(crate) async fn restore_protected(
        &self,
        req: PrefixRestoreRequest,
        protect: Option<&str>,
    ) -> Result<LocalTaskId> {
        validate_resolved_prefix_path(&req.dest_dir)?;
        let guard = self
            .prefix_lock(&req.dest_dir)
            .try_lock_owned()
            .map_err(|_| anyhow::anyhow!("Prefix in use"))?;
        let app = self.settings.app();
        let check_dest = req.dest_dir.clone();
        let overwrite = req.overwrite;
        let precheck = self
            .spawn_blocking(move || -> Result<()> {
                let exists = std::fs::symlink_metadata(&check_dest).is_ok();
                if exists && !overwrite {
                    bail!("Target folder already exists: {}", check_dest.display());
                }
                if exists {
                    if check_dest.is_dir() && is_prefix_active(&check_dest) {
                        bail!(
                            "Wine processes are still running in {}; stop them before restoring over it",
                            folder_name(&check_dest)
                        );
                    }
                    irori_core_io::fs_guard::ensure_deletable(&check_dest, &app)?;
                }
                Ok(())
            })
            .await?;
        precheck?;
        if overwrite && crate::prefix_snapshots::is_initialized_prefix(&req.dest_dir) {
            let keep = self.settings.app().backups.prefix_snapshots_keep;
            self.take_prefix_snapshot_inner(&req.dest_dir, "before_restore", keep, protect)
                .await?
                .context("Restore stopped because the safety snapshot could not be created")?;
        }

        let title = folder_name(&req.dest_dir);
        let (task_id, cancel) = self.start_local_task(LocalTaskKind::PrefixRestore, title.clone());
        let b = self.clone();

        self.spawn(async move {
            let _prefix_guard = guard;
            let progress_b = b.clone();
            let archive = req.archive.clone();
            let dest_dir = req.dest_dir.clone();
            let overwrite = req.overwrite;
            let res = b
                .spawn_blocking(move || {
                    unpack_prefix(&archive, &dest_dir, overwrite, &cancel, &mut |p| {
                        progress_b.report_local_task_progress(task_id, p.bytes_done, p.bytes_total);
                    })
                })
                .await;

            match res {
                Ok(Ok(manifest)) => {
                    if !req.recreate_external_symlinks.is_empty()
                        && !manifest.external_symlinks.is_empty()
                    {
                        let dest_for_links = req.dest_dir.clone();
                        let entries = manifest.external_symlinks.clone();
                        let selected = req.recreate_external_symlinks.clone();
                        let origin_home = manifest.origin_home.clone();
                        let link_res = b
                            .spawn_blocking(move || {
                                let home = dirs::home_dir();
                                recreate_external_symlinks(
                                    &dest_for_links,
                                    &entries,
                                    &selected,
                                    origin_home.as_deref(),
                                    home.as_deref(),
                                )
                            })
                            .await;
                        if let Ok(results) = link_res {
                            for (rel, outcome) in results {
                                if let Err(e) = outcome {
                                    tracing::warn!(
                                        "recreating external symlink {rel} after restore: {e:#}"
                                    );
                                }
                            }
                        }
                    }
                    if let Some(hooks) = b.extension::<irori_services::extensions::PrefixHooks>() {
                        (hooks.import_meta)(
                            &req.dest_dir,
                            manifest.prefix_name.as_deref(),
                            &manifest.prefix_settings,
                        );
                    }
                    b.apply_post_restore_attachments(
                        &req.dest_dir,
                        &manifest,
                        &req.attach_games,
                        &req.apply_settings_games,
                    )
                    .await;
                    b.bus.emit(Event::PrefixesChanged);
                    b.bus.emit(Event::WineVersionsChanged);
                    b.finish_local_task(task_id, LocalTaskState::Done, None);
                    b.bus.notice(
                        Notice::new(NoticeLevel::Success, format!("Restored prefix {title}")).keys(
                            "shell.notice.prefix_restore_done",
                            None,
                            &[("name", &title)],
                        ),
                    );
                }
                Ok(Err(e)) if irori_runtime::is_cancelled(&e) => {
                    b.finish_local_task(task_id, LocalTaskState::Canceled, None);
                }
                Ok(Err(e)) => {
                    let msg = format!("{e:#}");
                    b.finish_local_task(task_id, LocalTaskState::Failed, Some(msg.clone()));
                    b.bus.notice(
                        Notice::new(
                            NoticeLevel::Error,
                            format!("Couldn’t restore prefix {title}"),
                        )
                        .message(msg)
                        .keys(
                            "shell.notice.prefix_restore_failed",
                            None,
                            &[("name", &title)],
                        ),
                    );
                }
                Err(join_err) => {
                    b.finish_local_task(
                        task_id,
                        LocalTaskState::Failed,
                        Some(join_err.to_string()),
                    );
                }
            }
        });

        Ok(task_id)
    }

    async fn apply_post_restore_attachments(
        &self,
        dest_dir: &Path,
        manifest: &PrefixManifest,
        attach_games: &[GameId],
        apply_settings_games: &[GameId],
    ) {
        let dest_str = dest_dir.to_string_lossy().into_owned();
        for id in attach_games {
            if id.runner == Runner::Steam {
                continue;
            }
            let mut overrides = self.settings.overrides(id);
            overrides.set("winePrefix", serde_json::Value::String(dest_str.clone()));
            self.settings.replace_overrides_silent(id, overrides);
        }

        let origin = manifest.origin_home.as_ref().map(|home| BackupOrigin {
            os: std::env::consts::OS.to_string(),
            home: home.clone(),
            ..Default::default()
        });

        for id in apply_settings_games {
            let key = id.key();
            let Some(mg) = manifest
                .games
                .iter()
                .find(|g| g.game_id == key)
                .or_else(|| {
                    (manifest.games.len() == 1)
                        .then(|| manifest.games.first())
                        .flatten()
                })
            else {
                continue;
            };
            if mg.settings.is_empty() {
                continue;
            }
            let export = GameSettingsExport {
                format: GAME_SETTINGS_FORMAT.into(),
                version: GAME_SETTINGS_VERSION,
                created: manifest.created.clone(),
                irori_version: manifest.irori_version.clone(),
                origin: origin.clone(),
                source_game: Some(mg.game_id.clone()),
                source_title: Some(mg.title.clone()),
                game_settings: mg.settings.clone(),
                merged_lists: true,
            };
            let plans = self
                .plan_game_settings_import(std::slice::from_ref(id), &export)
                .await;
            let _summary = self.apply_game_settings_plans(&plans);
        }

        // Re-assert attached prefix paths if imported settings tried to overwrite them.
        for id in attach_games {
            if id.runner == Runner::Steam {
                continue;
            }
            let mut overrides = self.settings.overrides(id);
            if overrides.0.get("winePrefix").and_then(|v| v.as_str()) != Some(dest_str.as_str()) {
                overrides.set("winePrefix", serde_json::Value::String(dest_str.clone()));
                self.settings.replace_overrides_silent(id, overrides);
            }
        }
    }
}

fn suggest_restore_destination(
    app: &irori_settings_schema::AppSettings,
    manifest: &PrefixManifest,
    archive: &Path,
) -> PathBuf {
    let orig = manifest.original_path.trim();
    if !orig.is_empty() {
        let orig_path = PathBuf::from(orig);
        if validate_resolved_prefix_path(&orig_path).is_ok()
            && let Some(parent) = orig_path.parent()
            && parent.is_dir()
        {
            return orig_path;
        }
    }
    let root = irori_runtime::prefixes_root(app);
    let stem = if !orig.is_empty() {
        Path::new(orig)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        archive
            .file_name()
            .map(|n| {
                let s = n.to_string_lossy();
                s.strip_suffix(".tar.zst")
                    .or_else(|| s.strip_suffix(".zst"))
                    .unwrap_or(&s)
                    .to_string()
            })
            .unwrap_or_default()
    };
    let clean = irori_core::paths::sanitize(&stem);
    let name = if clean.trim_matches(['_', ' ', '.']).is_empty() {
        "RestoredPrefix".to_string()
    } else {
        clean
    };
    root.join(name)
}

#[cfg(all(test, not(windows)))]
mod tests;

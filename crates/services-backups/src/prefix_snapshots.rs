//! Automatic and on-demand snapshots of Wine/Proton prefixes, taken before
//! risky changes (Winetricks, Protontricks, or switching Wine/Proton versions).
//!
//! Each snapshot is a fast-compressed `.tar.zst` archive (zstd level 1,
//! skipping game install folders and caches) under
//! `<data>/prefix-snapshots/<prefix-hash>/<id>.tar.zst` with a sidecar
//! `<id>.json` metadata file so listing snapshots does not decompress archives.
//! Restoring a snapshot takes a `"before_restore"` safety snapshot first so
//! every rollback is itself reversible.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Paths, util};
use irori_core_io::json_store;
use irori_runtime::prefix::{
    PREFIX_BACKUP_FORMAT, PREFIX_BACKUP_VERSION, PrefixBackupOptions, PrefixManifest,
    detect_prefix_arch, estimate_prefix_backup, is_prefix_active, pack_prefix, prefix_layout_tag,
};
use irori_settings_schema::settings::MAX_PREFIX_SNAPSHOTS;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::Svc;
use crate::prefix_backup::PrefixRestoreRequest;
use irori_services::games::free_space;
use irori_services::local_tasks::{LocalTaskId, LocalTaskKind, LocalTaskState};
use irori_services::prefixes::resolve;

/// Minimum extra free space headroom required before writing a snapshot.
const SNAPSHOT_FREE_SPACE_HEADROOM: u64 = 512 * 1024 * 1024;
/// Fast zstd compression level for automatic snapshots.
const SNAPSHOT_ZSTD_LEVEL: i32 = 1;

/// Metadata for one stored prefix snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PrefixSnapshot {
    pub id: String,
    /// RFC 3339 timestamp.
    pub created: String,
    /// `"winetricks"`, `"protontricks"`, `"wine_change"`, `"before_restore"`, or `"manual"`.
    pub reason: String,
    pub prefix_path: String,
    pub archive_path: PathBuf,
    pub archive_bytes: u64,
    pub payload_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    pub layout: String,
}

impl Default for PrefixSnapshot {
    fn default() -> Self {
        Self {
            id: String::new(),
            created: String::new(),
            reason: String::new(),
            prefix_path: String::new(),
            archive_path: PathBuf::new(),
            archive_bytes: 0,
            payload_bytes: 0,
            arch: None,
            layout: String::new(),
        }
    }
}

/// Stable 16-hex-char directory key derived from `prefix`'s canonical path.
pub fn prefix_snapshot_key(prefix: &Path) -> String {
    let resolved = resolve(prefix);
    let mut hasher = Sha256::new();
    hasher.update(resolved.to_string_lossy().as_bytes());
    let digest = hex::encode(hasher.finalize());
    digest.get(..16).unwrap_or(&digest).to_string()
}

/// Directory storing snapshots for `prefix`.
pub fn snapshots_dir_for(prefix: &Path) -> PathBuf {
    Paths::get()
        .data
        .join("prefix-snapshots")
        .join(prefix_snapshot_key(prefix))
}

pub(crate) fn is_initialized_prefix(prefix: &Path) -> bool {
    prefix.join("system.reg").is_file() || prefix.join("pfx/system.reg").is_file()
}

fn snapshot_options() -> PrefixBackupOptions {
    PrefixBackupOptions {
        skip_install_dirs: true,
        skip_caches: true,
        compression_level: SNAPSHOT_ZSTD_LEVEL,
    }
}

fn new_snapshot_id() -> String {
    let now = chrono::Utc::now();
    format!(
        "{}-{:06}",
        now.format("%Y%m%d-%H%M%S"),
        now.timestamp_subsec_micros()
    )
}

fn validate_snapshot_id(snapshot_id: &str) -> Result<()> {
    if snapshot_id.is_empty()
        || snapshot_id.contains(['/', '\\', '\0'])
        || snapshot_id.contains("..")
    {
        bail!("Invalid snapshot ID: {snapshot_id}");
    }
    Ok(())
}

fn list_snapshots_in(dir: &Path) -> Vec<PrefixSnapshot> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PrefixSnapshot> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                return None;
            }
            let mut meta: PrefixSnapshot = json_store::read(&path).ok().flatten()?;
            validate_snapshot_id(&meta.id).ok()?;
            let archive = dir.join(format!("{}.tar.zst", meta.id));
            if !archive.is_file() {
                return None;
            }
            meta.archive_path = archive;
            Some(meta)
        })
        .collect();
    out.sort_by(|a, b| b.id.cmp(&a.id));
    out
}

fn prune_snapshots_in(dir: &Path, keep: u32, protect_id: Option<&str>) {
    let limit = keep.clamp(1, MAX_PREFIX_SNAPSHOTS) as usize;
    let list = list_snapshots_in(dir);
    let mut kept = 0usize;
    for item in list {
        if protect_id.is_some_and(|p| p == item.id) {
            continue;
        }
        kept += 1;
        if kept > limit
            && let Err(e) = remove_snapshot_files(dir, &item.id)
        {
            tracing::warn!("pruning old prefix snapshot {}: {e:#}", item.id);
        }
    }
}

fn remove_snapshot_files(dir: &Path, snapshot_id: &str) -> Result<()> {
    validate_snapshot_id(snapshot_id)?;
    for ext in ["tar.zst", "json"] {
        let p = dir.join(format!("{snapshot_id}.{ext}"));
        if let Err(e) = fs::remove_file(&p)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e).with_context(|| format!("Cannot remove {}", p.display()));
        }
    }
    Ok(())
}

fn has_enough_space_for_snapshot(dest_dir: &Path, estimated_bytes: u64) -> bool {
    let required = estimated_bytes
        .saturating_add(estimated_bytes / 5)
        .saturating_add(SNAPSHOT_FREE_SPACE_HEADROOM);
    free_space(dest_dir).is_none_or(|avail| avail >= required)
}

fn prefix_folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

impl Svc {
    /// Register settings-change hook for automatic prefix snapshots when a
    /// game's Wine/Proton version is switched.
    pub(crate) fn wire_prefix_snapshot_hooks(&self) {
        if cfg!(windows) {
            return;
        }
        let b = self.0.clone();
        self.settings
            .set_wine_version_changed(std::sync::Arc::new(move |id| {
                let b2 = b.clone();
                b.spawn(async move {
                    Svc(b2.clone())
                        .maybe_auto_snapshot_before_wine_change(&id)
                        .await;
                });
            }));
    }

    /// List stored snapshots for `prefix`, newest first.
    pub async fn list_prefix_snapshots(&self, prefix: &Path) -> Vec<PrefixSnapshot> {
        let dir = snapshots_dir_for(prefix);
        self.spawn_blocking(move || list_snapshots_in(&dir))
            .await
            .unwrap_or_default()
    }

    /// Delete one stored snapshot for `prefix`.
    pub async fn delete_prefix_snapshot(&self, prefix: &Path, snapshot_id: &str) -> Result<()> {
        let _guard = self
            .prefix_lock(prefix)
            .try_lock_owned()
            .context("Prefix in use")?;
        let dir = snapshots_dir_for(prefix);
        let id = snapshot_id.to_string();
        self.spawn_blocking(move || remove_snapshot_files(&dir, &id))
            .await?
    }

    /// Take a fast snapshot of `prefix` for `reason`, pruning older snapshots
    /// past `keep`. Returns `Ok(None)` when the prefix is not initialized yet,
    /// currently busy (`wineserver` active), or disk headroom is insufficient.
    pub async fn take_prefix_snapshot(
        &self,
        prefix: &Path,
        reason: &str,
        keep: u32,
    ) -> Result<Option<PrefixSnapshot>> {
        let _guard = self.prefix_lock(prefix).lock_owned().await;
        self.take_prefix_snapshot_inner(prefix, reason, keep, None)
            .await
    }

    pub(crate) async fn take_prefix_snapshot_inner(
        &self,
        prefix: &Path,
        reason: &str,
        keep: u32,
        protect_id: Option<&str>,
    ) -> Result<Option<PrefixSnapshot>> {
        let canonical = resolve(prefix);
        // Caller holds the canonical prefix lock through the full operation.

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

        let dir = snapshots_dir_for(&canonical);
        let opts = snapshot_options();

        // Run cheap pre-checks before creating a tracked local task so skipped
        // snapshots never leave a phantom "Done (100%)" entry in Activity.
        let pre_canonical = canonical.clone();
        let pre_install_dirs = install_dirs.clone();
        let pre_dir = dir.clone();
        let pre_opts = opts.clone();
        let preflight = self
            .spawn_blocking(move || -> Result<Option<u64>> {
                if !is_initialized_prefix(&pre_canonical) || is_prefix_active(&pre_canonical) {
                    return Ok(None);
                }
                let est = estimate_prefix_backup(&pre_canonical, &pre_install_dirs)?;
                let payload_bytes = est.estimated_bytes(&pre_opts);
                fs::create_dir_all(&pre_dir)
                    .with_context(|| format!("Cannot create {}", pre_dir.display()))?;
                if !has_enough_space_for_snapshot(&pre_dir, payload_bytes) {
                    tracing::warn!(
                        "skipping prefix snapshot for {}: insufficient free disk space",
                        pre_canonical.display()
                    );
                    return Ok(None);
                }
                Ok(Some(payload_bytes))
            })
            .await??;

        let Some(payload_bytes) = preflight else {
            return Ok(None);
        };

        let title = prefix_folder_name(&canonical);
        let (task_id, cancel) = self.start_local_task(LocalTaskKind::PrefixSnapshot, title);
        let b = self.clone();
        let reason = reason.to_string();
        let keep = keep.clamp(1, MAX_PREFIX_SNAPSHOTS);
        let protect = protect_id.map(str::to_string);

        let result = self
            .spawn_blocking(move || -> Result<PrefixSnapshot> {
                let id = new_snapshot_id();
                let archive_path = dir.join(format!("{id}.tar.zst"));
                let layout = prefix_layout_tag(&canonical).to_string();
                let arch = detect_prefix_arch(&canonical);
                let created = util::now_rfc3339();
                let manifest = PrefixManifest {
                    format: PREFIX_BACKUP_FORMAT.into(),
                    version: PREFIX_BACKUP_VERSION,
                    created: created.clone(),
                    irori_version: env!("CARGO_PKG_VERSION").into(),
                    layout: layout.clone(),
                    arch: arch.clone(),
                    original_path: canonical.display().to_string(),
                    origin_user: std::env::var("USER")
                        .ok()
                        .or_else(|| std::env::var("LOGNAME").ok())
                        .filter(|s| !s.trim().is_empty()),
                    origin_home: dirs::home_dir().map(|p| p.display().to_string()),
                    wine_version: None,
                    uses_umu: layout == "flat-umu",
                    games: Vec::new(),
                    skipped_install_dirs: Vec::new(),
                    skipped_caches: true,
                    payload_bytes,
                    ..Default::default()
                };
                let archive_bytes = pack_prefix(
                    &canonical,
                    &archive_path,
                    &manifest,
                    &install_dirs,
                    &opts,
                    &cancel,
                    &mut |p| {
                        b.report_local_task_progress(task_id, p.bytes_done, p.bytes_total);
                    },
                )?;
                let meta = PrefixSnapshot {
                    id: id.clone(),
                    created,
                    reason,
                    prefix_path: canonical.display().to_string(),
                    archive_path: archive_path.clone(),
                    archive_bytes,
                    payload_bytes,
                    arch,
                    layout,
                };
                if let Err(e) = json_store::write(&dir.join(format!("{id}.json")), &meta) {
                    if let Err(rm) = fs::remove_file(&archive_path)
                        && rm.kind() != std::io::ErrorKind::NotFound
                    {
                        tracing::warn!("cleaning orphan snapshot {}: {rm}", archive_path.display());
                    }
                    return Err(e);
                }
                prune_snapshots_in(&dir, keep, protect.as_deref());
                Ok(meta)
            })
            .await;

        match result {
            Ok(Ok(snap)) => {
                self.finish_local_task(task_id, LocalTaskState::Done, None);
                Ok(Some(snap))
            }
            Ok(Err(e)) if irori_runtime::is_cancelled(&e) => {
                self.finish_local_task(task_id, LocalTaskState::Canceled, None);
                Err(e)
            }
            Ok(Err(e)) => {
                self.finish_local_task(task_id, LocalTaskState::Failed, Some(format!("{e:#}")));
                Err(e)
            }
            Err(join_err) => {
                self.finish_local_task(task_id, LocalTaskState::Failed, Some(join_err.to_string()));
                Err(join_err.into())
            }
        }
    }

    /// Restore a stored snapshot over `prefix`, taking a `"before_restore"`
    /// safety snapshot first so the rollback can itself be undone.
    pub async fn restore_prefix_snapshot(
        &self,
        prefix: &Path,
        snapshot_id: &str,
    ) -> Result<LocalTaskId> {
        validate_snapshot_id(snapshot_id)?;
        let canonical = resolve(prefix);
        let dir = snapshots_dir_for(&canonical);
        let archive = dir.join(format!("{snapshot_id}.tar.zst"));
        let check_archive = archive.clone();
        let check_prefix = canonical.clone();
        let (exists, active) = self
            .spawn_blocking(move || {
                (
                    check_archive.is_file(),
                    check_prefix.is_dir() && is_prefix_active(&check_prefix),
                )
            })
            .await?;
        if !exists {
            bail!("Snapshot not found: {snapshot_id}");
        }
        if active {
            bail!(
                "Wine processes are still running in {}; stop them before restoring a snapshot",
                prefix_folder_name(&canonical)
            );
        }

        self.restore_protected(
            PrefixRestoreRequest {
                archive,
                dest_dir: canonical,
                overwrite: true,
                attach_games: Vec::new(),
                apply_settings_games: Vec::new(),
                recreate_external_symlinks: Vec::new(),
            },
            Some(snapshot_id),
        )
        .await
    }

    /// The caller holds the same lock for the copy and the following write.
    pub(crate) async fn maybe_auto_snapshot_before_tools(
        &self,
        prefix: &Path,
        reason: &str,
    ) -> Result<()> {
        let prefs = self.settings.app().backups.clone();
        if prefs.prefix_snapshots_before_tools {
            self.take_prefix_snapshot_inner(prefix,reason,prefs.prefix_snapshots_keep,None).await?
                .context("Snapshot unavailable. Check prefix initialization, active processes and free space.")?;
        }
        Ok(())
    }

    /// Take an automatic snapshot for `id`'s prefix when switching Wine version
    /// (called off the UI thread from the settings change hook).
    pub(crate) async fn maybe_auto_snapshot_before_wine_change(&self, id: &GameId) {
        let prefs = self.settings.app().backups.clone();
        if !prefs.prefix_snapshots_before_wine_change {
            return;
        }
        let Some(prefix) = self.game_prefix_path(id) else {
            return;
        };
        if let Err(e) =
            Box::pin(self.take_prefix_snapshot(&prefix, "wine_change", prefs.prefix_snapshots_keep))
                .await
        {
            tracing::warn!("automatic prefix snapshot (wine_change) skipped: {e:#}");
        }
    }
}

#[cfg(test)]
mod tests;

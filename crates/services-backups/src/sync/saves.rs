//! Cross-device Ludusavi save indexing, post-session incremental upload,
//! isolated per-device staging, and cross-OS restore orchestration.
//!
//! Each device writes its Ludusavi backups under `Irori sync/devices/<id>/saves/`
//! plus a compact `Irori sync/devices/<id>/saves-index.json` built directly from
//! `mapping.yaml` (zero Ludusavi subprocesses). Other devices read 1 index file
//! per remote computer during sync, show remote backups inline in each game's
//! Save Backups panel, and stage selected backups into `<data>/sync-saves/<id>/`
//! so local `mapping.yaml` files never collide or corrupt.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Paths, StatusKind, util};
use irori_core_io::json_store;
use irori_ludusavi::restore::{self, FileKind, RestoreContext};
use irori_ludusavi::{mapping, undo};
use irori_settings_schema::CopyMode;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::ludusavi::{
    BackupItem, RestorePlan, SavesDone, remove_quietly, undo_dir, write_restore_config,
};
use crate::{Svc, SyncDevice};

use super::copies::{self, CopyKind};
use super::merge::parse_millis;
use super::target::Target;
use super::{default_device_name, os};

/// Layout version of `devices/<device_id>/saves-index.json`.
pub const SAVES_INDEX_VERSION: u32 = 1;
const SAVES_INDEX_FILE: &str = "saves-index.json";

/// Metadata for one Ludusavi backup published by a device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteBackupMeta {
    pub name: String,
    pub when: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub locked: bool,
    pub bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

/// One game's Ludusavi backups on a device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteGameSaves {
    /// Folder name directly under `devices/<device_id>/saves/`.
    pub folder: String,
    /// Relative paths under `devices/<device_id>/saves/<folder>/`.
    pub files: Vec<String>,
    /// Backups parsed from `mapping.yaml`, oldest first.
    pub backups: Vec<RemoteBackupMeta>,
}

/// Lightweight per-device index written at `devices/<device_id>/saves-index.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavesIndex {
    pub version: u32,
    pub device: SyncDevice,
    /// Originating device's home folder (used for cross-OS restore redirects).
    pub home: String,
    /// Ludusavi game title -> backups available on this device.
    pub games: BTreeMap<String, RemoteGameSaves>,
}

/// One remote Ludusavi backup ready to display and restore in the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteBackupItem {
    pub device_id: String,
    pub device_name: String,
    pub device_os: String,
    pub origin_home: String,
    pub title: String,
    pub folder: String,
    pub backup: BackupItem,
    pub parent: Option<String>,
    /// Whether this backup is already staged locally on disk.
    pub cached_locally: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct CachedRemoteSaves {
    /// Target key -> remote device_id -> SavesIndex.
    by_target: BTreeMap<String, BTreeMap<String, SavesIndex>>,
}

static REMOTE_CACHE: Lazy<Mutex<Option<CachedRemoteSaves>>> = Lazy::new(Default::default);

fn cache_file() -> PathBuf {
    Paths::get().state_dir().join("remote-saves-index.json")
}

/// Isolated local staging root for one remote device's Ludusavi backups.
pub(super) fn staging_root(device_id: &str) -> PathBuf {
    Paths::get()
        .data
        .join("sync-saves")
        .join(irori_core::paths::sanitize(device_id))
}

fn with_cache<T>(f: impl FnOnce(&mut CachedRemoteSaves) -> T) -> T {
    let mut guard = REMOTE_CACHE.lock();
    let cache = guard.get_or_insert_with(|| json_store::read_or_default(&cache_file()));
    f(cache)
}

fn save_cache(cache: &CachedRemoteSaves) {
    if let Err(e) = json_store::write(&cache_file(), cache) {
        tracing::warn!("saving remote saves index cache: {e:#}");
    }
}

/// Whether `seg` is a single safe path segment (no separators, traversal, or hidden dotfile).
pub fn is_safe_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && !seg.starts_with('.')
        && !seg.contains(['/', '\\', '\0'])
}

/// Whether `rel` is a safe relative path using `/` separators with no traversal.
pub fn is_safe_rel_path(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && !rel.ends_with('/')
        && !rel.contains(['\\', '\0'])
        && rel.split('/').all(is_safe_segment)
}

/// Return the subset of `files` (relative to `<game_folder>/`) required to
/// restore `backup_id` (and its `parent` full backup when differential).
pub fn files_for_backup<'a>(
    files: &'a [String],
    backup_id: &str,
    parent: Option<&str>,
) -> Vec<&'a str> {
    let mut out = Vec::new();
    for rel in files {
        if !is_safe_rel_path(rel) {
            continue;
        }
        let first = rel.split('/').next().unwrap_or("");
        let needed = rel == "mapping.yaml"
            || first == backup_id
            || parent.is_some_and(|p| first == p)
            || (backup_id == "." && !first.starts_with("backup-"));
        if needed {
            out.push(rel.as_str());
        }
    }
    out
}

/// Inspect Ludusavi's local backup root directly via `mapping.yaml` (no subprocesses).
pub fn build_local_saves_index(root: &Path, device: SyncDevice, home: String) -> SavesIndex {
    let mut games = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return SavesIndex {
            version: SAVES_INDEX_VERSION,
            device,
            home,
            games,
        };
    };
    for entry in entries.flatten() {
        let folder = entry.file_name().to_string_lossy().into_owned();
        if !is_safe_segment(&folder) {
            continue;
        }
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let mapping_path = dir.join("mapping.yaml");
        let Ok(yaml) = std::fs::read_to_string(&mapping_path) else {
            continue;
        };
        let Ok(mapped) = mapping::inspect(&yaml) else {
            continue;
        };
        if mapped.backups.is_empty() {
            continue;
        }
        let title = if mapped.title.trim().is_empty() {
            folder.clone()
        } else {
            mapped.title
        };
        let files: Vec<String> = copies::walk(&dir)
            .into_iter()
            .map(|f| f.rel)
            .filter(|rel| is_safe_rel_path(rel))
            .collect();
        let backups = mapped
            .backups
            .into_iter()
            .map(|b| RemoteBackupMeta {
                name: b.name,
                when: b.when,
                os: b.os,
                comment: b.comment,
                locked: b.locked,
                bytes: b.bytes,
                parent: b.parent,
            })
            .collect();
        games.insert(
            title,
            RemoteGameSaves {
                folder,
                files,
                backups,
            },
        );
    }
    SavesIndex {
        version: SAVES_INDEX_VERSION,
        device,
        home,
        games,
    }
}

/// Return the newest remote backup strictly newer than the newest local backup
/// (or the newest remote backup when there are no local backups yet).
pub fn newer_remote_backup<'a>(
    local: &[BackupItem],
    remote: &'a [RemoteBackupItem],
) -> Option<&'a RemoteBackupItem> {
    let newest_remote = remote.first()?;
    let remote_ms = parse_millis(&newest_remote.backup.when)?;
    let local_ms = local
        .iter()
        .filter_map(|b| parse_millis(&b.when))
        .max()
        .unwrap_or(i64::MIN);
    (remote_ms > local_ms).then_some(newest_remote)
}

fn is_backup_staged(device_id: &str, folder: &str, meta: &RemoteBackupMeta) -> bool {
    if !is_safe_segment(device_id) || !is_safe_segment(folder) {
        return false;
    }
    let game_dir = staging_root(device_id).join(folder);
    if !game_dir.join("mapping.yaml").is_file() {
        return false;
    }
    if meta.name != "." && !game_dir.join(&meta.name).exists() {
        return false;
    }
    if let Some(parent) = &meta.parent
        && !game_dir.join(parent).exists()
    {
        return false;
    }
    true
}

fn current_home_string() -> String {
    dirs::home_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn current_windows_user() -> Option<String> {
    std::env::var("USERNAME")
        .ok()
        .filter(|u| !u.trim().is_empty())
        .or_else(|| {
            dirs::home_dir()
                .and_then(|h| h.file_name().map(|n| n.to_string_lossy().into_owned()))
                .filter(|u| !u.trim().is_empty())
        })
}

impl Svc {
    fn own_sync_device(&self) -> SyncDevice {
        let name = self.settings.app().sync.device_name.trim().to_string();
        SyncDevice {
            id: self.sync().state.lock().device_id.clone(),
            name: if name.is_empty() {
                default_device_name()
            } else {
                name
            },
            os: os().into(),
            irori_version: env!("CARGO_PKG_VERSION").into(),
            updated: util::now_rfc3339(),
        }
    }

    /// Build and upload `devices/<me>/saves-index.json` from Ludusavi's local backup folder.
    pub(super) async fn write_saves_index(
        &self,
        target: &Target,
        base: &str,
        root: &Path,
    ) -> Result<()> {
        let root = root.to_path_buf();
        let device = self.own_sync_device();
        let home = current_home_string();
        let index = self
            .spawn_blocking(move || build_local_saves_index(&root, device, home))
            .await?;
        let bytes = serde_json::to_vec(&index)?;
        let scratch = super::rclone::Scratch::new()?;
        tokio::fs::write(scratch.path(), &bytes).await?;
        target
            .put_file(&format!("{base}/{SAVES_INDEX_FILE}"), scratch.path())
            .await
    }

    /// Upload a single game's newly created Ludusavi backup immediately after a
    /// play session ends (when sync and Automatic Ludusavi saves copy are on).
    pub(crate) async fn upload_game_saves_after_backup(&self, id: &GameId) {
        let prefs = self.settings.app().sync.clone();
        if prefs.copies.saves != CopyMode::Automatic
            || !super::syncs_now(prefs.mode, self.working_offline())
        {
            return;
        }
        if let Err(e) = self.upload_game_saves_inner(id).await {
            tracing::info!("post-session Ludusavi save upload for {id}: {e:#}");
        }
    }

    async fn upload_game_saves_inner(&self, id: &GameId) -> Result<()> {
        let Some(title) = self.ludusavi_title(id).await? else {
            return Ok(());
        };
        let Some(root) = self.ludusavi_backup_root().await else {
            return Ok(());
        };
        let target = self.sync_target().await?.context("Sync is off")?;
        let _guard = copies::lock().await;
        let me = self.sync().state.lock().device_id.clone();
        let base = format!("devices/{me}");

        let root_for_scan = root.clone();
        let title_for_scan = title.clone();
        let folder = self
            .spawn_blocking(move || find_game_backup_folder(&root_for_scan, &title_for_scan))
            .await?;
        let Some(folder) = folder else {
            return Ok(());
        };
        let game_dir = root.join(&folder);
        let folder_for_walk = folder.clone();
        let files = self
            .spawn_blocking(move || {
                copies::walk(&game_dir)
                    .into_iter()
                    .map(|mut f| {
                        f.rel = format!("{folder_for_walk}/{}", f.rel);
                        f
                    })
                    .collect::<Vec<_>>()
            })
            .await?;
        self.write_device_file(&target, &base).await?;
        copies::upload_pending_files(&target, &base, CopyKind::Saves, &files).await?;
        self.write_saves_index(&target, &base, &root).await?;
        Ok(())
    }

    /// Read `devices/<other_id>/saves-index.json` for each remote device seen in
    /// sync (1 file per device) and persist the cache locally.
    pub(super) async fn refresh_remote_saves_index(&self, target: &Target, devices: &[SyncDevice]) {
        let me = self.sync().state.lock().device_id.clone();
        let mut device_ids: Vec<String> = devices
            .iter()
            .filter(|d| d.id != me && is_safe_segment(&d.id))
            .map(|d| d.id.clone())
            .collect();
        if let Ok(entries) = target.list_dir("devices").await {
            for entry in entries {
                if entry.is_dir
                    && entry.name != me
                    && is_safe_segment(&entry.name)
                    && !device_ids.contains(&entry.name)
                {
                    device_ids.push(entry.name);
                }
            }
        }
        let mut fetched = BTreeMap::new();
        for id in device_ids {
            let Ok(scratch) = super::rclone::Scratch::new() else {
                continue;
            };
            let rel = format!("devices/{id}/{SAVES_INDEX_FILE}");
            if target.get_file(&rel, scratch.path()).await.is_err() {
                continue;
            }
            let Ok(bytes) = tokio::fs::read(scratch.path()).await else {
                continue;
            };
            match serde_json::from_slice::<SavesIndex>(&bytes) {
                Ok(index) if index.version <= SAVES_INDEX_VERSION && index.device.id == id => {
                    fetched.insert(id, index);
                }
                Ok(_) => tracing::debug!("remote saves index {id}: skipped version/id mismatch"),
                Err(e) => tracing::debug!("remote saves index {id}: {e:#}"),
            }
        }
        let target_key = target.key();
        with_cache(|cache| {
            if fetched.is_empty() {
                cache.by_target.remove(&target_key);
            } else {
                cache.by_target.insert(target_key, fetched);
            }
            save_cache(cache);
        });
    }

    fn current_target_key(&self) -> Option<String> {
        let prefs = self.settings.app().sync.clone();
        match prefs.mode {
            irori_settings_schema::SyncMode::Off => None,
            irori_settings_schema::SyncMode::Folder => {
                let path = irori_core::paths::expand_home(prefs.folder.trim());
                Some(format!("folder:{}", path.display()))
            }
            irori_settings_schema::SyncMode::Webdav => {
                let user = self.webdav_username().unwrap_or_default();
                Some(format!("webdav:{user}@{}", prefs.webdav_url.trim()))
            }
            irori_settings_schema::SyncMode::Rclone => {
                Some(format!("rclone:{}", prefs.rclone_remote.trim()))
            }
            irori_settings_schema::SyncMode::GoogleDrive => {
                Some(self.gdrive_target_key(&prefs.gdrive_folder))
            }
        }
    }

    /// Other devices known from the cached remote saves index (zero network I/O).
    pub fn remote_saves_devices(&self) -> Vec<SyncDevice> {
        let Some(key) = self.current_target_key() else {
            return Vec::new();
        };
        let mut out: Vec<SyncDevice> = with_cache(|cache| {
            cache
                .by_target
                .get(&key)
                .map(|m| m.values().map(|idx| idx.device.clone()).collect())
                .unwrap_or_default()
        });
        util::sort_by(&mut out, |a, b| b.updated.cmp(&a.updated));
        out
    }

    /// Cached remote Ludusavi backups matching `title`, sorted newest-first.
    pub fn remote_ludusavi_backups(&self, title: &str) -> Vec<RemoteBackupItem> {
        let Some(key) = self.current_target_key() else {
            return Vec::new();
        };
        let me = self.sync().state.lock().device_id.clone();
        let mut out = Vec::new();
        with_cache(|cache| {
            let Some(devices) = cache.by_target.get(&key) else {
                return;
            };
            for (device_id, index) in devices {
                if device_id == &me || !is_safe_segment(device_id) {
                    continue;
                }
                let matched = index.games.get(title).or_else(|| {
                    index
                        .games
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(title))
                        .map(|(_, v)| v)
                });
                let Some(game) = matched else {
                    continue;
                };
                if !is_safe_segment(&game.folder) {
                    continue;
                }
                for meta in &game.backups {
                    let cached_locally = is_backup_staged(device_id, &game.folder, meta);
                    out.push(RemoteBackupItem {
                        device_id: device_id.clone(),
                        device_name: index.device.name.clone(),
                        device_os: index.device.os.clone(),
                        origin_home: index.home.clone(),
                        title: title.to_string(),
                        folder: game.folder.clone(),
                        backup: BackupItem {
                            id: meta.name.clone(),
                            when: meta.when.clone(),
                            bytes: meta.bytes,
                            differential: meta.parent.is_some()
                                || meta.name.trim_end_matches(".zip").ends_with("-diff"),
                            locked: meta.locked,
                            comment: meta.comment.clone(),
                        },
                        parent: meta.parent.clone(),
                        cached_locally,
                    });
                }
            }
        });
        util::sort_by(&mut out, |a, b| {
            parse_millis(&b.backup.when)
                .unwrap_or(0)
                .cmp(&parse_millis(&a.backup.when).unwrap_or(0))
                .then_with(|| a.device_name.cmp(&b.device_name))
        });
        out
    }

    /// Stage `remote`'s `mapping.yaml` and required backup files into
    /// `<data>/sync-saves/<device_id>/` and return that staging root.
    pub async fn stage_remote_backup(&self, remote: &RemoteBackupItem) -> Result<PathBuf> {
        if !is_safe_segment(&remote.device_id) || !is_safe_segment(&remote.folder) {
            bail!("Invalid remote backup path");
        }
        let stage_root = staging_root(&remote.device_id);
        let game_dir = stage_root.join(&remote.folder);
        self.ensure_gdrive_account_cached().await;
        let target_key = self.current_target_key().context("Sync is off")?;
        let needed_files: Vec<String> = with_cache(|cache| {
            let files = cache
                .by_target
                .get(&target_key)
                .and_then(|d| d.get(&remote.device_id))
                .and_then(|idx| {
                    idx.games
                        .get(&remote.title)
                        .or_else(|| idx.games.values().find(|g| g.folder == remote.folder))
                })
                .map(|g| {
                    files_for_backup(&g.files, &remote.backup.id, remote.parent.as_deref())
                        .into_iter()
                        .map(str::to_string)
                        .collect()
                });
            files.unwrap_or_default()
        });
        let prefs = self.settings.app().sync.clone();
        if !super::syncs_now(prefs.mode, self.working_offline()) {
            let meta = RemoteBackupMeta {
                name: remote.backup.id.clone(),
                parent: remote.parent.clone(),
                ..Default::default()
            };
            if is_backup_staged(&remote.device_id, &remote.folder, &meta) {
                return Ok(stage_root);
            }
            bail!("Connect to sync storage to download this backup");
        }
        let target = self.sync_target().await?.context("Sync is off")?;
        let remote_base = format!("devices/{}/saves/{}", remote.device_id, remote.folder);
        for rel in needed_files {
            if !is_safe_rel_path(&rel) {
                continue;
            }
            let dest = rel
                .split('/')
                .fold(game_dir.clone(), |p, part| p.join(part));
            let is_mapping = rel == "mapping.yaml";
            if !is_mapping
                && tokio::fs::metadata(&dest)
                    .await
                    .is_ok_and(|m| m.is_file() && m.len() > 0)
            {
                continue;
            }
            target
                .get_file(&format!("{remote_base}/{rel}"), &dest)
                .await?;
        }
        if !game_dir.join("mapping.yaml").is_file() {
            bail!("The remote backup is incomplete");
        }
        Ok(stage_root)
    }

    async fn remote_restore_plan(
        &self,
        id: &GameId,
        remote: &RemoteBackupItem,
        registry: bool,
    ) -> Result<(
        irori_ludusavi::client::Ludusavi,
        String,
        PathBuf,
        restore::Plan,
        Option<PathBuf>,
        Vec<PathBuf>,
    )> {
        let game = self.game(id).context("The game is not in the library")?;
        let ludusavi = self.require_ludusavi().await?;
        let staged_root = self.stage_remote_backup(remote).await?;
        let title = remote.title.clone();
        let op = ludusavi
            .restore(
                &title,
                Some(&remote.backup.id),
                Some(&staged_root),
                true,
                None,
            )
            .await?;
        if op.unknown || op.title.is_none() {
            bail!(
                "Ludusavi has no backup {} of {} from {}",
                remote.backup.id,
                game.title,
                remote.device_name
            );
        }
        let files: Vec<(String, u64)> = op
            .files
            .iter()
            .filter(|f| !f.ignored)
            .map(|f| (f.path.clone(), f.bytes))
            .collect();
        let current = self.ludusavi_wine_prefix(&game);
        let user = if cfg!(windows) {
            current_windows_user()
        } else {
            current.as_deref().and_then(restore::wine_user)
        };
        let home = dirs::home_dir();
        let origin_home =
            (!remote.origin_home.trim().is_empty()).then_some(remote.origin_home.as_str());
        let custom_paths = self.validated_custom_save_paths(id).await?;
        let single_custom = (custom_paths.len() == 1)
            .then(|| custom_paths.first().map(PathBuf::as_path))
            .flatten();
        let plan = restore::plan_with_context(
            &files,
            RestoreContext {
                current_prefix: current.as_deref(),
                current_user: user.as_deref(),
                current_home: home.as_deref(),
                origin_home,
                custom_save_folder: single_custom,
                windows_host: cfg!(windows),
                registry,
            },
        );
        Ok((ludusavi, title, staged_root, plan, current, custom_paths))
    }

    /// Preview restoring a backup from another computer, staging it first.
    pub async fn preview_remote_restore(
        &self,
        id: &GameId,
        remote: &RemoteBackupItem,
        registry: bool,
    ) -> Result<RestorePlan> {
        let (_, _, _, plan, current, _) = self.remote_restore_plan(id, remote, registry).await?;
        Ok(RestorePlan {
            files: plan.included().count(),
            bytes: plan.included().map(|f| f.bytes).sum(),
            moved_from: plan.moved_from.as_ref().map(PathBuf::from),
            moved_into: plan.moved_into.as_ref().map(PathBuf::from),
            redirect_kind: plan.redirect_kind,
            into: current,
            has_registry: plan.files.iter().any(|f| f.kind == FileKind::Registry),
            left_out_registry: plan.left_out(FileKind::Registry),
            left_out_other_prefix: plan.left_out(FileKind::OtherPrefix),
            left_out_no_place: plan.left_out(FileKind::NoPlace),
        })
    }

    /// Restore a backup from another computer into this game's current save
    /// location, keeping an automatic local Undo snapshot first.
    pub async fn restore_remote_saves(
        &self,
        id: &GameId,
        remote: &RemoteBackupItem,
        registry: bool,
    ) -> Result<SavesDone> {
        let game = self.game(id).context("The game is not in the library")?;
        if self.is_running(id) {
            bail!("Close {} before restoring its saves", game.title);
        }
        if self.statuses.is_busy(id) {
            bail!("another operation is in progress");
        }
        let _guard = self.statuses.guard(id, StatusKind::SyncingSaves);
        let (ludusavi, title, staged_root, plan, _, custom_paths) =
            self.remote_restore_plan(id, remote, registry).await?;
        if plan.included().next().is_none() {
            bail!("Nothing of this backup can be restored here");
        }
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%3fZ").to_string();
        let needs_config = !plan.redirects.is_empty() || plan.files.iter().any(|f| !f.included);
        let config_dir = if needs_config {
            let own = ludusavi.config_path().await?;
            let dir = Paths::get().cache.join("ludusavi-restore").join(&stamp);
            let (plan, title, made) = (plan.clone(), title.clone(), dir.clone());
            self.spawn_blocking(move || write_restore_config(&own, &made, &title, &plan))
                .await
                .context("Couldn’t prepare the restore")??;
            Some(dir)
        } else {
            None
        };

        let targets: Vec<PathBuf> = plan.included().map(|f| PathBuf::from(&f.target)).collect();
        let (undo_at, when, backup_id, kept_as) = (
            undo_dir(id),
            util::now_rfc3339(),
            remote.backup.id.clone(),
            stamp.clone(),
        );
        let kept = self
            .spawn_blocking(move || undo::save(&undo_at, &kept_as, &when, &backup_id, &targets))
            .await
            .context("Couldn’t keep a copy of the current saves")
            .and_then(|r| r);
        if let Err(e) = kept {
            remove_quietly(config_dir.as_deref());
            return Err(e);
        }

        let result = ludusavi
            .restore_with_shared(
                &title,
                Some(&remote.backup.id),
                Some(&staged_root),
                false,
                config_dir.as_deref(),
                &custom_paths,
            )
            .await;
        remove_quietly(config_dir.as_deref());
        let op = result?;
        if op.unknown || op.title.is_none() {
            bail!(
                "Ludusavi has no backup {} of {}",
                remote.backup.id,
                game.title
            );
        }
        Ok(SavesDone {
            title,
            files: op.files.iter().filter(|f| !f.ignored).count(),
            bytes: op.bytes(),
            failed: op.failed().count() + op.registry_failed,
            change: op.change,
        })
    }
}

fn find_game_backup_folder(root: &Path, title: &str) -> Option<String> {
    let entries = std::fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let folder = entry.file_name().to_string_lossy().into_owned();
        if !is_safe_segment(&folder) || !entry.path().is_dir() {
            continue;
        }
        let Ok(yaml) = std::fs::read_to_string(entry.path().join("mapping.yaml")) else {
            continue;
        };
        if let Ok(mapped) = mapping::inspect(&yaml)
            && mapped.title.eq_ignore_ascii_case(title)
        {
            return Some(folder);
        }
    }
    None
}

#[cfg(test)]
#[path = "saves_tests.rs"]
mod tests;

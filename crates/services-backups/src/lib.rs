//! Library backups, Ludusavi save backups, prefix backups and snapshots,
//! save snapshots, library sync, and removed store games service extensions for
//! [`irori_services::Backend`].

#![forbid(unsafe_code)]

use std::any::Any;
use std::future::Future;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use irori_core::{GameId, GameInfo, async_trait, cmd_spec::CancellationToken};
use irori_ludusavi::client::{Ludusavi, TitleMatch};
use irori_services::Backend;
use irori_services::backup_paths::Remap;
use irori_services::extensions::{LaunchHook, PeriodicTask, SessionHandle};
use irori_services::local_tasks::LocalTaskId;
use irori_settings_schema::GameSettings;
use irori_sync::rclone;
use parking_lot::RwLock;

pub mod backup;
mod backup_restore;
pub mod backup_schedule;
mod ext_impl;
pub mod ludusavi;
mod ludusavi_actions;
mod ludusavi_custom;
pub mod manual_sessions;
pub mod prefix_backup;
pub mod prefix_snapshots;
pub mod removed_games;
pub mod save_snapshots;
pub mod sync;
#[cfg(test)]
mod tests;

pub use backup::{
    Backup, BackupParts, ExportFormat, InstallRecord, PathCheck, PathKind, RestoreSummary,
};
pub use backup_restore::remap_from_located;
pub use backup_schedule::{BackupEntry, BackupKind, BackupStatus};
pub use irori_sync::GDriveOAuthApp;
pub use ludusavi::{
    BackupItem, CustomSaveFolder, GameBackups, LudusaviInfo, RedirectKind, RestorePlan, SavesDone,
    SavesKeeper,
};
pub use manual_sessions::{ManualSession, ManualSessionDate};
pub use prefix_backup::*;
pub use prefix_snapshots::PrefixSnapshot;
pub use removed_games::{
    RemovalReport, RemovedEntry, RemovedGamesServiceExt, has_removed_games, parse_removed_keys,
    removed_entries, store_display_name,
};
pub use save_snapshots::SaveSnapshot;
pub use sync::copies::{CopyKind, CopyReport, CopySize, CopyStatus};
pub use sync::{
    LocalSideloadApp, RcloneInfo, RemoteBackupItem, RemoteSideload, SideloadSyncBridge,
    SyncConflict, SyncDevice, SyncReport, SyncStatus, SyncedSideloadCreate, WebDavLogin,
    newer_remote_backup,
};

#[derive(Default)]
pub(crate) struct SideloadSyncBridgeCell(pub(crate) RwLock<Option<Arc<dyn SideloadSyncBridge>>>);

/// Thin wrapper around `&Backend` enabling modular inherent `impl Svc`
/// blocks across submodules without violating Rust's orphan rule.
#[derive(Clone)]
pub(crate) struct Svc(pub(crate) Backend);

impl Deref for Svc {
    type Target = Backend;
    fn deref(&self) -> &Backend {
        &self.0
    }
}

impl Svc {
    pub(crate) fn backups(&self) -> Arc<backup_schedule::BackupScheduler> {
        self.get_or_init_extension(backup_schedule::BackupScheduler::load)
    }

    pub(crate) fn sync(&self) -> Arc<sync::SyncService> {
        self.get_or_init_extension(sync::SyncService::load)
    }

    pub(crate) fn sideload_sync_bridge(&self) -> Arc<SideloadSyncBridgeCell> {
        self.get_or_init_extension(SideloadSyncBridgeCell::default)
    }
}

/// Extension methods adding library backups, Ludusavi save backups, prefix
/// backups/snapshots, save snapshots, and library sync to [`Backend`].
pub trait BackupsServiceExt {
    fn create_backup(&self, parts: BackupParts) -> Result<Backup>;
    fn write_backup(&self, path: &Path, parts: BackupParts) -> Result<()>;
    /// Save a standalone copy with optional downloaded art and Wine prefixes.
    fn save_backup_copy(
        &self,
        path: PathBuf,
        parts: BackupParts,
        art: bool,
        prefixes: bool,
    ) -> impl Future<Output = Result<()>> + Send;
    fn read_backup(path: &Path) -> Result<Backup>;
    fn restore_backup(&self, backup: &Backup, parts: BackupParts) -> Result<RestoreSummary>;
    fn exported_games(&self) -> Vec<backup::ExportedGame>;
    fn export_games(&self, path: &Path, format: ExportFormat) -> Result<usize>;
    fn estimate_library_prefixes(
        &self,
    ) -> impl Future<Output = backup::bundle::LibraryPrefixesEstimate> + Send;
    fn start_write_backup_bundle(
        &self,
        dest_path: PathBuf,
        parts: BackupParts,
    ) -> impl Future<Output = Result<LocalTaskId>> + Send;
    fn start_restore_bundle_prefixes(
        &self,
        bundle_path: PathBuf,
        backup: Backup,
        user_remaps: Vec<Remap>,
    ) -> impl Future<Output = Result<Option<LocalTaskId>>> + Send;
    fn restore_bundle_prefixes(
        &self,
        bundle_path: &Path,
        backup: &Backup,
        user_remaps: &[Remap],
    ) -> impl Future<Output = Result<usize>> + Send;
    fn plan_restore(
        &self,
        backup: &Backup,
        parts: BackupParts,
        remaps: &[Remap],
    ) -> impl Future<Output = Vec<PathCheck>> + Send;
    fn restore_backup_with(
        &self,
        backup: &Backup,
        parts: BackupParts,
        user_remaps: &[Remap],
    ) -> impl Future<Output = Result<RestoreSummary>> + Send;
    fn backup_status(&self) -> BackupStatus;
    fn scheduled_backups(&self) -> Vec<BackupEntry>;
    fn back_up_now(&self) -> impl Future<Output = Result<PathBuf>> + Send;
    fn restore_backup_art(&self, backup: &Path) -> Result<usize>;

    fn ludusavi(&self) -> impl Future<Output = Option<Ludusavi>> + Send;
    fn ludusavi_info(&self) -> impl Future<Output = Option<LudusaviInfo>> + Send;
    fn install_ludusavi(
        &self,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<LudusaviInfo>> + Send;
    fn ludusavi_wine_prefix(&self, game: &GameInfo) -> Option<PathBuf>;
    fn saves_keeper(&self, id: &GameId) -> SavesKeeper;
    fn ludusavi_title(&self, id: &GameId) -> impl Future<Output = Result<Option<String>>> + Send;
    fn ludusavi_search(&self, text: &str) -> impl Future<Output = Result<Vec<TitleMatch>>> + Send;
    fn set_ludusavi_title(&self, id: &GameId, title: Option<&str>);
    fn add_custom_save_path(
        &self,
        id: &GameId,
        path: PathBuf,
    ) -> impl Future<Output = Result<Vec<String>>> + Send;
    fn remove_custom_save_path(&self, id: &GameId, path: &Path) -> Result<Vec<String>>;
    fn ludusavi_backups(&self, id: &GameId) -> impl Future<Output = Result<GameBackups>> + Send;
    fn back_up_saves(&self, id: &GameId) -> impl Future<Output = Result<SavesDone>> + Send;
    fn preview_restore(
        &self,
        id: &GameId,
        backup: &str,
        registry: bool,
    ) -> impl Future<Output = Result<RestorePlan>> + Send;
    fn restore_saves(
        &self,
        id: &GameId,
        backup: &str,
        registry: bool,
    ) -> impl Future<Output = Result<SavesDone>> + Send;
    fn undo_restore(&self, id: &GameId) -> impl Future<Output = Result<usize>> + Send;
    fn set_saves_backup_locked(
        &self,
        id: &GameId,
        backup: &str,
        locked: bool,
    ) -> impl Future<Output = Result<()>> + Send;
    fn set_saves_backup_comment(
        &self,
        id: &GameId,
        backup: &str,
        comment: &str,
    ) -> impl Future<Output = Result<()>> + Send;
    fn delete_saves_backup(
        &self,
        id: &GameId,
        backup: &str,
    ) -> impl Future<Output = Result<usize>> + Send;
    fn ensure_ludusavi(
        &self,
        cancel: CancellationToken,
        on_installing: impl FnOnce() + Send,
    ) -> impl Future<Output = Result<(Ludusavi, bool)>> + Send;
    fn back_up_saves_or_install(
        &self,
        id: &GameId,
        on_installing: impl FnOnce() + Send,
    ) -> impl Future<Output = Result<SavesDone>> + Send;
    fn find_save_folder(
        &self,
        id: &GameId,
        on_installing: impl FnOnce() + Send,
    ) -> impl Future<Output = Result<Option<PathBuf>>> + Send;

    fn save_snapshots(&self, id: &GameId) -> impl Future<Output = Vec<SaveSnapshot>> + Send;
    fn restore_save_snapshot(
        &self,
        id: &GameId,
        snapshot: &str,
    ) -> impl Future<Output = Result<u64>> + Send;

    fn game_prefix_path(&self, id: &GameId) -> Option<PathBuf>;
    fn inspect_prefix_for_backup(
        &self,
        prefix: &Path,
    ) -> impl Future<Output = Result<PrefixBackupInspection>> + Send;
    fn stop_prefix_for_backup(&self, prefix: &Path) -> impl Future<Output = Result<()>> + Send;
    fn prefix_destination_exists(&self, path: PathBuf) -> impl Future<Output = bool> + Send;
    fn start_prefix_backup(
        &self,
        req: PrefixBackupRequest,
    ) -> impl Future<Output = Result<LocalTaskId>> + Send;
    fn inspect_prefix_archive(
        &self,
        archive: &Path,
    ) -> impl Future<Output = Result<PrefixRestorePlan>> + Send;
    fn start_prefix_restore(
        &self,
        req: PrefixRestoreRequest,
    ) -> impl Future<Output = Result<LocalTaskId>> + Send;
    fn list_prefix_snapshots(
        &self,
        prefix: &Path,
    ) -> impl Future<Output = Vec<PrefixSnapshot>> + Send;
    fn delete_prefix_snapshot(
        &self,
        prefix: &Path,
        snapshot_id: &str,
    ) -> impl Future<Output = Result<()>> + Send;
    fn take_prefix_snapshot(
        &self,
        prefix: &Path,
        reason: &str,
        keep: u32,
    ) -> impl Future<Output = Result<Option<PrefixSnapshot>>> + Send;
    fn restore_prefix_snapshot(
        &self,
        prefix: &Path,
        snapshot_id: &str,
    ) -> impl Future<Output = Result<LocalTaskId>> + Send;

    fn sync_status(&self) -> SyncStatus;
    fn clear_sync_conflicts(&self);
    fn sync_now(&self) -> impl Future<Output = Result<SyncReport>> + Send;
    fn cloud_copies_status(&self) -> Vec<CopyStatus>;
    fn cloud_copy_sizes(&self) -> impl Future<Output = Result<Vec<CopySize>>> + Send;
    fn send_cloud_copies(
        &self,
        only: Option<CopyKind>,
    ) -> impl Future<Output = Result<Vec<CopyReport>>> + Send;
    fn cloud_devices(&self) -> impl Future<Output = Result<Vec<SyncDevice>>> + Send;
    fn bring_back_cloud_copies(
        &self,
        device: &SyncDevice,
        kind: CopyKind,
    ) -> impl Future<Output = Result<usize>> + Send;
    fn remote_saves_devices(&self) -> Vec<SyncDevice>;
    fn remote_ludusavi_backups(&self, title: &str) -> Vec<RemoteBackupItem>;
    fn stage_remote_backup(
        &self,
        remote: &RemoteBackupItem,
    ) -> impl Future<Output = Result<PathBuf>> + Send;
    fn preview_remote_restore(
        &self,
        id: &GameId,
        remote: &RemoteBackupItem,
        registry: bool,
    ) -> impl Future<Output = Result<RestorePlan>> + Send;
    fn restore_remote_saves(
        &self,
        id: &GameId,
        remote: &RemoteBackupItem,
        registry: bool,
    ) -> impl Future<Output = Result<SavesDone>> + Send;
    fn set_sideload_sync_bridge(&self, bridge: Arc<dyn SideloadSyncBridge>);
    fn add_remote_sideload(&self, app_name: &str) -> impl Future<Output = Result<GameId>> + Send;
    fn add_all_remote_sideloads(
        &self,
    ) -> impl Future<Output = Result<Vec<(RemoteSideload, GameId)>>> + Send;
    fn dismiss_remote_sideload(&self, app_name: &str);
    fn restore_dismissed_sideloads(&self);
    fn webdav_username(&self) -> Option<String>;
    fn set_webdav_login(&self, login: Option<WebDavLogin>) -> Result<()>;
    fn gdrive_account(&self) -> Option<String>;
    fn gdrive_has_builtin_oauth(&self) -> bool;
    fn gdrive_has_custom_oauth(&self) -> bool;
    fn gdrive_oauth_configured(&self) -> bool;
    fn gdrive_custom_client_id(&self) -> Option<String>;
    fn set_gdrive_oauth_app(&self, app: Option<GDriveOAuthApp>) -> Result<()>;
    /// Read and seal a Google Cloud Console desktop OAuth JSON file; call off the UI thread.
    fn import_gdrive_oauth_json_file(&self, path: &Path) -> Result<String>;
    fn sign_in_gdrive(
        &self,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<String>> + Send;
    /// Reopen the active in-flight Google Drive sign-in URL in the browser.
    fn reopen_gdrive_sign_in_browser(&self) -> Result<()>;
    /// Blocking secret/filesystem I/O: call off the UI thread.
    fn sign_out_gdrive(&self) -> Result<()>;
    fn rclone(&self) -> impl Future<Output = Option<rclone::Rclone>> + Send;
    fn rclone_info(&self) -> impl Future<Output = Option<RcloneInfo>> + Send;

    fn list_manual_sessions(&self, id: &GameId) -> Vec<ManualSession>;
    fn add_manual_session(
        &self,
        id: &GameId,
        date: ManualSessionDate,
        seconds: u64,
    ) -> Result<ManualSession>;
    fn edit_manual_session(
        &self,
        id: &GameId,
        manual_id: &str,
        date: ManualSessionDate,
        seconds: u64,
    ) -> Result<ManualSession>;
    fn remove_manual_session(&self, id: &GameId, manual_id: &str) -> Result<bool>;
}

struct PeriodicBackupSession {
    stop: CancellationToken,
    task: irori_core::task::TaskHandle<()>,
}

#[async_trait]
impl SessionHandle for PeriodicBackupSession {
    async fn stop(self: Box<Self>) {
        self.stop.cancel();
        if let Err(e) = self.task.await {
            tracing::debug!("periodic save backup task ended: {e}");
        }
    }
}

struct BackupsLaunchHook {
    sync: Arc<sync::SyncService>,
}

#[async_trait]
impl LaunchHook for BackupsLaunchHook {
    fn on_session_started(
        &self,
        backend: &Backend,
        id: &GameId,
        game: &GameInfo,
        settings: &GameSettings,
        _pid: u32,
        _sound_app: Option<String>,
    ) -> Option<Box<dyn SessionHandle>> {
        if settings.ludusavi_interval == 0 {
            return None;
        }
        let stop = CancellationToken::new();
        let (b, id, title) = (backend.clone(), id.clone(), game.title.clone());
        let every = ludusavi::backup_interval(settings.ludusavi_interval);
        let until = stop.clone();
        let task = backend.spawn(async move {
            Svc(b.clone())
                .back_up_while_playing(id, title, every, until)
                .await
        });
        Some(Box::new(PeriodicBackupSession { stop, task }))
    }

    fn lock_playtime(&self) -> Option<Box<dyn Any + Send>> {
        Some(Box::new(self.sync.playtime_guard_owned()))
    }

    async fn on_session_finished(
        &self,
        backend: &Backend,
        id: &GameId,
        title: &str,
        settings: &GameSettings,
        _mods_deployed: bool,
    ) {
        if settings.ludusavi_auto_backup {
            Svc(backend.clone()).back_up_after_session(id, title).await;
            let (b, id) = (backend.clone(), id.clone());
            irori_core::task::spawn(async move {
                Svc(b.clone()).upload_game_saves_after_backup(&id).await;
            });
        }
    }
}

struct BackupsPeriodicTask;

#[async_trait]
impl PeriodicTask for BackupsPeriodicTask {
    async fn run_periodic(&self, backend: &Backend) {
        Svc(backend.clone()).sync_when_due().await;
        Svc(backend.clone()).cloud_copies_when_due().await;
        Svc(backend.clone()).back_up_when_due().await;
    }
}

mod hooks;
use hooks::BackupsSaveSnapshotHook;

/// Register backup scheduler, library sync, save/prefix snapshot hooks, and
/// startup backup/sync tasks on `backend`.
pub fn register(backend: &Backend) {
    let _backups = Svc(backend.clone()).backups();
    let sync = Svc(backend.clone()).sync();
    let _bridge = Svc(backend.clone()).sideload_sync_bridge();
    backend.register_launch_hook(Arc::new(BackupsLaunchHook { sync }));
    backend.register_periodic_task(Arc::new(BackupsPeriodicTask));
    backend.register_save_snapshot_hook(Arc::new(BackupsSaveSnapshotHook));
    Svc(backend.clone()).wire_prefix_snapshot_hooks();
    if backend.is_interactive() {
        let b = backend.clone();
        backend.spawn(async move { Svc(b.clone()).back_up_before_update().await });
        if !backend.is_isolated() {
            let b = backend.clone();
            backend.spawn(async move {
                b.wait_until_stores_ready(Duration::from_secs(60)).await;
                Svc(b.clone()).sync_when_due().await;
                Svc(b.clone()).back_up_when_due().await;
            });
        }
    }
}

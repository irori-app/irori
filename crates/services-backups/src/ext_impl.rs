//! [`BackupsServiceExt`] implementation delegating [`Backend`] calls to [`Svc`].

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_core::{GameId, GameInfo};
use irori_ludusavi::client::{Ludusavi, TitleMatch};
use irori_services::Backend;
use irori_services::backup_paths::Remap;
use irori_services::local_tasks::LocalTaskId;
use irori_sync::rclone;

use crate::{
    Backup, BackupEntry, BackupParts, BackupStatus, BackupsServiceExt, CopyKind, CopyReport,
    CopySize, CopyStatus, ExportFormat, GDriveOAuthApp, GameBackups, LudusaviInfo, ManualSession,
    ManualSessionDate, PathCheck, PrefixBackupInspection, PrefixBackupRequest, PrefixRestorePlan,
    PrefixRestoreRequest, PrefixSnapshot, RcloneInfo, RemoteBackupItem, RemoteSideload,
    RestorePlan, RestoreSummary, SaveSnapshot, SavesDone, SavesKeeper, SideloadSyncBridge, Svc,
    SyncDevice, SyncReport, SyncStatus, WebDavLogin, backup, backup_schedule, save_snapshots,
};

impl BackupsServiceExt for Backend {
    fn create_backup(&self, parts: BackupParts) -> Result<Backup> {
        Svc(self.clone()).create_backup(parts)
    }
    fn write_backup(&self, path: &Path, parts: BackupParts) -> Result<()> {
        Svc(self.clone()).write_backup(path, parts)
    }
    async fn save_backup_copy(
        &self,
        path: PathBuf,
        parts: BackupParts,
        art: bool,
        prefixes: bool,
    ) -> Result<()> {
        let svc = Svc(self.clone());
        if prefixes {
            svc.start_write_backup_bundle(path, parts, art).await?;
            return Ok(());
        }
        if !parts.any() && !art {
            anyhow::bail!("Select backup contents before saving");
        }
        self.spawn_blocking(move || {
            backup_schedule::with_art(
                &path,
                art,
                parts.any(),
                &irori_core::cmd_spec::CancellationToken::new(),
                || svc.write_backup(&path, parts),
            )
        })
        .await?
    }

    fn read_backup(path: &Path) -> Result<Backup> {
        Svc::read_backup(path)
    }
    fn restore_backup(&self, backup: &Backup, parts: BackupParts) -> Result<RestoreSummary> {
        Svc(self.clone()).restore_backup(backup, parts)
    }
    fn exported_games(&self) -> Vec<backup::ExportedGame> {
        Svc(self.clone()).exported_games()
    }
    fn export_games(&self, path: &Path, format: ExportFormat) -> Result<usize> {
        Svc(self.clone()).export_games(path, format)
    }
    async fn estimate_library_prefixes(&self) -> backup::bundle::LibraryPrefixesEstimate {
        Svc(self.clone()).estimate_library_prefixes().await
    }
    async fn start_write_backup_bundle(
        &self,
        dest_path: PathBuf,
        parts: BackupParts,
    ) -> Result<LocalTaskId> {
        Svc(self.clone())
            .start_write_backup_bundle(dest_path, parts, false)
            .await
    }
    async fn start_restore_bundle_prefixes(
        &self,
        bundle_path: PathBuf,
        backup: Backup,
        user_remaps: Vec<Remap>,
    ) -> Result<Option<LocalTaskId>> {
        Svc(self.clone())
            .start_restore_bundle_prefixes(bundle_path, backup, user_remaps)
            .await
    }
    async fn restore_bundle_prefixes(
        &self,
        bundle_path: &Path,
        backup: &Backup,
        user_remaps: &[Remap],
    ) -> Result<usize> {
        Svc(self.clone())
            .restore_bundle_prefixes(bundle_path, backup, user_remaps)
            .await
    }
    async fn plan_restore(
        &self,
        backup: &Backup,
        parts: BackupParts,
        remaps: &[Remap],
    ) -> Vec<PathCheck> {
        Svc(self.clone()).plan_restore(backup, parts, remaps).await
    }
    async fn restore_backup_with(
        &self,
        backup: &Backup,
        parts: BackupParts,
        user_remaps: &[Remap],
    ) -> Result<RestoreSummary> {
        Svc(self.clone())
            .restore_backup_with(backup, parts, user_remaps)
            .await
    }
    fn backup_status(&self) -> BackupStatus {
        Svc(self.clone()).backup_status()
    }
    fn scheduled_backups(&self) -> Vec<BackupEntry> {
        Svc(self.clone()).scheduled_backups()
    }
    async fn back_up_now(&self) -> Result<PathBuf> {
        Svc(self.clone()).back_up_now().await
    }
    fn restore_backup_art(&self, backup: &Path) -> Result<usize> {
        Svc(self.clone()).restore_backup_art(backup)
    }
    async fn ludusavi(&self) -> Option<Ludusavi> {
        Svc(self.clone()).ludusavi().await
    }
    async fn ludusavi_info(&self) -> Option<LudusaviInfo> {
        Svc(self.clone()).ludusavi_info().await
    }
    async fn install_ludusavi(&self, cancel: CancellationToken) -> Result<LudusaviInfo> {
        Svc(self.clone()).install_ludusavi(cancel).await
    }
    fn ludusavi_wine_prefix(&self, game: &GameInfo) -> Option<PathBuf> {
        Svc(self.clone()).ludusavi_wine_prefix(game)
    }
    fn saves_keeper(&self, id: &GameId) -> SavesKeeper {
        Svc(self.clone()).saves_keeper(id)
    }
    async fn ludusavi_title(&self, id: &GameId) -> Result<Option<String>> {
        Svc(self.clone()).ludusavi_title(id).await
    }
    async fn ludusavi_search(&self, text: &str) -> Result<Vec<TitleMatch>> {
        Svc(self.clone()).ludusavi_search(text).await
    }
    fn set_ludusavi_title(&self, id: &GameId, title: Option<&str>) {
        Svc(self.clone()).set_ludusavi_title(id, title)
    }
    async fn add_custom_save_path(&self, id: &GameId, path: PathBuf) -> Result<Vec<String>> {
        Svc(self.clone()).add_custom_save_path(id, path).await
    }
    fn remove_custom_save_path(&self, id: &GameId, path: &Path) -> Result<Vec<String>> {
        Svc(self.clone()).remove_custom_save_path(id, path)
    }
    async fn ludusavi_backups(&self, id: &GameId) -> Result<GameBackups> {
        Svc(self.clone()).ludusavi_backups(id).await
    }
    async fn back_up_saves(&self, id: &GameId) -> Result<SavesDone> {
        Svc(self.clone()).back_up_saves(id).await
    }
    async fn preview_restore(
        &self,
        id: &GameId,
        backup: &str,
        registry: bool,
    ) -> Result<RestorePlan> {
        Svc(self.clone())
            .preview_restore(id, backup, registry)
            .await
    }
    async fn restore_saves(&self, id: &GameId, backup: &str, registry: bool) -> Result<SavesDone> {
        Svc(self.clone()).restore_saves(id, backup, registry).await
    }
    async fn undo_restore(&self, id: &GameId) -> Result<usize> {
        Svc(self.clone()).undo_restore(id).await
    }
    async fn set_saves_backup_locked(&self, id: &GameId, backup: &str, locked: bool) -> Result<()> {
        Svc(self.clone())
            .set_saves_backup_locked(id, backup, locked)
            .await
    }
    async fn set_saves_backup_comment(
        &self,
        id: &GameId,
        backup: &str,
        comment: &str,
    ) -> Result<()> {
        Svc(self.clone())
            .set_saves_backup_comment(id, backup, comment)
            .await
    }
    async fn delete_saves_backup(&self, id: &GameId, backup: &str) -> Result<usize> {
        Svc(self.clone()).delete_saves_backup(id, backup).await
    }
    async fn ensure_ludusavi(
        &self,
        cancel: CancellationToken,
        on_installing: impl FnOnce() + Send,
    ) -> Result<(Ludusavi, bool)> {
        Svc(self.clone())
            .ensure_ludusavi(cancel, on_installing)
            .await
    }
    async fn back_up_saves_or_install(
        &self,
        id: &GameId,
        on_installing: impl FnOnce() + Send,
    ) -> Result<SavesDone> {
        Svc(self.clone())
            .back_up_saves_or_install(id, on_installing)
            .await
    }
    async fn find_save_folder(
        &self,
        id: &GameId,
        on_installing: impl FnOnce() + Send,
    ) -> Result<Option<PathBuf>> {
        Svc(self.clone()).find_save_folder(id, on_installing).await
    }
    async fn save_snapshots(&self, id: &GameId) -> Vec<SaveSnapshot> {
        let id = id.clone();
        self.spawn_blocking(move || save_snapshots::list(&id))
            .await
            .unwrap_or_default()
    }
    async fn restore_save_snapshot(&self, id: &GameId, snapshot: &str) -> Result<u64> {
        if self.running_games().contains(id) {
            bail!("Close the game before restoring its saves");
        }
        let keep = self.settings.app().save_snapshots;
        let (id, snapshot) = (id.clone(), snapshot.to_string());
        self.spawn_blocking(move || save_snapshots::restore(&id, &snapshot, keep))
            .await?
    }
    fn game_prefix_path(&self, id: &GameId) -> Option<PathBuf> {
        Svc(self.clone()).game_prefix_path(id)
    }
    async fn inspect_prefix_for_backup(&self, prefix: &Path) -> Result<PrefixBackupInspection> {
        Svc(self.clone()).inspect_prefix_for_backup(prefix).await
    }
    async fn stop_prefix_for_backup(&self, prefix: &Path) -> Result<()> {
        Svc(self.clone()).stop_prefix_for_backup(prefix).await
    }
    async fn prefix_destination_exists(&self, path: PathBuf) -> bool {
        Svc(self.clone()).prefix_destination_exists(path).await
    }
    async fn start_prefix_backup(&self, req: PrefixBackupRequest) -> Result<LocalTaskId> {
        Svc(self.clone()).start_prefix_backup(req).await
    }
    async fn inspect_prefix_archive(&self, archive: &Path) -> Result<PrefixRestorePlan> {
        Svc(self.clone()).inspect_prefix_archive(archive).await
    }
    async fn start_prefix_restore(&self, req: PrefixRestoreRequest) -> Result<LocalTaskId> {
        Svc(self.clone()).start_prefix_restore(req).await
    }
    async fn list_prefix_snapshots(&self, prefix: &Path) -> Vec<PrefixSnapshot> {
        Svc(self.clone()).list_prefix_snapshots(prefix).await
    }
    async fn delete_prefix_snapshot(&self, prefix: &Path, snapshot_id: &str) -> Result<()> {
        Svc(self.clone())
            .delete_prefix_snapshot(prefix, snapshot_id)
            .await
    }
    async fn take_prefix_snapshot(
        &self,
        prefix: &Path,
        reason: &str,
        keep: u32,
    ) -> Result<Option<PrefixSnapshot>> {
        Svc(self.clone())
            .take_prefix_snapshot(prefix, reason, keep)
            .await
    }
    async fn restore_prefix_snapshot(
        &self,
        prefix: &Path,
        snapshot_id: &str,
    ) -> Result<LocalTaskId> {
        Svc(self.clone())
            .restore_prefix_snapshot(prefix, snapshot_id)
            .await
    }
    fn sync_status(&self) -> SyncStatus {
        Svc(self.clone()).sync_status()
    }
    fn clear_sync_conflicts(&self) {
        Svc(self.clone()).clear_sync_conflicts()
    }
    async fn sync_now(&self) -> Result<SyncReport> {
        Svc(self.clone()).sync_now().await
    }
    fn cloud_copies_status(&self) -> Vec<CopyStatus> {
        Svc(self.clone()).cloud_copies_status()
    }
    async fn cloud_copy_sizes(&self) -> Result<Vec<CopySize>> {
        Svc(self.clone()).cloud_copy_sizes().await
    }
    async fn send_cloud_copies(&self, only: Option<CopyKind>) -> Result<Vec<CopyReport>> {
        Svc(self.clone()).send_cloud_copies(only).await
    }
    async fn cloud_devices(&self) -> Result<Vec<SyncDevice>> {
        Svc(self.clone()).cloud_devices().await
    }
    async fn bring_back_cloud_copies(&self, device: &SyncDevice, kind: CopyKind) -> Result<usize> {
        Svc(self.clone())
            .bring_back_cloud_copies(device, kind)
            .await
    }
    fn remote_saves_devices(&self) -> Vec<SyncDevice> {
        Svc(self.clone()).remote_saves_devices()
    }
    fn remote_ludusavi_backups(&self, title: &str) -> Vec<RemoteBackupItem> {
        Svc(self.clone()).remote_ludusavi_backups(title)
    }
    async fn stage_remote_backup(&self, remote: &RemoteBackupItem) -> Result<PathBuf> {
        Svc(self.clone()).stage_remote_backup(remote).await
    }
    async fn preview_remote_restore(
        &self,
        id: &GameId,
        remote: &RemoteBackupItem,
        registry: bool,
    ) -> Result<RestorePlan> {
        Svc(self.clone())
            .preview_remote_restore(id, remote, registry)
            .await
    }
    async fn restore_remote_saves(
        &self,
        id: &GameId,
        remote: &RemoteBackupItem,
        registry: bool,
    ) -> Result<SavesDone> {
        Svc(self.clone())
            .restore_remote_saves(id, remote, registry)
            .await
    }
    fn set_sideload_sync_bridge(&self, bridge: Arc<dyn SideloadSyncBridge>) {
        Svc(self.clone()).set_sideload_sync_bridge(bridge)
    }
    async fn add_remote_sideload(&self, app_name: &str) -> Result<GameId> {
        Svc(self.clone()).add_remote_sideload(app_name).await
    }
    async fn add_all_remote_sideloads(&self) -> Result<Vec<(RemoteSideload, GameId)>> {
        Svc(self.clone()).add_all_remote_sideloads().await
    }
    fn dismiss_remote_sideload(&self, app_name: &str) {
        Svc(self.clone()).dismiss_remote_sideload(app_name)
    }
    fn restore_dismissed_sideloads(&self) {
        Svc(self.clone()).restore_dismissed_sideloads()
    }
    fn webdav_username(&self) -> Option<String> {
        Svc(self.clone()).webdav_username()
    }
    fn set_webdav_login(&self, login: Option<WebDavLogin>) -> Result<()> {
        Svc(self.clone()).set_webdav_login(login)
    }
    fn gdrive_account(&self) -> Option<String> {
        Svc(self.clone()).gdrive_account()
    }
    fn gdrive_has_builtin_oauth(&self) -> bool {
        Svc(self.clone()).gdrive_has_builtin_oauth()
    }
    fn gdrive_has_custom_oauth(&self) -> bool {
        Svc(self.clone()).gdrive_has_custom_oauth()
    }
    fn gdrive_oauth_configured(&self) -> bool {
        Svc(self.clone()).gdrive_oauth_configured()
    }
    fn gdrive_custom_client_id(&self) -> Option<String> {
        Svc(self.clone()).gdrive_custom_client_id()
    }
    fn set_gdrive_oauth_app(&self, app: Option<GDriveOAuthApp>) -> Result<()> {
        Svc(self.clone()).set_gdrive_oauth_app(app)
    }
    fn import_gdrive_oauth_json_file(&self, path: &Path) -> Result<String> {
        Svc(self.clone()).import_gdrive_oauth_json_file(path)
    }
    async fn sign_in_gdrive(&self, cancel: CancellationToken) -> Result<String> {
        Svc(self.clone()).sign_in_gdrive(cancel).await
    }
    fn reopen_gdrive_sign_in_browser(&self) -> Result<()> {
        Svc(self.clone()).reopen_gdrive_sign_in_browser()
    }
    fn sign_out_gdrive(&self) -> Result<()> {
        Svc(self.clone()).sign_out_gdrive()
    }
    async fn rclone(&self) -> Option<rclone::Rclone> {
        Svc(self.clone()).rclone().await
    }
    async fn rclone_info(&self) -> Option<RcloneInfo> {
        Svc(self.clone()).rclone_info().await
    }
    fn list_manual_sessions(&self, id: &GameId) -> Vec<ManualSession> {
        Svc(self.clone()).list_manual_sessions(id)
    }
    fn add_manual_session(
        &self,
        id: &GameId,
        date: ManualSessionDate,
        seconds: u64,
    ) -> Result<ManualSession> {
        Svc(self.clone()).add_manual_session(id, date, seconds)
    }
    fn edit_manual_session(
        &self,
        id: &GameId,
        manual_id: &str,
        date: ManualSessionDate,
        seconds: u64,
    ) -> Result<ManualSession> {
        Svc(self.clone()).edit_manual_session(id, manual_id, date, seconds)
    }
    fn remove_manual_session(&self, id: &GameId, manual_id: &str) -> Result<bool> {
        Svc(self.clone()).remove_manual_session(id, manual_id)
    }
}

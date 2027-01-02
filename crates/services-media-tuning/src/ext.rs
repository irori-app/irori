//! [`MediaTuningServiceExt`] trait and its [`Backend`] implementation.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, cmd_spec::CancellationToken, install::ProgressSink};
use irori_framegen::{FrameGenInstallKind, FrameGenToolStatus};
use irori_reshade::optiscaler::OptiscalerChannel;
use irori_reshade::{
    DlssLibraryEntry, DlssLibraryIndex, DlssSlotSelection, GraphicsMod, Manifest, RemoveReport,
    ReshadeConfig, ReshadeConfigPatch, Step,
};
use irori_rtss::RtssStatusSnapshot;
use irori_rtss::hardware_windows::WindowsHudEnv;
use irori_services::Backend;
use irori_settings_schema::{OptiscalerDefaults, RtssLimiterOptions};

use crate::{
    DlssGameStatus, ExistingDllKind, OptiscalerInstallParams, OptiscalerStatus,
    QuickLaunchShortcut, Recorder, RecorderInfo, RenodxChoice, RenodxStatus, ReplayInfo,
    ReshadeStatus, ScannedGameDll, ShaderPackId, ShortcutState, SunshineLogin, SunshineReport,
    SunshineStatus, Svc, VkBasaltStatus, hex_patch,
};

/// Extension methods adding graphics tuning, RTSS, Sunshine, hex patches,
/// vkBasalt/ReShade shader packs, and replay capture to [`Backend`].
pub trait MediaTuningServiceExt {
    fn hex_patch_status(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<hex_patch::HexGameStatus>> + Send;
    fn frame_gen_status(&self) -> impl Future<Output = FrameGenToolStatus> + Send;
    fn install_frame_gen_tool(
        &self,
        kind: FrameGenInstallKind,
    ) -> impl Future<Output = Result<String>> + Send;
    fn hex_patch_scan(
        &self,
        id: &GameId,
        target: PathBuf,
        find: String,
    ) -> impl Future<Output = Result<hex_patch::HexScanResult>> + Send;
    fn hex_patch_preview_offset(
        &self,
        id: &GameId,
        target: PathBuf,
        offset_hex: String,
        replace: String,
    ) -> impl Future<Output = Result<hex_patch::HexMatch>> + Send;
    fn hex_patch_apply(
        &self,
        id: &GameId,
        req: hex_patch::HexApplyRequest,
    ) -> impl Future<Output = Result<hex_patch::HexFileStatus>> + Send;
    fn hex_patch_restore(
        &self,
        id: &GameId,
        target: PathBuf,
    ) -> impl Future<Output = Result<()>> + Send;
    fn hex_patch_restore_all(&self, id: &GameId) -> impl Future<Output = Result<usize>> + Send;
    fn hex_patch_reapply(
        &self,
        id: &GameId,
        target: PathBuf,
    ) -> impl Future<Output = Result<hex_patch::HexReapplyReport>> + Send;
    fn hex_patch_dismiss_external(
        &self,
        id: &GameId,
        target: PathBuf,
    ) -> impl Future<Output = Result<()>> + Send;

    fn inspect_optiscaler_conflict(
        &self,
        id: &GameId,
        proxy_name: &str,
        chosen_exe: Option<PathBuf>,
    ) -> impl Future<Output = ExistingDllKind> + Send;
    fn sync_global_optiscaler_shortcut(
        &self,
        global_shortcut: Option<String>,
    ) -> impl Future<Output = Result<usize>> + Send;
    fn optiscaler_status(
        &self,
        id: &GameId,
        channel: OptiscalerChannel,
    ) -> impl Future<Output = Result<OptiscalerStatus>> + Send;
    fn optiscaler_manifest(&self, id: &GameId) -> impl Future<Output = Option<Manifest>> + Send;
    fn is_optiscaler_installed(&self, id: &GameId) -> impl Future<Output = bool> + Send;
    fn optiscaler_local_status(
        &self,
        id: &GameId,
        channel: OptiscalerChannel,
        previous: Option<OptiscalerStatus>,
    ) -> impl Future<Output = Result<OptiscalerStatus>> + Send;
    fn sync_installed_optiscaler_defaults(
        &self,
        id: &GameId,
        defaults: &OptiscalerDefaults,
        fsr4_upgrade: bool,
    ) -> impl Future<Output = Result<bool>> + Send;
    fn configure_optiscaler(
        &self,
        id: &GameId,
        params: OptiscalerInstallParams,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<Manifest>> + Send;
    fn install_optiscaler(
        &self,
        id: &GameId,
        params: OptiscalerInstallParams,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<Manifest>> + Send;
    fn set_optiscaler_enabled(
        &self,
        id: &GameId,
        enabled: bool,
    ) -> impl Future<Output = Result<()>> + Send;
    fn remove_optiscaler(&self, id: &GameId) -> impl Future<Output = Result<RemoveReport>> + Send;

    fn dlss_library(&self) -> impl Future<Output = Result<DlssLibraryIndex>> + Send;
    fn import_dlss_dll(
        &self,
        src: PathBuf,
        source_label: String,
    ) -> impl Future<Output = Result<DlssLibraryEntry>> + Send;
    fn remove_dlss_library_entry(&self, sha256: String) -> impl Future<Output = Result<()>> + Send;
    fn scan_installed_games_for_dlss(
        &self,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<Vec<ScannedGameDll>>> + Send;
    fn dlss_game_status(&self, id: &GameId) -> impl Future<Output = Result<DlssGameStatus>> + Send;
    fn apply_dlss_swap(
        &self,
        id: &GameId,
        selections: Vec<DlssSlotSelection>,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<Option<Manifest>>> + Send;
    fn set_dlss_enabled(
        &self,
        id: &GameId,
        enabled: bool,
    ) -> impl Future<Output = Result<Vec<PathBuf>>> + Send;
    fn remove_dlss(&self, id: &GameId) -> impl Future<Output = Result<RemoveReport>> + Send;

    fn renodx_status(&self, id: &GameId) -> impl Future<Output = Result<RenodxStatus>> + Send;
    fn install_renodx(
        &self,
        id: &GameId,
        choice: RenodxChoice,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<Manifest>> + Send;

    fn reshade_status(&self, id: &GameId) -> impl Future<Output = Result<ReshadeStatus>> + Send;
    fn install_reshade(
        &self,
        id: &GameId,
        chosen_exe: Option<PathBuf>,
        adopt: bool,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<Manifest>> + Send;
    fn set_reshade_enabled(
        &self,
        id: &GameId,
        enabled: bool,
    ) -> impl Future<Output = Result<()>> + Send;
    fn set_graphics_mod_enabled(
        &self,
        id: &GameId,
        kind: GraphicsMod,
        enabled: bool,
    ) -> impl Future<Output = Result<()>> + Send;
    fn remove_reshade(&self, id: &GameId) -> impl Future<Output = Result<RemoveReport>> + Send;
    fn remove_graphics_mod(
        &self,
        id: &GameId,
        kind: GraphicsMod,
    ) -> impl Future<Output = Result<RemoveReport>> + Send;
    fn reshade_update_config(
        &self,
        id: &GameId,
        patch: ReshadeConfigPatch,
    ) -> impl Future<Output = Result<ReshadeConfig>> + Send;
    fn reshade_import_preset(
        &self,
        id: &GameId,
        source: PathBuf,
    ) -> impl Future<Output = Result<(String, ReshadeConfig, Vec<String>)>> + Send;

    fn vkbasalt_status(&self) -> impl Future<Output = VkBasaltStatus> + Send;
    fn install_vkbasalt_shader_pack(
        &self,
        pack: ShaderPackId,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<usize>> + Send;
    fn uninstall_vkbasalt_shader_pack(
        &self,
        pack: ShaderPackId,
    ) -> impl Future<Output = Result<usize>> + Send;
    fn reshade_shader_packs(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<(PathBuf, Vec<ShaderPackId>)>> + Send;
    fn install_reshade_shader_pack(
        &self,
        id: &GameId,
        pack: ShaderPackId,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<usize>> + Send;
    fn uninstall_reshade_shader_pack(
        &self,
        id: &GameId,
        pack: ShaderPackId,
    ) -> impl Future<Output = Result<usize>> + Send;
    fn detect_game_proxy_dlls(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<Vec<String>>> + Send;

    fn can_install_replay_flatpak(&self) -> bool;
    fn install_replay_recorder(&self) -> impl Future<Output = Result<()>> + Send;
    fn install_replay_recorder_with_progress(
        &self,
        cancel: CancellationToken,
        on_progress: impl Fn(&str) + Send + Sync + 'static,
    ) -> impl Future<Output = Result<bool>> + Send;
    fn replay(&self) -> Option<ReplayInfo>;
    fn replay_recorder_info(&self)
    -> impl Future<Output = Option<(Recorder, RecorderInfo)>> + Send;
    fn save_clip(&self);
    fn clip_shortcut(&self) -> ShortcutState;
    fn quick_launch_shortcut(&self) -> QuickLaunchShortcut;
    fn set_quick_launch_shortcut(&self, state: QuickLaunchShortcut);
    fn on_quick_launch_shortcut(&self, open: impl Fn() + Send + Sync + 'static);
    fn listen_for_existing_shortcuts(&self) -> impl Future<Output = ()> + Send;
    fn listen_for_clip_shortcut(&self) -> impl Future<Output = ShortcutState> + Send;

    fn rtss_status(&self) -> RtssStatusSnapshot;
    fn windows_hud_env(&self) -> WindowsHudEnv;
    fn set_rtss_limiter_live(&self, game_id: Option<GameId>, limiter: RtssLimiterOptions);
    fn set_rtss_custom_system_path(&self, path: String) -> Result<()>;
    fn open_rtss_ui(&self) -> Result<()>;

    fn sunshine_status(&self) -> impl Future<Output = SunshineStatus> + Send;
    fn sunshine_login(&self) -> impl Future<Output = Result<Option<SunshineLogin>>> + Send;
    fn set_sunshine_login(
        &self,
        login: Option<SunshineLogin>,
    ) -> impl Future<Output = Result<()>> + Send;
    fn sync_sunshine(&self) -> impl Future<Output = Result<SunshineReport>> + Send;
    fn remove_from_sunshine(&self) -> impl Future<Output = Result<SunshineReport>> + Send;
    fn accept_sunshine_certificate(&self) -> impl Future<Output = Result<SunshineReport>> + Send;

    #[cfg(feature = "steam-controller")]
    fn steam_controller_config(&self) -> irori_steam_controller::SteamControllerConfig;
    #[cfg(feature = "steam-controller")]
    fn set_steam_controller_config(
        &self,
        config: irori_steam_controller::SteamControllerConfig,
    ) -> Result<()>;
    #[cfg(feature = "steam-controller")]
    fn steam_controller_status(&self) -> irori_gamepad::SteamHidStatus;
    #[cfg(feature = "steam-controller")]
    fn toggle_steam_controller_desktop_mode(&self);
    #[cfg(feature = "steam-controller")]
    fn trigger_steam_controller_haptic(&self, left: bool);
    #[cfg(feature = "steam-controller")]
    fn reprobe_steam_controller(&self);
}

impl MediaTuningServiceExt for Backend {
    async fn hex_patch_status(&self, id: &GameId) -> Result<hex_patch::HexGameStatus> {
        Svc(self.clone()).hex_patch_status(id).await
    }
    async fn frame_gen_status(&self) -> FrameGenToolStatus {
        Svc(self.clone()).frame_gen_status().await
    }
    async fn install_frame_gen_tool(&self, kind: FrameGenInstallKind) -> Result<String> {
        Svc(self.clone()).install_frame_gen_tool(kind).await
    }
    async fn hex_patch_scan(
        &self,
        id: &GameId,
        target: PathBuf,
        find: String,
    ) -> Result<hex_patch::HexScanResult> {
        Svc(self.clone()).hex_patch_scan(id, target, find).await
    }
    async fn hex_patch_preview_offset(
        &self,
        id: &GameId,
        target: PathBuf,
        offset_hex: String,
        replace: String,
    ) -> Result<hex_patch::HexMatch> {
        Svc(self.clone())
            .hex_patch_preview_offset(id, target, offset_hex, replace)
            .await
    }
    async fn hex_patch_apply(
        &self,
        id: &GameId,
        req: hex_patch::HexApplyRequest,
    ) -> Result<hex_patch::HexFileStatus> {
        Svc(self.clone()).hex_patch_apply(id, req).await
    }
    async fn hex_patch_restore(&self, id: &GameId, target: PathBuf) -> Result<()> {
        Svc(self.clone()).hex_patch_restore(id, target).await
    }
    async fn hex_patch_restore_all(&self, id: &GameId) -> Result<usize> {
        Svc(self.clone()).hex_patch_restore_all(id).await
    }
    async fn hex_patch_reapply(
        &self,
        id: &GameId,
        target: PathBuf,
    ) -> Result<hex_patch::HexReapplyReport> {
        Svc(self.clone()).hex_patch_reapply(id, target).await
    }
    async fn hex_patch_dismiss_external(&self, id: &GameId, target: PathBuf) -> Result<()> {
        Svc(self.clone())
            .hex_patch_dismiss_external(id, target)
            .await
    }
    async fn inspect_optiscaler_conflict(
        &self,
        id: &GameId,
        proxy_name: &str,
        chosen_exe: Option<PathBuf>,
    ) -> ExistingDllKind {
        Svc(self.clone())
            .inspect_optiscaler_conflict(id, proxy_name, chosen_exe)
            .await
    }
    async fn sync_global_optiscaler_shortcut(
        &self,
        global_shortcut: Option<String>,
    ) -> Result<usize> {
        Svc(self.clone())
            .sync_global_optiscaler_shortcut(global_shortcut)
            .await
    }
    async fn optiscaler_status(
        &self,
        id: &GameId,
        channel: OptiscalerChannel,
    ) -> Result<OptiscalerStatus> {
        Svc(self.clone()).optiscaler_status(id, channel).await
    }
    async fn optiscaler_manifest(&self, id: &GameId) -> Option<Manifest> {
        Svc(self.clone()).optiscaler_manifest(id).await
    }
    async fn is_optiscaler_installed(&self, id: &GameId) -> bool {
        Svc(self.clone()).is_optiscaler_installed(id).await
    }
    async fn optiscaler_local_status(
        &self,
        id: &GameId,
        channel: OptiscalerChannel,
        previous: Option<OptiscalerStatus>,
    ) -> Result<OptiscalerStatus> {
        Svc(self.clone())
            .optiscaler_local_status(id, channel, previous)
            .await
    }
    async fn sync_installed_optiscaler_defaults(
        &self,
        id: &GameId,
        defaults: &OptiscalerDefaults,
        fsr4_upgrade: bool,
    ) -> Result<bool> {
        Svc(self.clone())
            .sync_installed_optiscaler_defaults(id, defaults, fsr4_upgrade)
            .await
    }
    async fn configure_optiscaler(
        &self,
        id: &GameId,
        params: OptiscalerInstallParams,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<Manifest> {
        Svc(self.clone())
            .configure_optiscaler(id, params, step, progress, cancel)
            .await
    }
    async fn install_optiscaler(
        &self,
        id: &GameId,
        params: OptiscalerInstallParams,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<Manifest> {
        Svc(self.clone())
            .install_optiscaler(id, params, step, progress, cancel)
            .await
    }
    async fn set_optiscaler_enabled(&self, id: &GameId, enabled: bool) -> Result<()> {
        Svc(self.clone()).set_optiscaler_enabled(id, enabled).await
    }
    async fn remove_optiscaler(&self, id: &GameId) -> Result<RemoveReport> {
        Svc(self.clone()).remove_optiscaler(id).await
    }
    async fn dlss_library(&self) -> Result<DlssLibraryIndex> {
        Svc(self.clone()).dlss_library().await
    }
    async fn import_dlss_dll(
        &self,
        src: PathBuf,
        source_label: String,
    ) -> Result<DlssLibraryEntry> {
        Svc(self.clone()).import_dlss_dll(src, source_label).await
    }
    async fn remove_dlss_library_entry(&self, sha256: String) -> Result<()> {
        Svc(self.clone()).remove_dlss_library_entry(sha256).await
    }
    async fn scan_installed_games_for_dlss(
        &self,
        cancel: CancellationToken,
    ) -> Result<Vec<ScannedGameDll>> {
        Svc(self.clone())
            .scan_installed_games_for_dlss(cancel)
            .await
    }
    async fn dlss_game_status(&self, id: &GameId) -> Result<DlssGameStatus> {
        Svc(self.clone()).dlss_game_status(id).await
    }
    async fn apply_dlss_swap(
        &self,
        id: &GameId,
        selections: Vec<DlssSlotSelection>,
        cancel: CancellationToken,
    ) -> Result<Option<Manifest>> {
        Svc(self.clone())
            .apply_dlss_swap(id, selections, cancel)
            .await
    }
    async fn set_dlss_enabled(&self, id: &GameId, enabled: bool) -> Result<Vec<PathBuf>> {
        Svc(self.clone()).set_dlss_enabled(id, enabled).await
    }
    async fn remove_dlss(&self, id: &GameId) -> Result<RemoveReport> {
        Svc(self.clone()).remove_dlss(id).await
    }
    async fn renodx_status(&self, id: &GameId) -> Result<RenodxStatus> {
        Svc(self.clone()).renodx_status(id).await
    }
    async fn install_renodx(
        &self,
        id: &GameId,
        choice: RenodxChoice,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<Manifest> {
        Svc(self.clone())
            .install_renodx(id, choice, step, progress, cancel)
            .await
    }
    async fn reshade_status(&self, id: &GameId) -> Result<ReshadeStatus> {
        Svc(self.clone()).reshade_status(id).await
    }
    async fn install_reshade(
        &self,
        id: &GameId,
        chosen_exe: Option<PathBuf>,
        adopt: bool,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<Manifest> {
        Svc(self.clone())
            .install_reshade(id, chosen_exe, adopt, step, progress, cancel)
            .await
    }
    async fn set_reshade_enabled(&self, id: &GameId, enabled: bool) -> Result<()> {
        Svc(self.clone()).set_reshade_enabled(id, enabled).await
    }
    async fn set_graphics_mod_enabled(
        &self,
        id: &GameId,
        kind: GraphicsMod,
        enabled: bool,
    ) -> Result<()> {
        Svc(self.clone())
            .set_graphics_mod_enabled(id, kind, enabled)
            .await
    }
    async fn remove_reshade(&self, id: &GameId) -> Result<RemoveReport> {
        Svc(self.clone()).remove_reshade(id).await
    }
    async fn remove_graphics_mod(&self, id: &GameId, kind: GraphicsMod) -> Result<RemoveReport> {
        Svc(self.clone()).remove_graphics_mod(id, kind).await
    }
    async fn reshade_update_config(
        &self,
        id: &GameId,
        patch: ReshadeConfigPatch,
    ) -> Result<ReshadeConfig> {
        Svc(self.clone()).reshade_update_config(id, patch).await
    }
    async fn reshade_import_preset(
        &self,
        id: &GameId,
        source: PathBuf,
    ) -> Result<(String, ReshadeConfig, Vec<String>)> {
        Svc(self.clone()).reshade_import_preset(id, source).await
    }
    async fn vkbasalt_status(&self) -> VkBasaltStatus {
        Svc(self.clone()).vkbasalt_status().await
    }
    async fn install_vkbasalt_shader_pack(
        &self,
        pack: ShaderPackId,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<usize> {
        Svc(self.clone())
            .install_vkbasalt_shader_pack(pack, progress, cancel)
            .await
    }
    async fn uninstall_vkbasalt_shader_pack(&self, pack: ShaderPackId) -> Result<usize> {
        Svc(self.clone()).uninstall_vkbasalt_shader_pack(pack).await
    }
    async fn reshade_shader_packs(&self, id: &GameId) -> Result<(PathBuf, Vec<ShaderPackId>)> {
        Svc(self.clone()).reshade_shader_packs(id).await
    }
    async fn install_reshade_shader_pack(
        &self,
        id: &GameId,
        pack: ShaderPackId,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<usize> {
        Svc(self.clone())
            .install_reshade_shader_pack(id, pack, progress, cancel)
            .await
    }
    async fn uninstall_reshade_shader_pack(
        &self,
        id: &GameId,
        pack: ShaderPackId,
    ) -> Result<usize> {
        Svc(self.clone())
            .uninstall_reshade_shader_pack(id, pack)
            .await
    }
    async fn detect_game_proxy_dlls(&self, id: &GameId) -> Result<Vec<String>> {
        Svc(self.clone()).detect_game_proxy_dlls(id).await
    }
    fn can_install_replay_flatpak(&self) -> bool {
        Svc(self.clone()).can_install_replay_flatpak()
    }
    async fn install_replay_recorder(&self) -> Result<()> {
        Svc(self.clone()).install_replay_recorder().await
    }
    async fn install_replay_recorder_with_progress(
        &self,
        cancel: CancellationToken,
        on_progress: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<bool> {
        Svc(self.clone())
            .install_replay_recorder_with_progress(cancel, on_progress)
            .await
    }
    fn replay(&self) -> Option<ReplayInfo> {
        Svc(self.clone()).replay()
    }
    async fn replay_recorder_info(&self) -> Option<(Recorder, RecorderInfo)> {
        Svc(self.clone()).replay_recorder_info().await
    }
    fn save_clip(&self) {
        Svc(self.clone()).save_clip()
    }
    fn clip_shortcut(&self) -> ShortcutState {
        Svc(self.clone()).clip_shortcut()
    }
    fn quick_launch_shortcut(&self) -> QuickLaunchShortcut {
        Svc(self.clone()).quick_launch_shortcut()
    }
    fn set_quick_launch_shortcut(&self, state: QuickLaunchShortcut) {
        Svc(self.clone()).set_quick_launch_shortcut(state)
    }
    fn on_quick_launch_shortcut(&self, open: impl Fn() + Send + Sync + 'static) {
        Svc(self.clone()).on_quick_launch_shortcut(open)
    }
    async fn listen_for_existing_shortcuts(&self) {
        Svc(self.clone()).listen_for_existing_shortcuts().await
    }
    async fn listen_for_clip_shortcut(&self) -> ShortcutState {
        Svc(self.clone()).listen_for_clip_shortcut().await
    }
    fn rtss_status(&self) -> RtssStatusSnapshot {
        Svc(self.clone()).rtss_status()
    }
    fn windows_hud_env(&self) -> WindowsHudEnv {
        Svc(self.clone()).windows_hud_env()
    }
    fn set_rtss_limiter_live(&self, game_id: Option<GameId>, limiter: RtssLimiterOptions) {
        Svc(self.clone()).set_rtss_limiter_live(game_id, limiter)
    }
    fn set_rtss_custom_system_path(&self, path: String) -> Result<()> {
        Svc(self.clone()).set_rtss_custom_system_path(path)
    }
    fn open_rtss_ui(&self) -> Result<()> {
        Svc(self.clone()).open_rtss_ui()
    }
    async fn sunshine_status(&self) -> SunshineStatus {
        Svc(self.clone()).sunshine_status().await
    }
    async fn sunshine_login(&self) -> Result<Option<SunshineLogin>> {
        Svc(self.clone()).sunshine_login().await
    }
    async fn set_sunshine_login(&self, login: Option<SunshineLogin>) -> Result<()> {
        Svc(self.clone()).set_sunshine_login(login).await
    }
    async fn sync_sunshine(&self) -> Result<SunshineReport> {
        Svc(self.clone()).sync_sunshine().await
    }
    async fn remove_from_sunshine(&self) -> Result<SunshineReport> {
        Svc(self.clone()).remove_from_sunshine().await
    }
    async fn accept_sunshine_certificate(&self) -> Result<SunshineReport> {
        Svc(self.clone()).accept_sunshine_certificate().await
    }
    #[cfg(feature = "steam-controller")]
    fn steam_controller_config(&self) -> irori_steam_controller::SteamControllerConfig {
        Svc(self.clone()).steam_controller_config()
    }
    #[cfg(feature = "steam-controller")]
    fn set_steam_controller_config(
        &self,
        config: irori_steam_controller::SteamControllerConfig,
    ) -> Result<()> {
        Svc(self.clone()).set_steam_controller_config(config)
    }
    #[cfg(feature = "steam-controller")]
    fn steam_controller_status(&self) -> irori_gamepad::SteamHidStatus {
        Svc(self.clone()).steam_controller_status()
    }
    #[cfg(feature = "steam-controller")]
    fn toggle_steam_controller_desktop_mode(&self) {
        Svc(self.clone()).toggle_steam_controller_desktop_mode();
    }
    #[cfg(feature = "steam-controller")]
    fn trigger_steam_controller_haptic(&self, left: bool) {
        Svc(self.clone()).trigger_steam_controller_haptic(left);
    }
    #[cfg(feature = "steam-controller")]
    fn reprobe_steam_controller(&self) {
        Svc(self.clone()).reprobe_steam_controller();
    }
}

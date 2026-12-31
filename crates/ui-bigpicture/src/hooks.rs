//! Typed cross-satellite coordination hooks (`BpHooks`), host callback handle
//! (`BpHost`), and controller trait boundaries for Big Picture's three
//! satellite crates (`irori-bp-overlay`, `irori-bp-tuning`, `irori-bp-store`).

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AnyElement, App, Global, Hsla, SharedString, Window};
use irori_core::{GameId, GameInfo, InstallPlatform};
use irori_services::audio::AudioOutput;
use irori_services::bluetooth::BluetoothStatus;
use irori_services::displays::Display;
use irori_services::game_window::{OpenWindow, WindowRef};
use irori_services::wifi::WifiStatus;
use irori_settings_schema::GameSettings;
use irori_ui::gamepad::{GamepadInput, UinputStatus};

use crate::colors::Colors;
use crate::layout::{HomeLayout, Metrics};
use crate::model::MenuItem;
use crate::nav_sound::Cue;
use crate::quick_types::QuickTab;
use crate::types::{
    EditorRow, FilePickerMode, FilePickerTarget, Hint, InstallChoiceRow, OptionsTab, Overlay,
    PerfConflict, PerfRow, PerfScope, PerfSnapshot, PerfTab, PickerKind, RowControl,
    SteamSyncStatus, Tab,
};

/// One selectable option in `Overlay::Picker`, shared so `BigPictureView` can
/// supply Editor and Install Sheet choices without exposing internal state.
#[derive(Debug, Clone, Default)]
pub struct PickerOption {
    pub label: SharedString,
    pub subtitle: Option<SharedString>,
    pub badge: Option<SharedString>,
    pub dot: Option<Hsla>,
    pub selected: bool,
    pub locked: bool,
}

/// Read-only backup item summary supplied by `BigPictureView`'s open game page
/// to the Restore picker in `irori-bp-tuning`.
#[derive(Debug, Clone)]
pub struct PageBackupInfo {
    pub id: String,
    pub when: String,
    pub bytes: u64,
    pub files: usize,
    pub differential: bool,
    pub comment: Option<String>,
    pub locked: bool,
}

/// Read-only compatibility tool summary supplied by `BigPictureView`'s open
/// game page to the Compatibility picker in `irori-bp-tuning`.
#[derive(Debug, Clone)]
pub struct PageCompatTool {
    pub id: String,
    pub name: String,
    pub kind_label: SharedString,
    pub installed: bool,
}

/// System sheet identifiers owned by `irori-bp-tuning::system_hub`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemSheet {
    Display,
    Wifi,
    Bluetooth,
    GameOsk,
    Prefixes,
}

/// Read-only snapshot of `SystemHubState` needed by `QuickAccess` (in
/// `irori-bp-overlay`) and `PageView::Options` (in `irori-bigpicture` core).
#[derive(Debug, Clone, Default)]
pub struct SystemHubSnapshot {
    pub uinput_status: Option<UinputStatus>,
    pub open_windows: Vec<OpenWindow>,
    pub confirm_close_window: Option<WindowRef>,
    pub brightness_pct: Option<u8>,
    pub unlocking_keyring: bool,
    pub wifi: WifiStatus,
    pub wifi_loaded: bool,
    pub bluetooth: BluetoothStatus,
    pub bluetooth_loaded: bool,
    pub displays: Vec<Display>,
    pub displays_loaded: bool,
}

/// Read-only snapshot of `PerfStudioState` needed by `PageView::Options` (in
/// `irori-bigpicture` core) to render performance rows, badges, and banners.
#[derive(Debug, Clone)]
pub struct PagePerfSnapshot {
    pub tab: PerfTab,
    pub scope: PerfScope,
    pub snap: PerfSnapshot,
    pub rows: Vec<PerfRow>,
    pub conflicts: Vec<PerfConflict>,
    pub steam_sync: SteamSyncStatus,
    pub steam_applying: bool,
    pub optiscaler_installed: Option<bool>,
    pub optiscaler_enabled: Option<bool>,
    pub optiscaler_version: Option<SharedString>,
    pub optiscaler_unmanaged: Option<irori_reshade::ExistingDllKind>,
    pub optiscaler_anr_fg: bool,
    pub has_active_downloads: bool,
    pub busy_label: Option<SharedString>,
    pub status_msg: Option<(SharedString, bool)>,
    pub rtss_running: bool,
    pub rtss_installed: bool,
    pub rtss_status_desc: Option<SharedString>,
    pub has_nvidia_gpu: bool,
    pub has_amd_gpu: bool,
    pub lsfg_vk_installed: bool,
    pub mako_installed: bool,
}

/// Visual colour summary for one Big Picture theme card in the Appearance picker.
#[derive(Debug, Clone)]
pub struct EditorThemeChoice {
    pub label: SharedString,
    pub bg: Option<Hsla>,
    pub surface: Option<Hsla>,
    pub accent: Option<Hsla>,
}

/// Read-only host state queried by Big Picture satellites while rendering or
/// computing picker/menu choices.
#[derive(Clone, Default)]
pub struct BpHostSnapshot {
    pub tab: Tab,
    pub layout: HomeLayout,
    pub has_page: bool,
    pub page_game_id: Option<GameId>,
    pub page_game_settings: Option<GameSettings>,
    pub page_backups: Vec<PageBackupInfo>,
    pub page_wine_builds: Vec<irori_settings_schema::WineInstallation>,
    pub page_sc_profiles: Vec<String>,
    pub power_actions: Vec<irori_services::PowerAction>,
    pub menu_items: Vec<MenuItem>,
    pub outputs: Vec<AudioOutput>,
    pub outputs_loaded: bool,
    pub outputs_failed: bool,
    pub current_output_name: SharedString,
    pub switching_output: bool,
    pub syncing_romm: bool,
    pub enhancer_restart_needed: bool,
    pub active_collection: Option<(irori_services::CategoryRef, SharedString)>,
    pub system_hub: SystemHubSnapshot,
    pub has_bp_tuning: bool,
    pub has_bp_store: bool,
    pub has_mod_store: bool,
    pub editor_accent_hue_deg: u16,
    pub editor_backdrop_opacity: Option<u8>,
    pub editor_theme_choices: Vec<EditorThemeChoice>,
}

/// Host-level side effects requested by a satellite controller on `BigPictureView`.
#[derive(Debug, Clone)]
pub enum BpHostAction {
    RunMenuItem(MenuItem),
    ClosePageAndSetTab(Tab),
    SetHomeLayout(HomeLayout),
    OpenAudioOutputPicker,
    CycleAudioOutput(i32),
    SelectAudioOutputIndex(usize),
    RefreshPower,
    RefreshOutputs,
    RefreshOpenWindows,
    SyncRomm,
    ResumeRunningGame(GameId),
    ConfigureGame(GameId),
    StopRunningGame(GameId),
    RestartRunningGame(GameId),
    SwitchRunningGame {
        running: GameId,
        next: GameId,
        platform: Option<InstallPlatform>,
        vanilla: bool,
        with_log: bool,
    },
    SetEnhancerRestart(bool),
    RestartRunningGameForEnhancers,
    RefreshSystemHub,
    SetConfirmCloseWindow(Option<WindowRef>),
    FocusOpenWindow(WindowRef),
    CloseOpenWindow(WindowRef),
    UnlockKeyring,
    ConfigureDsuEmulators,
    StepBrightness(i8),
    MutatePageControllerProfile {
        id: GameId,
        profile: String,
    },
    TriggerLudusaviRestore {
        id: GameId,
        backup_ix: usize,
    },
    ClearBgGrab,
    ExitPageOptionsToHero,
    OpenPowerConfirm(irori_services::PowerAction),
    ApplyEditorChoice {
        row: EditorRow,
        ix: usize,
    },
    CaptureVisualEditorSnapshot,
    PreviewEditorChoice {
        row: EditorRow,
        ix: usize,
    },
    ApplyEditorAccentHue {
        hue_deg: u16,
    },
    ApplyEditorBackdropOpacity {
        opacity: Option<u8>,
    },
    CommitVisualPickerHistory,
    CancelVisualPicker,
    ApplyInstallChoice {
        row: InstallChoiceRow,
        ix: usize,
    },
    OpenTransferCopySettings(GameId),
    OpenTransferExportSettings(GameId),
    OpenTransferImportSettings(GameId),
    OpenTransferPrefixBackup(GameId),
    OpenTransferPrefixRestore(GameId),
    /// Clear the active `QuickAccess` / `SystemHub` / `Picker` / `TransferSheet`
    /// transient state when closing overlays.
    DismissAllOverlays,
}

/// Typed callback aliases for [`BpHost`].
pub type BpCueFn = Rc<dyn Fn(Cue, &mut App)>;
pub type BpWindowFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type BpAppFn = Rc<dyn Fn(&mut App)>;
pub type BpSetOverlayFn = Rc<dyn Fn(Option<Overlay>, &mut App)>;
pub type BpCurrentOverlayFn = Rc<dyn Fn(&App) -> Option<Overlay>>;
pub type BpFocusedGameFn = Rc<dyn Fn(&App) -> Option<Arc<GameInfo>>>;
pub type BpSetTabFn = Rc<dyn Fn(Tab, &mut App)>;
pub type BpGameIdFn = Rc<dyn Fn(GameId, &mut App)>;
pub type BpOpenQuickAccessFn = Rc<dyn Fn(QuickTab, &mut App)>;
pub type BpOpenPickerFn = Rc<dyn Fn(PickerKind, &mut App)>;
pub type BpOpenPerfStudioFn = Rc<dyn Fn(PerfTab, Option<(GameId, String)>, &mut App)>;
pub type BpOpenModStoreFn = Rc<dyn Fn(Option<GameId>, &mut App)>;
pub type BpOpenSystemSheetFn = Rc<dyn Fn(SystemSheet, &mut App)>;
pub type BpOpenFilePickerFn =
    Rc<dyn Fn(FilePickerTarget, FilePickerMode, Option<PathBuf>, SharedString, &mut App)>;
pub type BpRunActionFn = Rc<dyn Fn(BpHostAction, &mut Window, &mut App)>;
pub type BpRunAppActionFn = Rc<dyn Fn(BpHostAction, &mut App)>;
pub type BpReadSnapshotFn = Rc<dyn Fn(&App) -> BpHostSnapshot>;
pub type BpEditorOptionsFn = Rc<dyn Fn(EditorRow, &App) -> Vec<PickerOption>>;
pub type BpInstallOptionsFn = Rc<dyn Fn(InstallChoiceRow, &App) -> Vec<PickerOption>>;
pub type BpBoolFn = Rc<dyn Fn(bool, &mut App)>;
pub type BpApplyEditorChoiceFn = Rc<dyn Fn(EditorRow, usize, &mut App)>;
pub type BpApplyInstallChoiceFn = Rc<dyn Fn(InstallChoiceRow, usize, &mut App)>;
pub type BpSetHomeLayoutFn = Rc<dyn Fn(HomeLayout, &mut App)>;
pub type BpLudusaviRestoreFn = Rc<dyn Fn(GameId, usize, &mut Window, &mut App)>;

/// Callback handle passed from `BigPictureView` into each mounted satellite
/// controller so satellites drive host transitions without depending on
/// `irori-bigpicture`.
#[derive(Clone)]
pub struct BpHost {
    pub emit_cue: BpCueFn,
    pub refocus: BpWindowFn,
    pub notify: BpAppFn,
    pub set_overlay: BpSetOverlayFn,
    pub current_overlay: BpCurrentOverlayFn,
    pub focused_game: BpFocusedGameFn,
    pub set_tab: BpSetTabFn,
    pub open_game_page: BpGameIdFn,
    pub open_quick_access: BpOpenQuickAccessFn,
    pub open_picker: BpOpenPickerFn,
    pub open_perf_studio: BpOpenPerfStudioFn,
    pub open_hud_customizer: BpAppFn,
    pub open_mod_store: BpOpenModStoreFn,
    pub open_media_activity: BpAppFn,
    pub open_power_menu: BpAppFn,
    pub open_editor: BpAppFn,
    pub open_system_sheet: BpOpenSystemSheetFn,
    pub open_file_picker: BpOpenFilePickerFn,
    pub run_action: BpRunActionFn,
    pub run_app_action: BpRunAppActionFn,
    pub read_snapshot: BpReadSnapshotFn,
    pub editor_choice_options: BpEditorOptionsFn,
    pub install_choice_options: BpInstallOptionsFn,
    pub set_enhancer_restart: BpBoolFn,
    pub restart_running_game: BpGameIdFn,
    pub exit_page_options_to_hero: BpAppFn,
    pub apply_editor_choice: BpApplyEditorChoiceFn,
    pub apply_install_choice: BpApplyInstallChoiceFn,
    pub set_home_layout: BpSetHomeLayoutFn,
    pub refresh_outputs: BpAppFn,
    pub trigger_ludusavi_restore: BpLudusaviRestoreFn,
}

impl BpHost {
    pub fn emit_cue(&self, cue: Cue, cx: &mut App) {
        (self.emit_cue)(cue, cx);
    }

    pub fn refocus(&self, window: &mut Window, cx: &mut App) {
        (self.refocus)(window, cx);
    }

    pub fn notify(&self, cx: &mut App) {
        (self.notify)(cx);
    }

    pub fn set_overlay(&self, overlay: Option<Overlay>, cx: &mut App) {
        (self.set_overlay)(overlay, cx);
    }

    pub fn current_overlay(&self, cx: &App) -> Option<Overlay> {
        (self.current_overlay)(cx)
    }

    pub fn focused_game(&self, cx: &App) -> Option<Arc<GameInfo>> {
        (self.focused_game)(cx)
    }

    pub fn set_tab(&self, tab: Tab, cx: &mut App) {
        (self.set_tab)(tab, cx);
    }

    pub fn open_game_page(&self, id: GameId, cx: &mut App) {
        (self.open_game_page)(id, cx);
    }

    pub fn open_quick_access(&self, tab: QuickTab, cx: &mut App) {
        (self.open_quick_access)(tab, cx);
    }

    pub fn open_picker(&self, kind: PickerKind, cx: &mut App) {
        (self.open_picker)(kind, cx);
    }

    pub fn open_perf_studio(
        &self,
        tab: PerfTab,
        explicit_game: Option<(GameId, String)>,
        cx: &mut App,
    ) {
        (self.open_perf_studio)(tab, explicit_game, cx);
    }

    pub fn open_hud_customizer(&self, cx: &mut App) {
        (self.open_hud_customizer)(cx);
    }

    pub fn open_mod_store(&self, game_id: Option<GameId>, cx: &mut App) {
        (self.open_mod_store)(game_id, cx);
    }

    pub fn open_media_activity(&self, cx: &mut App) {
        (self.open_media_activity)(cx);
    }

    pub fn open_power_menu(&self, cx: &mut App) {
        (self.open_power_menu)(cx);
    }

    pub fn open_editor(&self, cx: &mut App) {
        (self.open_editor)(cx);
    }

    pub fn open_system_sheet(&self, sheet: SystemSheet, cx: &mut App) {
        (self.open_system_sheet)(sheet, cx);
    }

    pub fn open_file_picker(
        &self,
        target: FilePickerTarget,
        mode: FilePickerMode,
        initial: Option<PathBuf>,
        title: SharedString,
        cx: &mut App,
    ) {
        (self.open_file_picker)(target, mode, initial, title, cx);
    }

    pub fn run_action(&self, action: BpHostAction, window: &mut Window, cx: &mut App) {
        (self.run_action)(action, window, cx);
    }

    pub fn run_app_action(&self, action: BpHostAction, cx: &mut App) {
        (self.run_app_action)(action, cx);
    }

    pub fn read_snapshot(&self, cx: &App) -> BpHostSnapshot {
        (self.read_snapshot)(cx)
    }

    pub fn editor_choice_options(&self, row: EditorRow, cx: &App) -> Vec<PickerOption> {
        (self.editor_choice_options)(row, cx)
    }

    pub fn install_choice_options(&self, row: InstallChoiceRow, cx: &App) -> Vec<PickerOption> {
        (self.install_choice_options)(row, cx)
    }

    pub fn set_enhancer_restart(&self, needed: bool, cx: &mut App) {
        (self.set_enhancer_restart)(needed, cx);
    }

    pub fn restart_running_game(&self, id: GameId, cx: &mut App) {
        (self.restart_running_game)(id, cx);
    }

    pub fn exit_page_options_to_hero(&self, cx: &mut App) {
        (self.exit_page_options_to_hero)(cx);
    }

    pub fn apply_editor_choice(&self, row: EditorRow, ix: usize, cx: &mut App) {
        (self.apply_editor_choice)(row, ix, cx);
    }

    pub fn apply_install_choice(&self, row: InstallChoiceRow, ix: usize, cx: &mut App) {
        (self.apply_install_choice)(row, ix, cx);
    }

    pub fn set_home_layout(&self, layout: HomeLayout, cx: &mut App) {
        (self.set_home_layout)(layout, cx);
    }

    pub fn refresh_outputs(&self, cx: &mut App) {
        (self.refresh_outputs)(cx);
    }

    pub fn trigger_ludusavi_restore(
        &self,
        id: GameId,
        backup_ix: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        (self.trigger_ludusavi_restore)(id, backup_ix, window, cx);
    }

    /// Minimal no-op host handle for standalone satellite unit tests.
    pub fn noop() -> Self {
        Self {
            emit_cue: Rc::new(|_, _| {}),
            refocus: Rc::new(|_, _| {}),
            notify: Rc::new(|_| {}),
            set_overlay: Rc::new(|_, _| {}),
            current_overlay: Rc::new(|_| None),
            focused_game: Rc::new(|_| None),
            set_tab: Rc::new(|_, _| {}),
            open_game_page: Rc::new(|_, _| {}),
            open_quick_access: Rc::new(|_, _| {}),
            open_picker: Rc::new(|_, _| {}),
            open_perf_studio: Rc::new(|_, _, _| {}),
            open_hud_customizer: Rc::new(|_| {}),
            open_mod_store: Rc::new(|_, _| {}),
            open_media_activity: Rc::new(|_| {}),
            open_power_menu: Rc::new(|_| {}),
            open_editor: Rc::new(|_| {}),
            open_system_sheet: Rc::new(|_, _| {}),
            open_file_picker: Rc::new(|_, _, _, _, _| {}),
            run_action: Rc::new(|_, _, _| {}),
            run_app_action: Rc::new(|_, _| {}),
            read_snapshot: Rc::new(|_| BpHostSnapshot::default()),
            editor_choice_options: Rc::new(|_, _| Vec::new()),
            install_choice_options: Rc::new(|_, _| Vec::new()),
            set_enhancer_restart: Rc::new(|_, _| {}),
            restart_running_game: Rc::new(|_, _| {}),
            exit_page_options_to_hero: Rc::new(|_| {}),
            apply_editor_choice: Rc::new(|_, _, _| {}),
            apply_install_choice: Rc::new(|_, _, _| {}),
            set_home_layout: Rc::new(|_, _| {}),
            refresh_outputs: Rc::new(|_| {}),
            trigger_ludusavi_restore: Rc::new(|_, _, _, _| {}),
        }
    }
}

/// Controller trait implemented by `irori-bp-overlay`'s `Entity<QuickAccessDrawer>`.
pub trait QuickAccessController {
    fn as_any(&self) -> &dyn std::any::Any;
    fn tab(&self, cx: &App) -> QuickTab;
    fn set_tab(&self, tab: QuickTab, cx: &mut App);
    fn on_open(&self, tab: QuickTab, cx: &mut App);
    fn handle_input(&self, ix: usize, input: GamepadInput, window: &mut Window, cx: &mut App);
    fn render(&self, ix: usize, c: Colors, m: Metrics, cx: &mut App) -> AnyElement;
    fn hints(&self, ix: usize, cx: &App) -> Vec<Hint>;
    fn open_desktop_apps(&self, _cx: &mut App) {}
    fn desktop_apps_input(&self, _input: GamepadInput, _window: &mut Window, _cx: &mut App) {}
    fn render_desktop_apps(&self, _c: Colors, _m: Metrics, _cx: &mut App) -> AnyElement {
        gpui_kit::IntoElement::into_any_element(gpui_kit::div())
    }
    fn desktop_apps_hints(&self, _cx: &App) -> Vec<Hint> {
        Vec::new()
    }
}

/// Controller trait implemented by `irori-bp-tuning`'s `Entity<BpTuningView>`.
pub trait BpTuningController {
    fn as_any(&self) -> &dyn std::any::Any;
    // --- Performance Studio ---
    fn open_perf_studio(&self, tab: PerfTab, explicit_game: Option<(GameId, String)>, cx: &mut App);
    fn ensure_page_perf_studio(&self, id: GameId, title: String, tab: PerfTab, cx: &mut App);
    fn clear_perf_studio(&self, cx: &mut App);
    fn take_pending_toast(&self, cx: &mut App) -> Option<(SharedString, bool)>;
    fn has_mangohud_bin(&self) -> bool;
    fn perf_tab(&self, cx: &App) -> Option<PerfTab>;
    fn page_perf_snapshot(&self, cx: &App) -> Option<PagePerfSnapshot>;
    fn options_perf_rows(&self, tab: OptionsTab, game: &GameInfo, cx: &App) -> Vec<PerfRow>;
    fn page_perf_row_meta(
        &self,
        row: &PerfRow,
        cx: &App,
    ) -> Option<(SharedString, RowControl, bool)>;
    fn activate_perf_row(&self, row: PerfRow, cx: &mut App);
    fn step_perf_row(&self, row: PerfRow, delta: isize, cx: &mut App);
    fn reset_options_perf_tab(&self, tab: OptionsTab, cx: &mut App);
    fn copy_steam_launch_options(&self, cx: &mut App);
    fn trigger_perf_steam_apply(&self, close_steam: bool, cx: &mut App);
    fn restart_game_for_perf(&self, cx: &mut App);
    fn effective_game_settings(&self, id: &GameId, cx: &App) -> Option<GameSettings>;
    fn sync_mutated_game_settings(&self, id: &GameId, gs: &GameSettings, cx: &mut App);
    fn perf_studio_input(&self, input: GamepadInput, window: &mut Window, cx: &mut App);
    fn render_perf_studio(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement;

    // --- HUD Customizer ---
    fn open_hud_customizer(&self, cx: &mut App);
    fn clear_hud_customizer(&self, cx: &mut App);
    fn hud_customizer_input(&self, input: GamepadInput, cx: &mut App);
    fn render_hud_customizer(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement;

    // --- System Hub (Display / Wi-Fi / Bluetooth / Game OSK) ---
    fn refresh_system_hub(&self, cx: &mut App);
    fn refresh_open_windows(&self, cx: &mut App);
    fn system_hub_snapshot(&self, cx: &App) -> SystemHubSnapshot;
    fn set_confirm_close_window(&self, id: Option<WindowRef>, cx: &mut App);
    fn focus_open_window(&self, id: WindowRef, cx: &mut App);
    fn close_open_window(&self, id: WindowRef, cx: &mut App);
    fn unlock_keyring(&self, window: &mut Window, cx: &mut App);
    fn configure_dsu_emulators(&self, window: &mut Window, cx: &mut App);
    fn step_brightness(&self, delta: i8, window: &mut Window, cx: &mut App);
    fn open_system_sheet(&self, sheet: SystemSheet, cx: &mut App);
    fn stop_bluetooth_discovery(&self, cx: &mut App);
    fn revert_unconfirmed_display_mode(&self, cx: &mut App);
    fn clear_wifi_prompt(&self, cx: &mut App);
    fn cleanup_on_release(&self, cx: &mut App);
    fn system_sheet_input(
        &self,
        sheet: SystemSheet,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut App,
    );
    fn render_system_sheet(
        &self,
        sheet: SystemSheet,
        c: Colors,
        m: Metrics,
        cx: &mut App,
    ) -> AnyElement;

    // --- Modal Picker ---
    fn open_picker(&self, kind: PickerKind, cx: &mut App);
    fn close_picker(&self, cx: &mut App);
    fn clear_picker(&self, cx: &mut App);
    fn picker_ix(&self, cx: &App) -> Option<usize>;
    fn picker_input(&self, input: GamepadInput, window: &mut Window, cx: &mut App);
    fn render_picker(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement;

    // --- Hints ---
    fn hints(&self, overlay: &Overlay, cx: &App) -> Option<Vec<Hint>>;
}

/// Controller trait implemented by `irori-bp-store`'s `Entity<BpStoreView>`.
pub trait BpStoreController {
    fn as_any(&self) -> &dyn std::any::Any;
    fn supports_mod_store(&self) -> bool;

    // --- Mod Store ---
    fn open_mod_store(&self, game_id: Option<GameId>, cx: &mut App);
    fn mod_store_input(&self, input: GamepadInput, window: &mut Window, cx: &mut App);
    fn render_mod_store(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement;

    // --- Media & Activity ---
    fn open_media_activity(&self, cx: &mut App);
    fn media_activity_input(
        &self,
        input: GamepadInput,
        compact: bool,
        window: &mut Window,
        cx: &mut App,
    );
    fn render_media_activity(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement;

    // --- Transfer Sheet ---
    fn open_copy_settings(&self, id: GameId, window: &mut Window, cx: &mut App);
    fn open_export_settings(&self, id: GameId, window: &mut Window, cx: &mut App);
    fn open_import_settings(&self, id: GameId, window: &mut Window, cx: &mut App);
    fn open_prefix_backup(&self, id: GameId, window: &mut Window, cx: &mut App);
    fn open_prefix_restore(&self, id: GameId, window: &mut Window, cx: &mut App);
    fn on_file_picker_result(
        &self,
        target: FilePickerTarget,
        path: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) -> bool;
    fn transfer_sheet_ix(&self, cx: &App) -> Option<usize>;
    fn is_transfer_open(&self, cx: &App) -> bool;
    fn clear_transfer_sheet(&self, cx: &mut App);
    fn transfer_sheet_input(&self, input: GamepadInput, window: &mut Window, cx: &mut App);
    fn render_transfer_sheet(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement;

    // --- Hints ---
    fn hints(&self, overlay: &Overlay, cx: &App) -> Option<Vec<Hint>>;
}

pub type QuickAccessFactory =
    Rc<dyn Fn(BpHost, &mut Window, &mut App) -> Box<dyn QuickAccessController>>;
pub type BpTuningFactory = Rc<dyn Fn(BpHost, &mut Window, &mut App) -> Box<dyn BpTuningController>>;
pub type BpStoreFactory = Rc<dyn Fn(BpHost, &mut Window, &mut App) -> Box<dyn BpStoreController>>;

pub type BpStartGrabFn = Rc<dyn Fn(&App) -> Option<irori_ui::gamepad::InputLease>>;

/// Global hook registry installed by Big Picture satellite crates at startup
/// (`irori-bp-overlay`, `irori-bp-tuning`, `irori-bp-store`) and read by
/// `BigPictureView::new`.
#[derive(Default, Clone)]
pub struct BpHooks {
    pub quick_access: Option<QuickAccessFactory>,
    pub tuning: Option<BpTuningFactory>,
    pub store: Option<BpStoreFactory>,
    pub start_grab: Option<BpStartGrabFn>,
}

impl Global for BpHooks {}

/// Mutate the global [`BpHooks`] registry.
pub fn register_hooks(f: impl FnOnce(&mut BpHooks), cx: &mut App) {
    let hooks = cx.default_global::<BpHooks>();
    f(hooks);
}

/// Snapshot the currently registered [`BpHooks`].
pub fn bp_hooks(cx: &App) -> BpHooks {
    cx.try_global::<BpHooks>().cloned().unwrap_or_default()
}

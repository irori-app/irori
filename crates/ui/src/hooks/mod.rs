//! Application-level operations that need crates the UI layer does not depend
//! on (the concrete store crates, or another feature). The shell installs them
//! at startup; feature crates call them.

use gpui_kit::{App, Global};

pub mod addons;
pub mod backups;
mod dialogs;
pub mod fomod;
mod imports;
pub mod manage;
mod media;
pub mod studio;
#[cfg(test)]
mod tests;
pub mod tuning;
mod types;
pub mod v2_scene;
mod views;

pub(super) fn get<T: Clone>(cx: &App, f: impl FnOnce(&Hooks) -> Option<T>) -> Option<T> {
    cx.try_global::<Hooks>().and_then(f)
}

pub use addons::{
    AddonBpShelf, AddonBpShelfEntry, AddonSidebarEntry, AddonsHooks, BpExtensionShelvesFn,
    BpPacksPanelFn, ClearTrialSentinelFn, InvalidateSoundPackFn, PackApplyCallbacks,
    PacksSettingsPanelFn, RenderSidebarPageFn, SidebarPagesFn, TrialBarViewFn,
    bp_extension_shelves, bp_packs_panel, extensions_manage_tab, game_card_badges, has_addons,
    pack_apply_callbacks, packs_settings_panel, sidebar_pages, trial_bar_view,
};
pub use backups::{BackupsHooks, SaveBackupsPanelHandle, SyncSavesCallback};
pub use dialogs::{
    add_to_library, before_launch, dismiss_steam_library_hint, download_launchbox, import_folder,
    install_game, open_add_emulated_game, open_add_game_in_prefix, open_aurelia_login,
    open_diagnostics, open_emulation_setup, open_getting_started, open_move_to_prefix,
    open_nexus_window, open_play_with, open_playtime_dialog, open_steam_library_hint, play_game,
    prepare_game, resolve_launch_error, show_unlocks, steam_library_hint_shown, uninstall,
};
use fomod::OpenFomodDialogFn;
pub use fomod::{FomodCallbacks, FomodClosedFn, FomodDoneFn, FomodLabels, open_fomod_dialog_any};
pub use imports::{
    apply_steam_launch, bottles_detected, faugus_detected, heroic_detected, import_from_bottles,
    import_from_faugus, import_from_heroic, import_from_lutris, import_from_playnite,
    import_steam_collections, lutris_detected, romm_configured, steam_launch_state, sync_romm,
};
pub use manage::{
    CacheableTabHandle, DealsTabHandle, FriendsSourceKind, ModCollectionRef, ModHooks,
    ModStoreTabHandle, OnScummvmDone, clear_deals_cache, deals_tab, has_discover, has_mod_store,
    has_recomps, mod_hooks, mod_store_tab, news_tab, open_friends_dialog, open_login_dialog,
    open_rom_sources_dialog, open_scummvm_import_dialog, open_steam_library_dialog, recomps_tab,
    request_store_launcher, request_store_runner, request_store_xbox_app, request_stores_tab,
    start_scummvm_import_with_toast,
};
pub use media::{download_media_for_game, marquee_preview, open_scrape_dialog};
pub use tuning::{
    ActivatableViewHandle, BpAppearanceField, ButtonMapMode, ControllerTestHandle, EmuPanelKind,
    FrameGenDot, FrameGenHandle, HudPanelHandle, HudPanelScope, OpenFpsCapCb, OptiLane,
    OptiscalerHandle, RenodxHandle, ReshadeHandle, SettingsWriteFn, VkBasaltHandle,
    button_map_panel, controller_test_panel, controllers_panel, drop_frame_gen_cached_logos,
    emu_panel, frame_gen_panel, hex_patches_panel, hud_panel, mods_quick_panel, optiscaler_panel,
    render_bp_appearance_field, renodx_panel, replay_panel, reshade_panel, set_bp_appearance_field,
    set_emu_panel, steam_guide_overlay_panel, vkbasalt_panel,
};
pub use types::{
    CloseFn, GamePanel, ImportSummary, LutrisSkip, LutrisSummary, NexusEventCallback, NexusModJob,
    NexusWindowEvent, RommSyncSummary, SteamCollectionsImportSummary, SteamLaunchAction,
    SteamLaunchResult, SteamLaunchState, SteamLibraryHint, WebViewPointerCmd, WebViewPointerSink,
};
pub use v2_scene::V2SceneInput;
pub use views::{
    ActiveLibraryLook, active_library_look, addons_view, downloads_view, emulators_view,
    found_sources, game_panel, game_settings, game_setup, global_settings_view,
    open_emulated_library, open_library_look, open_library_with_status, open_mod_store,
    open_steam_store, open_store_page, prefix_detail_view, set_wine_manager_tab, stats_view,
    stores_view, wine_manager_view,
};

use types::{
    ActivatablePanelFn, AddEmulatedGameFn, AddGameInPrefixFn, AppCallbackFn, ApplySteamLaunchFn,
    BeforeLaunchFn, ButtonMapPanelFn, CacheableTabFn, ControllerTestPanelFn, DealsTabFn,
    EmulatedLibraryFn, FolderImport, FrameGenPanelFn, FriendsDialogFn, GameFn, GamePanelFn,
    GameSettingsFn, GameViewFn, GamesFn, HudPanelFn, ImportFn, InstallForImport, LauncherKindAppFn,
    LutrisFn, ModStoreTabFn, OpenFn, OpenLibraryWithStatusFn, OpenNexusWindowFn, OptiscalerPanelFn,
    PathFn, PrefixDetailViewFn, RenodxPanelFn, ReplayPanelFn, ReshadePanelFn, ResolveLaunchErrorFn,
    RommConfiguredFn, RunnerAppFn, RunnerWindowFn, ScummvmDialogFn, ScummvmToastFn, SectionViewFn,
    StaticStrAppFn, SteamCollectionsImportFn, SteamLaunchStateFn, StorePageFn, SyncRommFn,
    UnlocksFn, ViewFn, ViewTabFn, VkBasaltPanelFn,
};

type MarqueePreviewFn = fn(
    irori_core::GameId,
    &mut gpui_kit::Window,
    &mut gpui_kit::App,
) -> Option<gpui_kit::AnyElement>;

#[derive(Clone, Default)]
pub struct Hooks {
    pub import_folder: Option<FolderImport>,
    pub install_for_import: Option<InstallForImport>,
    /// Open the game-specific emulator and core selector.
    pub open_play_with: Option<GameFn>,
    pub import_from_heroic: Option<ImportFn>,
    /// Open the "Set up emulation" guide.
    pub open_emulation_setup: Option<OpenFn>,
    /// Start the LaunchBox database download (`irori_library::download_launchbox`).
    pub download_launchbox: Option<OpenFn>,
    /// Navigate to the Library screen with the Look popover already open.
    pub open_library_look: Option<OpenFn>,
    /// Observe the active library tab without depending on the library feature.
    pub active_library_look: Option<fn(&mut App) -> gpui_kit::Entity<ActiveLibraryLook>>,
    /// Open the "Getting started" checklist modal.
    pub open_getting_started: Option<OpenFn>,
    pub import_from_lutris: Option<LutrisFn>,
    pub import_from_bottles: Option<LutrisFn>,
    pub import_from_faugus: Option<LutrisFn>,
    pub import_from_playnite: Option<LutrisFn>,
    /// Make a view of one game for the library's Focus view and drawer.
    pub game_panel: Option<GamePanelFn>,
    /// Make the settings of one game for a screen that shows them in place (Big Picture).
    pub game_settings: Option<GameSettingsFn>,
    /// Show a page of a store's website (opens in the default browser).
    pub open_store_page: Option<StorePageFn>,
    pub steam_library_hint: Option<SteamLibraryHint>,
    /// Show achievement unlocks over a running game; returns false when unavailable.
    pub show_unlocks: Option<UnlocksFn>,
    /// Ask to uninstall a game.
    pub uninstall: Option<GameFn>,
    /// Make the Setup card of one game for its page.
    pub game_setup: Option<GameViewFn>,
    /// Make what the empty library shows: game sources found on this computer.
    pub found_sources: Option<ViewFn>,
    /// Make the Wine & Proton manager view shown inside Settings.
    pub wine_manager_view: Option<ViewFn>,
    /// Switch the active tab of the embedded Wine & Proton manager view.
    pub set_wine_manager_tab: Option<ViewTabFn>,
    /// Make the Emulators view shown inside Settings.
    pub emulators_view: Option<ViewFn>,
    /// Make the unified Addons view shown inside Settings.
    pub addons_view: Option<ViewFn>,
    /// Embedded desktop parity panels hosted inside Big Picture fullscreen.
    pub downloads_view: Option<ViewFn>,
    pub stores_view: Option<ViewFn>,
    pub stats_view: Option<ViewFn>,
    pub global_settings_view: Option<SectionViewFn>,
    /// Play one game (its copy) as the game page does: saves conflicts and
    /// missing files answered there (the game feature).
    pub play: Option<GameFn>,
    /// Intercept a launch before spawning (for example, a one-time first-run
    /// setup guide for a `self`-managed recompilation port).
    pub before_launch: Option<BeforeLaunchFn>,
    /// Handle store-specific typed launch errors (for example, Recomp BYOD
    /// ROM setup or executable picker modals) across every launch screen.
    pub resolve_launch_error: Option<ResolveLaunchErrorFn>,
    /// Install one game (its copy): the install sheet, or the store's own
    /// client for games Irori doesn't install (the game feature).
    pub install: Option<GameFn>,
    /// Open the unified Diagnostics sheet for one game (the game feature).
    pub open_diagnostics: Option<GameFn>,
    /// Open "Edit time played…" (total adjustment + dated/monthly manual log, owned by `feature-stats`).
    pub open_playtime_dialog: Option<GameFn>,
    /// Run first-launch/prefix preparation for an installed Windows game.
    pub prepare_game: Option<GameFn>,
    /// Open the unified PC Mod Store pre-focused on one game (the manage feature).
    pub open_mod_store: Option<GameFn>,
    pub mods: ModHooks,
    pub download_media_for_game: Option<GameFn>,
    pub open_scrape_dialog: Option<GamesFn>,
    /// Live video/marquee preview overlay for focused cards (`irori-ui-dialogs`).
    pub marquee_preview: Option<MarqueePreviewFn>,
    /// Open Irori's in-app `irori-sign-in --store` Nexus Mods companion window
    /// (with download & `nxm://` interception and controller virtual pointer IPC).
    pub open_nexus_window: Option<OpenNexusWindowFn>,
    /// Navigate directly to `Stores > Steam` (for example from a Windows-only
    /// Steam game's macOS bottle setup CTA).
    pub open_steam_store: Option<OpenFn>,
    /// Open the Aurelia QR login dialog directly (lives in `irori-manage`,
    /// which `irori-game` and `irori-ui` do not depend on).
    pub open_aurelia_login: Option<OpenFn>,
    /// Open the "Add game" dialog pre-filled for a local file or folder
    /// (lives in the library feature, which the manage feature doesn't depend on).
    pub add_to_library: Option<PathFn>,
    /// Navigate to the Library screen on the `Emulated` tab, optionally
    /// narrowed to one console/system id.
    pub open_emulated_library: Option<EmulatedLibraryFn>,
    /// Navigate to the Library screen filtered to a single play status.
    pub open_library_with_status: Option<OpenLibraryWithStatusFn>,
    /// Open the "Add game" dialog directly on the `Emulator` tab with
    /// `system_id` pre-selected.
    pub open_add_emulated_game: Option<AddEmulatedGameFn>,
    /// Whether RomM is enabled and connected. Reads memory only.
    pub romm_configured: Option<RommConfiguredFn>,
    /// Trigger an on-demand RomM library sync.
    pub sync_romm: Option<SyncRommFn>,
    /// Inspect a Steam app's `LaunchOptions` in `localconfig.vdf`.
    pub steam_launch_state: Option<SteamLaunchStateFn>,
    /// Apply `LaunchOptions` to a Steam app in `localconfig.vdf`, optionally
    /// closing Steam first and relaunching it silently (`-silent`).
    pub apply_steam_launch: Option<ApplySteamLaunchFn>,
    /// Import Steam favourites and manual collections from Steam's local data
    /// or client library into Irori.
    pub import_steam_collections: Option<SteamCollectionsImportFn>,
    /// Phase 2 tuning satellite panel factories (`feature-hud`,
    /// `feature-graphics-tuning`, `feature-controller`).
    pub hud_panel: Option<HudPanelFn>,
    pub controllers_panel: Option<ViewFn>,
    pub steam_guide_overlay_panel: Option<ViewFn>,
    pub button_map_panel: Option<ButtonMapPanelFn>,
    pub controller_test_panel: Option<ControllerTestPanelFn>,
    pub replay_panel: Option<ReplayPanelFn>,
    pub optiscaler_panel: Option<OptiscalerPanelFn>,
    pub reshade_panel: Option<ReshadePanelFn>,
    pub renodx_panel: Option<RenodxPanelFn>,
    pub frame_gen_panel: Option<FrameGenPanelFn>,
    pub vkbasalt_panel: Option<VkBasaltPanelFn>,
    pub hex_patches_panel: Option<ActivatablePanelFn>,
    pub mods_quick_panel: Option<ActivatablePanelFn>,
    pub drop_frame_gen_cached_logos: Option<OpenFn>,
    /// Phase 3 management satellite handles and cross-feature hooks
    /// (`feature-downloads`, `feature-onboarding`, `feature-mods`,
    /// `feature-discover`, `feature-emulators`, `feature-wine`).
    pub deals_tab: Option<DealsTabFn>,
    pub clear_deals_cache: Option<AppCallbackFn>,
    pub news_tab: Option<CacheableTabFn>,
    pub recomps_tab: Option<CacheableTabFn>,
    pub mod_store_tab: Option<ModStoreTabFn>,
    pub open_friends_dialog: Option<FriendsDialogFn>,
    pub open_rom_sources_dialog: Option<OpenFn>,
    pub open_scummvm_import_dialog: Option<ScummvmDialogFn>,
    pub start_scummvm_import_with_toast: Option<ScummvmToastFn>,
    pub request_store_runner: Option<RunnerAppFn>,
    pub request_store_launcher: Option<LauncherKindAppFn>,
    pub request_store_xbox_app: Option<AppCallbackFn>,
    pub request_stores_tab: Option<StaticStrAppFn>,
    pub open_steam_library_dialog: Option<OpenFn>,
    pub open_login_dialog: Option<RunnerWindowFn>,
    /// Phase 4B backups UI hooks (`feature-backups-ui`) and FOMOD wizard hook
    /// (`feature-mods`), decoupling `irori-ui` from all `services-*` crates.
    pub backups: BackupsHooks,
    /// Declarative packs, catalog, trial bar, and UI slot hooks (`feature-extensions`).
    pub addons: AddonsHooks,
    /// Freeform `composition.version: 2` scene renderer (`irori-ui-widgets`).
    pub v2_scene: Option<v2_scene::V2SceneFn>,
    /// Open the global desktop Command Palette / quick search (`Ctrl+K`).
    pub open_command_palette: Option<OpenFn>,
    /// Coalesced memory reclaim callback invoked by Studio after closing.
    pub studio_reclaim: Option<fn(&mut App)>,
    pub open_fomod_dialog: Option<OpenFomodDialogFn>,
    pub prefix_detail_view: Option<PrefixDetailViewFn>,
    pub open_add_game_in_prefix: Option<AddGameInPrefixFn>,
    pub open_move_to_prefix: Option<GameFn>,
}

impl Global for Hooks {}

pub fn install(hooks: Hooks, cx: &mut App) {
    cx.set_global(hooks);
}

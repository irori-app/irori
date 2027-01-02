//! Shared 10-foot Big Picture UI foundation (`irori-ui-bigpicture`, Layer 5b).
//!
//! Holds the themes, layout geometry, library/shelf models, navigation sound
//! synthesizer, on-screen keyboard, button glyphs, row/rail helpers, shared
//! overlay/picker/performance types, and typed cross-satellite hooks consumed
//! by `irori-bigpicture` core and its three satellite crates
//! (`irori-bp-overlay`, `irori-bp-tuning`, `irori-bp-store`). Zero `unsafe`.

#![forbid(unsafe_code)]

pub use irori_engines as engines;

pub mod ach_cache;
pub mod ach_summary;
pub mod animated_art;
pub mod backdrop_style;
pub mod colors;
pub mod display_modes;
pub mod editor_draft;
pub mod emu_cheats;
pub mod emu_textures;
pub mod gamepad_ext;
pub mod glyphs;
pub mod grid;
pub mod hooks;
pub mod idle;
pub mod intro;
pub mod launch_splash;
pub mod layout;
pub mod look;
pub mod manage_rows;
pub mod media;
pub mod menu_context;
pub mod model;
pub mod nav_sound;
pub mod nav_sound_pack;
mod nav_sound_synth;
pub mod options_ui;
pub use irori_ui_dialogs::controller_ui::osk;
pub mod osk_deck;
pub mod overlay_state;
pub mod pack_ambient;
pub mod pack_runtime;
pub mod page_helpers;
pub mod power_menu;
pub mod quick_types;
pub mod row_helpers;
pub mod session;
pub mod shelves;
pub mod tab_rail;
pub mod text;
pub mod theme;
pub mod top_bar;
pub mod types;

/// Record that Big Picture's first-run welcome flow was completed or skipped.
pub fn mark_bp_welcome_done() -> anyhow::Result<()> {
    let marker = irori_core::Paths::get()
        .state_dir()
        .join("bigpicture-welcome-done");
    irori_core_io::json_store::write_bytes(&marker, b"done\n")
}

use gpui_kit::{App, Global, KeyBinding, actions};
use irori_core::GameId;
use irori_ui::Route;
use irori_ui::gamepad;
use irori_ui::nav::{self, navigator};

pub use backdrop_style::{
    ART_OPACITY, BACKDROP_OPACITY_PRESETS, BackdropArtInputs, BackdropArtSource, BackdropBlur,
    BackdropViewKind, REDUCE_TRANSPARENCY_VEIL, ResolvedBackdropArt, VEIL, art_opacity,
    backdrop_opacity_label, pack_dim_to_opacity_pct, pack_game_art_params, resolve_backdrop_art,
    resolve_backdrop_source,
};
pub use colors::Colors;
pub use glyphs::{GlyphAssetFormat, GlyphFamily, GlyphPackCache};
pub use grid::{FocusGrid, GridMove};
pub use nav_sound_pack::{
    PackSoundSource, invalidate_sound_pack_cache, invalidate_sound_pack_cache_for,
};
pub use pack_ambient::{
    AmbientSuppressReason, BgmResolution, BgmSourceSlot, ImmediateStopReport,
    PackAmbientController, PackAmbientGate, PackAmbientTrack,
};
pub use shelves::{
    BpShelfSlot, ExtensionShelfData, ExtensionShelfEntry, build_rows_from_slots,
    build_rows_from_slots_on,
};
pub use theme::{
    BpPackResolveInput, BpUserOverrides, FocusIndicatorStyle, ResolvedBpPack, ResolvedCoverStyle,
    ResolvedFocusStyle,
};
pub use types::{
    EditorRow, FilePickerMode, FilePickerTarget, FrameGenMethod, Hint, HomeFocus, InstallChoiceRow,
    Overlay, PerfChoiceRow, PerfConflict, PerfRow, PerfScope, PerfSliderRow, PerfSnapshot, PerfTab,
    PickerKind, QuickChoiceRow, RowControl, SAVE_INTERVALS, SteamProbeCache, SteamSyncStatus,
    SyncMethod, Tab,
};

/// Key context of the Big Picture root element.
pub const CONTEXT: &str = "BigPicture";

static TEST_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Returns `true` when running inside unit tests or when an integration test
/// harness across Big Picture crates opted into deterministic offline mode via
/// [`enable_test_mode`].
pub fn is_test_mode() -> bool {
    cfg!(test) || TEST_MODE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Enable deterministic test-mode probes and silent audio across Big Picture
/// crates during cross-crate integration tests.
#[doc(hidden)]
pub fn enable_test_mode() {
    TEST_MODE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Key context of the Library tab's search field, which sits outside
/// [`CONTEXT`] so typed letters are not taken for Big Picture's keys.
pub const SEARCH_CONTEXT: &str = "BigPictureSearch";

actions!(
    irori_bigpicture,
    [
        /// Leave the Library's search field for the results.
        CloseSearch
    ]
);

gpui_kit::actions!(bigpicture, [ToggleAmbientMute]);

/// Big Picture's interface translations (`bigpicture.*` keys), one catalog
/// per language in [`irori_ui::i18n::LANGUAGES`].
pub static CATALOGS: irori_ui::i18n::Catalogs =
    irori_ui::i18n::WORKSPACE_CATALOGS.scoped("bigpicture.");

/// Register [`CATALOGS`] with `irori_ui::i18n`. Runs once; later calls do
/// nothing. Public helpers that return text (such as
/// [`gamepad_ext::BatteryExt::label`]) call it too, so they work before init.
pub fn register_catalogs() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| irori_ui::i18n::register(CATALOGS));
}

/// Keyboard equivalents of the controller inputs inside Big Picture: arrows
/// move, Enter opens, Space or Ctrl+Enter plays, Escape or Backspace goes back,
/// M or Shift+F10 opens the menu, Page Up/Down switch tabs (on a game's page,
/// they page through its log). In the search and log filter fields, Escape,
/// Enter and Down return to the results.
pub fn bind_keys(cx: &mut App) {
    let ctx = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", gamepad::Up, ctx),
        KeyBinding::new("down", gamepad::Down, ctx),
        KeyBinding::new("left", gamepad::Left, ctx),
        KeyBinding::new("right", gamepad::Right, ctx),
        KeyBinding::new("enter", gamepad::Confirm, ctx),
        KeyBinding::new("space", gamepad::Alt, ctx),
        KeyBinding::new("ctrl-enter", gamepad::Alt, ctx),
        KeyBinding::new("escape", gamepad::Back, ctx),
        KeyBinding::new("backspace", gamepad::Back, ctx),
        KeyBinding::new("/", gamepad::Search, ctx),
        KeyBinding::new("m", gamepad::Menu, ctx),
        KeyBinding::new("ctrl-m", ToggleAmbientMute, ctx),
        KeyBinding::new("shift-f10", gamepad::Menu, ctx),
        KeyBinding::new("pageup", gamepad::PrevPage, ctx),
        KeyBinding::new("pagedown", gamepad::NextPage, ctx),
        KeyBinding::new("[", gamepad::PrevTrigger, ctx),
        KeyBinding::new("]", gamepad::NextTrigger, ctx),
        KeyBinding::new("escape", CloseSearch, Some(SEARCH_CONTEXT)),
        KeyBinding::new("down", CloseSearch, Some(SEARCH_CONTEXT)),
    ]);
}

/// Enter Big Picture, or leave it when it is showing.
pub fn toggle_big_picture(cx: &mut App) {
    if navigator(cx).read(cx).current() == &Route::BigPicture {
        exit_big_picture(cx);
    } else {
        nav::navigate(Route::BigPicture, cx);
    }
}

/// A game Big Picture should show next (see [`show_game`]).
#[derive(Default)]
pub struct ShowGame(pub Option<GameId>);

impl Global for ShowGame {}

/// Focus `id` in Big Picture and open its commands (Install for a game that
/// isn't installed yet). Big Picture picks it up when it is open, or when it
/// opens next.
pub fn show_game(id: GameId, cx: &mut App) {
    cx.set_global(ShowGame(Some(id)));
}

/// The game requested through [`show_game`], once.
pub fn take_shown_game(cx: &mut App) -> Option<GameId> {
    let id = cx.try_global::<ShowGame>()?.0.clone()?;
    cx.set_global(ShowGame(None));
    Some(id)
}

/// Leave Big Picture: back to where the user came from, or the library when
/// Irori started in Big Picture. The view restores the window's previous
/// fullscreen state when it is released.
pub fn exit_big_picture(cx: &mut App) {
    let nav = navigator(cx);
    if nav.read(cx).can_go_back() {
        nav::go_back(cx);
    } else {
        nav::navigate(Route::Library, cx);
    }
}

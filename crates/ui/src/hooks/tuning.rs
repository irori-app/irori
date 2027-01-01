//! Opaque panel handles and hook wrappers decoupling `feature-settings` from
//! the optional Phase 2 tuning satellites (`feature-hud`,
//! `feature-graphics-tuning`, `feature-controller`).

use std::rc::Rc;

use gpui_kit::{AnyElement, AnyView, App, SharedString, Subscription, Window};
use irori_core::GameId;

use super::Hooks;

/// Callback invoked with mutable app context.
pub type AppCallback = Rc<dyn Fn(&mut App)>;
/// Callback invoked with mutable window and app context.
pub type WindowCallback = Rc<dyn Fn(&mut Window, &mut App)>;
/// Read-only predicate against app state.
pub(crate) type AppPredicate = Rc<dyn Fn(&App) -> bool>;
pub(crate) type AppAvailability = Rc<dyn Fn(&App) -> Option<bool>>;
/// Read-only optional label query against app state.
pub type AppOptLabel = Rc<dyn Fn(&App) -> Option<SharedString>>;
/// Read-only string query against app state.
pub(crate) type AppStringQuery = Rc<dyn Fn(&App) -> String>;
/// Read-only label query against app state.
pub(crate) type AppLabelQuery = Rc<dyn Fn(&App) -> SharedString>;
/// Read-only optional element renderer against app state.
pub(crate) type AppOptElement = Rc<dyn Fn(&App) -> Option<AnyElement>>;
/// Boolean setter against app state.
pub(crate) type BoolSetter = Rc<dyn Fn(bool, &mut App)>;
/// String-slice setter against app state.
pub(crate) type StrSetter = Rc<dyn Fn(&str, &mut App)>;
/// Static-string setter requiring window and app context.
pub(crate) type StaticStrWindowSetter = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;
/// OptiScaler lane selector callback.
pub(crate) type OptiLaneSetter = Rc<dyn Fn(OptiLane, &mut App)>;
/// Frame Generation sidebar dot query.
pub(crate) type FrameGenDotQuery = Rc<dyn Fn(&App) -> Option<FrameGenDot>>;
/// Installer for a window callback listener.
pub(crate) type WindowCallbackRegistrar = Rc<dyn Fn(WindowCallback, &mut App)>;
/// Observer registrar returning a GPUI subscription.
pub(crate) type ObserveAppFn = Rc<dyn Fn(AppCallback, &mut App) -> Subscription>;
/// Window-aware observer registrar returning a GPUI subscription.
pub(crate) type ObserveWindowFn = Rc<dyn Fn(WindowCallback, &mut Window, &mut App) -> Subscription>;

/// Scope of an embedded [`hud_panel`] view (Global settings vs Per-game).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HudPanelScope {
    Global,
    PerGame {
        id: GameId,
        is_native_linux: bool,
        is_steam: bool,
    },
}

/// Opaque handle to a Performance HUD panel instance.
#[derive(Clone)]
pub struct HudPanelHandle {
    pub bind_frame_rate: BindFrameRate,
    pub show_overview: AppCallback,
    pub view: AnyView,
    pub has_active_work: AppPredicate,
    pub set_tab_by_id: StrSetter,
}

/// Callback invoked when the HUD panel asks its host to jump to the FPS cap setting.
pub type OpenFpsCapCb = WindowCallback;

/// Mode for an embedded [`button_map_panel`] view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonMapMode {
    Devices,
    Navigation,
    Overview,
    Games,
    Test,
}

/// Opaque handle to a Controller Test panel allowing its host to pause/resume
/// 60 Hz telemetry when switching tabs.
#[derive(Clone)]
pub struct ControllerTestHandle {
    pub view: AnyView,
    pub set_telemetry_active: BoolSetter,
}

/// Active pipeline lane inside the OptiScaler master-detail editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptiLane {
    Upscaling,
    FrameGen,
    Latency,
}

/// Sidebar operational indicator emitted by the Frame Generation panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameGenDot {
    Active,
    Warning,
}

/// Opaque handle to an OptiScaler panel instance.
#[derive(Clone)]
pub struct OptiscalerHandle {
    pub has_unsaved_changes: AppPredicate,
    pub discard_pending_changes: WindowCallback,
    pub view: AnyView,
    pub activate: WindowCallback,
    pub refresh: WindowCallback,
    pub probe_local_manifest: WindowCallback,
    pub select_lane: OptiLaneSetter,
    pub is_installed_and_enabled: AppPredicate,
    pub active_fg_display: AppOptLabel,
    pub has_frame_gen_conflict: AppOptLabel,
    pub render_save_bar: AppOptElement,
    pub set_on_changed: WindowCallbackRegistrar,
    pub set_on_open_frame_gen: WindowCallbackRegistrar,
    pub observe: ObserveAppFn,
}

/// Opaque handle to a ReShade panel instance.
#[derive(Clone)]
pub struct ReshadeHandle {
    pub is_installed: AppPredicate,
    pub view: AnyView,
    pub activate: WindowCallback,
    pub refresh: WindowCallback,
    pub enable_from_sibling: WindowCallback,
    pub is_active: AppPredicate,
    pub overlay_key_label: AppStringQuery,
    pub effects_key_label: AppStringQuery,
    pub observe: ObserveAppFn,
}

/// Opaque handle to a RenoDX panel instance.
#[derive(Clone)]
pub struct RenodxHandle {
    pub is_installed: AppPredicate,
    pub is_active: AppPredicate,
    pub observe: ObserveAppFn,
    pub view: AnyView,
    pub activate: WindowCallback,
    pub refresh: WindowCallback,
}

/// Opaque handle to a Frame Generation panel instance.
#[derive(Clone)]
pub struct FrameGenHandle {
    pub view: AnyView,
    pub activate: WindowCallback,
    pub sidebar_dot: FrameGenDotQuery,
    pub sidebar_warning_tooltip: AppLabelQuery,
    pub observe: ObserveAppFn,
}

/// Opaque handle to a vkBasalt panel instance.
#[derive(Clone)]
pub struct VkBasaltHandle {
    pub is_active: AppPredicate,
    pub available: AppAvailability,
    pub view: AnyView,
    pub activate: WindowCallback,
    pub set_toggle_key: StaticStrWindowSetter,
    pub observe: ObserveAppFn,
}

/// Opaque handle to an activatable graphics panel (`HexPatchesPanel`, `ModsQuickPanel`).
#[derive(Clone)]
pub struct ActivatableViewHandle {
    pub view: AnyView,
    pub activate: WindowCallback,
    pub set_embedded: BoolSetter,
    pub observe_in: ObserveWindowFn,
}

fn hook<T: Clone>(cx: &App, get: impl FnOnce(&Hooks) -> &Option<T>) -> Option<T> {
    cx.try_global::<Hooks>().and_then(|h| get(h).clone())
}

pub fn hud_panel(
    scope: HudPanelScope,
    pinned_preview: bool,
    on_open_fps_cap: Option<OpenFpsCapCb>,
    window: &mut Window,
    cx: &mut App,
) -> Option<HudPanelHandle> {
    let f = hook(cx, |h| &h.hud_panel)?;
    Some(f(scope, pinned_preview, on_open_fps_cap, window, cx))
}

pub fn controllers_panel(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(hook(cx, |h| &h.controllers_panel)?(window, cx))
}

pub fn steam_guide_overlay_panel(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(hook(cx, |h| &h.steam_guide_overlay_panel)?(window, cx))
}

pub fn button_map_panel(mode: ButtonMapMode, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(hook(cx, |h| &h.button_map_panel)?(mode, window, cx))
}

pub fn controller_test_panel(window: &mut Window, cx: &mut App) -> Option<ControllerTestHandle> {
    Some(hook(cx, |h| &h.controller_test_panel)?(window, cx))
}

pub fn replay_panel(game_id: Option<GameId>, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(hook(cx, |h| &h.replay_panel)?(game_id, window, cx))
}

pub fn optiscaler_panel(id: GameId, window: &mut Window, cx: &mut App) -> Option<OptiscalerHandle> {
    Some(hook(cx, |h| &h.optiscaler_panel)?(id, window, cx))
}

pub fn reshade_panel(
    id: GameId,
    on_changed: WindowCallback,
    window: &mut Window,
    cx: &mut App,
) -> Option<ReshadeHandle> {
    Some(hook(cx, |h| &h.reshade_panel)?(id, on_changed, window, cx))
}

pub fn renodx_panel(
    id: GameId,
    on_changed: WindowCallback,
    on_enable_reshade: WindowCallback,
    window: &mut Window,
    cx: &mut App,
) -> Option<RenodxHandle> {
    let f = hook(cx, |h| &h.renodx_panel)?;
    Some(f(id, on_changed, on_enable_reshade, window, cx))
}

pub fn frame_gen_panel(
    id: GameId,
    optiscaler: Option<OptiscalerHandle>,
    on_open_optiscaler_fg: WindowCallback,
    window: &mut Window,
    cx: &mut App,
) -> Option<FrameGenHandle> {
    let f = hook(cx, |h| &h.frame_gen_panel)?;
    Some(f(id, optiscaler, on_open_optiscaler_fg, window, cx))
}

pub fn vkbasalt_panel(id: GameId, window: &mut Window, cx: &mut App) -> Option<VkBasaltHandle> {
    Some(hook(cx, |h| &h.vkbasalt_panel)?(id, window, cx))
}

pub fn hex_patches_panel(
    id: GameId,
    window: &mut Window,
    cx: &mut App,
) -> Option<ActivatableViewHandle> {
    Some(hook(cx, |h| &h.hex_patches_panel)?(id, window, cx))
}

pub fn mods_quick_panel(
    id: GameId,
    window: &mut Window,
    cx: &mut App,
) -> Option<ActivatableViewHandle> {
    Some(hook(cx, |h| &h.mods_quick_panel)?(id, window, cx))
}

pub fn drop_frame_gen_cached_logos(window: &mut Window, cx: &mut App) {
    if let Some(f) = hook(cx, |h| &h.drop_frame_gen_cached_logos) {
        f(window, cx);
    }
}

/// Which Big Picture appearance control Desktop Settings wants rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BpAppearanceField {
    Layout,
    CoverShape,
    Theme,
    Accent,
    SoundPack,
}

pub type SettingsWriteFn = Rc<dyn Fn(&'static str, serde_json::Value, &mut Window, &mut App)>;
pub(crate) type BpAppearanceFieldFn = Rc<
    dyn Fn(
        BpAppearanceField,
        &'static str,
        String,
        SettingsWriteFn,
        &mut Window,
        &mut App,
    ) -> AnyElement,
>;

struct BpAppearanceHook(BpAppearanceFieldFn);
impl gpui_kit::Global for BpAppearanceHook {}

pub fn set_bp_appearance_field(f: BpAppearanceFieldFn, cx: &mut App) {
    cx.set_global(BpAppearanceHook(f));
}

pub fn render_bp_appearance_field(
    field: BpAppearanceField,
    path: &'static str,
    current: String,
    write: SettingsWriteFn,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let f = cx.try_global::<BpAppearanceHook>()?.0.clone();
    Some(f(field, path, current, write, window, cx))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmuPanelKind {
    Cheats,
    Textures,
}

pub(crate) type EmuPanelFn =
    Rc<dyn Fn(EmuPanelKind, GameId, &mut Window, &mut App) -> ActivatableViewHandle>;

struct EmuPanelHook(EmuPanelFn);
impl gpui_kit::Global for EmuPanelHook {}

pub fn set_emu_panel(f: EmuPanelFn, cx: &mut App) {
    cx.set_global(EmuPanelHook(f));
}

pub fn emu_panel(
    kind: EmuPanelKind,
    id: GameId,
    window: &mut Window,
    cx: &mut App,
) -> Option<ActivatableViewHandle> {
    let f = cx.try_global::<EmuPanelHook>()?.0.clone();
    Some(f(kind, id, window, cx))
}

/// Host integration shared by the global and per-game HUD editors.
pub trait FrameRateHost {
    fn gamescope(&self, cx: &App) -> bool;
    fn cap(&self, cx: &App) -> Option<u32>;
    fn render(&self, window: &mut Window, cx: &mut App) -> AnyElement;
    fn open_gamescope(&self, cx: &mut App);
    fn observe(&self, notify: AppCallback, cx: &mut App) -> Option<Subscription>;
}
pub type FrameRateBinding = Rc<dyn FrameRateHost>;
pub(crate) type BindFrameRate = Rc<dyn Fn(FrameRateBinding, &mut App)>;

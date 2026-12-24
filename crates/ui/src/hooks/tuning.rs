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
pub type AppPredicate = Rc<dyn Fn(&App) -> bool>;
/// Read-only optional label query against app state.
pub type AppOptLabel = Rc<dyn Fn(&App) -> Option<SharedString>>;
/// Read-only string query against app state.
pub type AppStringQuery = Rc<dyn Fn(&App) -> String>;
/// Read-only label query against app state.
pub type AppLabelQuery = Rc<dyn Fn(&App) -> SharedString>;
/// Read-only optional element renderer against app state.
pub type AppOptElement = Rc<dyn Fn(&App) -> Option<AnyElement>>;
/// Boolean setter against app state.
pub type BoolSetter = Rc<dyn Fn(bool, &mut App)>;
/// String-slice setter against app state.
pub type StrSetter = Rc<dyn Fn(&str, &mut App)>;
/// Static-string setter requiring window and app context.
pub type StaticStrWindowSetter = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;
/// OptiScaler lane selector callback.
pub type OptiLaneSetter = Rc<dyn Fn(OptiLane, &mut App)>;
/// Frame Generation sidebar dot query.
pub type FrameGenDotQuery = Rc<dyn Fn(&App) -> Option<FrameGenDot>>;
/// Installer for a window callback listener.
pub type WindowCallbackRegistrar = Rc<dyn Fn(WindowCallback, &mut App)>;
/// Observer registrar returning a GPUI subscription.
pub type ObserveAppFn = Rc<dyn Fn(AppCallback, &mut App) -> Subscription>;
/// Window-aware observer registrar returning a GPUI subscription.
pub type ObserveWindowFn = Rc<dyn Fn(WindowCallback, &mut Window, &mut App) -> Subscription>;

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
    pub view: AnyView,
    pub has_active_work: AppPredicate,
    pub set_tab_by_id: StrSetter,
}

/// Callback invoked when the HUD panel asks its host to jump to the FPS cap setting.
pub type OpenFpsCapCb = WindowCallback;

/// Mode for an embedded [`button_map_panel`] view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonMapMode {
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
    pub view: AnyView,
    pub activate: WindowCallback,
    pub refresh: WindowCallback,
    pub enable_from_sibling: WindowCallback,
    pub is_active: AppPredicate,
    pub overlay_key_label: AppStringQuery,
    pub observe: ObserveAppFn,
}

/// Opaque handle to a RenoDX panel instance.
#[derive(Clone)]
pub struct RenodxHandle {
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

/// Build the Performance HUD panel when `feature-hud` is registered.
pub fn hud_panel(
    scope: HudPanelScope,
    pinned_preview: bool,
    on_open_fps_cap: Option<OpenFpsCapCb>,
    window: &mut Window,
    cx: &mut App,
) -> Option<HudPanelHandle> {
    let f = cx.try_global::<Hooks>().and_then(|h| h.hud_panel.clone())?;
    Some(f(scope, pinned_preview, on_open_fps_cap, window, cx))
}

/// Build the connected-controllers panel when `feature-controller` is registered.
pub fn controllers_panel(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.controllers_panel.clone())?;
    Some(f(window, cx))
}

/// Build the controller button-map panel (`Overview` or `Games`) when `feature-controller` is registered.
pub fn button_map_panel(mode: ButtonMapMode, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.button_map_panel.clone())?;
    Some(f(mode, window, cx))
}

/// Build the controller test panel with telemetry toggle handle when `feature-controller` is registered.
pub fn controller_test_panel(window: &mut Window, cx: &mut App) -> Option<ControllerTestHandle> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.controller_test_panel.clone())?;
    Some(f(window, cx))
}

/// Build the Replay Buffer settings panel when `feature-controller` is registered.
pub fn replay_panel(game_id: Option<GameId>, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.replay_panel.clone())?;
    Some(f(game_id, window, cx))
}

/// Build an OptiScaler panel handle when `feature-graphics-tuning` is registered.
pub fn optiscaler_panel(id: GameId, window: &mut Window, cx: &mut App) -> Option<OptiscalerHandle> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.optiscaler_panel.clone())?;
    Some(f(id, window, cx))
}

/// Build a ReShade panel handle when `feature-graphics-tuning` is registered.
pub fn reshade_panel(
    id: GameId,
    on_changed: WindowCallback,
    window: &mut Window,
    cx: &mut App,
) -> Option<ReshadeHandle> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.reshade_panel.clone())?;
    Some(f(id, on_changed, window, cx))
}

/// Build a RenoDX panel handle when `feature-graphics-tuning` is registered.
pub fn renodx_panel(
    id: GameId,
    on_changed: WindowCallback,
    on_enable_reshade: WindowCallback,
    window: &mut Window,
    cx: &mut App,
) -> Option<RenodxHandle> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.renodx_panel.clone())?;
    Some(f(id, on_changed, on_enable_reshade, window, cx))
}

/// Build a Frame Generation panel handle when `feature-graphics-tuning` is registered.
pub fn frame_gen_panel(
    id: GameId,
    optiscaler: Option<OptiscalerHandle>,
    on_open_optiscaler_fg: WindowCallback,
    window: &mut Window,
    cx: &mut App,
) -> Option<FrameGenHandle> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.frame_gen_panel.clone())?;
    Some(f(id, optiscaler, on_open_optiscaler_fg, window, cx))
}

/// Build a vkBasalt panel handle when `feature-graphics-tuning` is registered.
pub fn vkbasalt_panel(id: GameId, window: &mut Window, cx: &mut App) -> Option<VkBasaltHandle> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.vkbasalt_panel.clone())?;
    Some(f(id, window, cx))
}

/// Build a Hex Patches panel handle when `feature-graphics-tuning` is registered.
pub fn hex_patches_panel(
    id: GameId,
    window: &mut Window,
    cx: &mut App,
) -> Option<ActivatableViewHandle> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.hex_patches_panel.clone())?;
    Some(f(id, window, cx))
}

/// Build a Mods Quick panel handle when `feature-graphics-tuning` is registered.
pub fn mods_quick_panel(
    id: GameId,
    window: &mut Window,
    cx: &mut App,
) -> Option<ActivatableViewHandle> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.mods_quick_panel.clone())?;
    Some(f(id, window, cx))
}

/// Drop cached Frame Generation brand logos when Settings is evicted.
pub fn drop_frame_gen_cached_logos(window: &mut Window, cx: &mut App) {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.drop_frame_gen_cached_logos.clone())
    {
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

/// Callback invoked by embedded appearance controls to write a settings path.
pub type SettingsWriteFn = Rc<dyn Fn(&'static str, serde_json::Value, &mut Window, &mut App)>;

/// Renderer registered by `feature-bp-tuning` for Desktop Big Picture appearance fields.
pub type BpAppearanceFieldFn = Rc<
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

/// Register the Desktop Big Picture appearance control renderer.
pub fn set_bp_appearance_field(f: BpAppearanceFieldFn, cx: &mut App) {
    cx.set_global(BpAppearanceHook(f));
}

/// Render a Desktop Big Picture appearance field when `feature-bp-tuning` is registered.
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

//! Settings -> Controller: Interactive views for `Overview`, `In-game remaps`, and `Test`.

mod calibrate;
mod games;
mod overview;
mod profiles;
mod stage;
#[cfg(feature = "steam-controller")]
mod steam_controller;
pub(crate) mod studio;
#[cfg(test)]
mod tests;
mod universal;
pub mod wizard;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, ElementId, Entity, FocusHandle,
    Focusable, Hsla, Image, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Pixels, Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_settings_schema::controller_prefs::{ConfirmButton, ControllerPrefs, GlyphStyle};
use irori_ui::appearance::hex;
use irori_ui::art::LruImageCache;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::gamepad::bindings::{ButtonMap, CALIBRATION_ORDER, REBINDABLE};
use irori_ui::gamepad::drawing::{Colours, Part, Shape};
use irori_ui::gamepad::{
    self, ControllerKind, GamepadInput, PadButton, RumbleCommand, RumblePattern,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::settings_widgets::{CAPSULE_RADIUS, group_panel};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};
use irori_ui_dialogs::controller_ui::CONTROLLER_MAX_WIDTH_REM;

use crate::controllers::{
    ControllerStripSpec, RefreshCallback, active_controller, connected_controllers,
    render_controller_strip, selected_controller_model,
};

use self::calibrate::CalibrateState;
use self::overview::{HoveredShortcut, SETTINGS_CHROME_W_REM};

static PROFILE_SYNC_GEN: AtomicU64 = AtomicU64::new(0);
static PROFILE_SYNC_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn sync_profile_files_async(prefs: ControllerPrefs, cx: &App) {
    let seq = PROFILE_SYNC_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let paths = irori_core::Paths::get().clone();
    drop(backend(cx).spawn_blocking_erased(Box::new(move || {
        let _g = PROFILE_SYNC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if PROFILE_SYNC_GEN.load(Ordering::SeqCst) == seq {
            prefs.sync_profile_files(&paths);
        }
    })));
}

pub(super) fn write_profile_file_async(
    prefs: ControllerPrefs,
    profile_id: String,
    path: PathBuf,
    context: &'static str,
    cx: &App,
) {
    drop(backend(cx).spawn_blocking_erased(Box::new(move || {
        let _g = PROFILE_SYNC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(err) = prefs.write_profile_file(&profile_id, &path) {
            tracing::warn!(profile = %profile_id, path = %path.display(), error = %err, "{context}");
        }
    })));
}

pub(crate) fn row() -> Div {
    h_flex().items_center()
}
pub(crate) fn wrap_row() -> Div {
    h_flex().flex_wrap().items_center()
}
pub(crate) fn row_between() -> Div {
    h_flex().w_full().min_w_0().items_center().justify_between()
}
pub(crate) fn col() -> Div {
    v_flex().w_full().min_w_0()
}
pub(crate) fn txt_xs(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_xs().text_color(color).child(text.into())
}
pub(crate) fn txt_xs_bold(text: impl Into<SharedString>, color: Hsla) -> Div {
    txt_xs(text, color).font_semibold()
}
pub(crate) fn dot(size_rem: f32, color: Hsla) -> Div {
    div()
        .size(rems(size_rem))
        .flex_shrink_0()
        .rounded_full()
        .bg(color)
}
pub(crate) fn card_box(radius: Pixels, bg: Hsla, border: Hsla) -> Div {
    div().rounded(radius).bg(bg).border_1().border_color(border)
}
pub(super) fn panel_card(cx: &App) -> Div {
    group_panel(cx).min_w_0().flex().flex_col()
}
pub(super) fn abs_rect(x: f32, y: f32, w: f32, h: f32) -> Div {
    div()
        .absolute()
        .left(rems(x))
        .top(rems(y))
        .w(rems(w))
        .h(rems(h))
}
pub(super) fn abs_center(x: f32, y: f32, w: f32, h: f32) -> Div {
    abs_rect(x, y, w, h).flex().items_center().justify_center()
}
pub(super) trait CapBtnExt {
    fn dbg(self, id: impl Into<SharedString>) -> Self;
}
impl CapBtnExt for CapsuleBtn {
    fn dbg(mut self, id: impl Into<SharedString>) -> Self {
        self.debug_id = Some(id.into());
        self
    }
}

pub(crate) fn btn_sm(
    id: impl Into<ElementId>,
    variant: CapsuleBtnVariant,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        label: Some(label),
        on_click: Some(Box::new(on_click)),
        ..CapsuleBtn::new(id.into(), variant)
    }
}

pub(crate) fn btn_xs(
    id: impl Into<ElementId>,
    variant: CapsuleBtnVariant,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        size: Size::XSmall,
        ..btn_sm(id, variant, label, on_click)
    }
}

pub(crate) fn btn_ic(
    id: impl Into<ElementId>,
    variant: CapsuleBtnVariant,
    size: Size,
    icon: IconName,
    label: Option<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    CapsuleBtn {
        size,
        icon: Some(icon),
        label,
        on_click: Some(Box::new(on_click)),
        ..CapsuleBtn::new(id.into(), variant)
    }
}

pub(super) fn capsule_dropdown(id: impl Into<ElementId>, size: Size) -> Button {
    Button::new(id)
        .outline()
        .with_size(size)
        .rounded(CAPSULE_RADIUS)
        .dropdown_caret(true)
}

pub(super) fn menu_choice(
    label: impl Into<SharedString>,
    checked: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label.into())
        .checked(checked)
        .on_click(move |_, _, cx| on_click(cx))
}

pub(super) fn notify_refresh(cx: &Context<ButtonMapPanel>) -> RefreshCallback {
    let this = cx.entity().downgrade();
    std::rc::Rc::new(move |cx: &mut App| {
        this.update(cx, |this, cx| {
            if this.mode == PanelMode::Games {
                this.discover(cx)
            }
            cx.notify()
        })
        .ok();
    })
}

pub(super) fn studio_svg_colours(cx: &App) -> Colours {
    let c = UiColors::of(cx);
    let body = c.secondary.blend(c.fg.opacity(0.095));
    Colours {
        light: !cx.theme().mode.is_dark(),
        body: hex(body),
        outline: hex(c.border.blend(c.fg.opacity(0.24))),
        part: hex(c.muted_bg.blend(c.fg.opacity(0.055))),
        lit: hex(body.blend(c.primary.opacity(0.26))),
        lit_stroke: hex(body.blend(c.primary.opacity(0.74))),
        active: hex(c.primary),
        ring: hex(cx.theme().ring),
    }
}

pub(super) fn studio_halo_backdrop(w: f32, h: f32, cx: &App) -> [AnyElement; 2] {
    let c = UiColors::of(cx);
    [
        abs_rect(-w * 0.08, h * 0.04, w * 1.16, h * 0.88)
            .rounded_full()
            .bg(c.fg.opacity(0.026))
            .into_any_element(),
        abs_rect(w * 0.08, h * 0.14, w * 0.84, h * 0.66)
            .rounded_full()
            .bg(c.primary.opacity(0.045))
            .into_any_element(),
    ]
}

pub(super) fn stage_viewport_rems(window: &Window, min_w: f32) -> (f32, f32) {
    let vis = irori_ui::style::visible_size(window);
    let rem = f32::from(window.rem_size()).max(1.0);
    let avail_w = (f32::from(vis.width) / rem - SETTINGS_CHROME_W_REM)
        .clamp(min_w, CONTROLLER_MAX_WIDTH_REM - 4.5);
    (avail_w, f32::from(vis.height) / rem)
}

pub(super) fn render_glyph_dropdown(
    id: &'static str,
    size: Size,
    tooltip: Option<SharedString>,
    prefs: &ControllerPrefs,
    shown: ControllerKind,
) -> AnyElement {
    let label = if prefs.glyphs == GlyphStyle::Auto {
        t_args(
            "settings.controller_map.overview.automatic_resolved",
            &[("value", layout_family_name(shown))],
        )
    } else {
        glyph_style_label(prefs.glyphs)
    };
    let current = prefs.glyphs;
    capsule_dropdown(id, size)
        .when_some(tooltip, |b, tip| b.tooltip(tip))
        .label(label)
        .dropdown_menu(move |mut menu, _, _| {
            for style in [
                GlyphStyle::Auto,
                GlyphStyle::Xbox,
                GlyphStyle::PlayStation,
                GlyphStyle::Nintendo,
            ] {
                menu = menu.item(menu_choice(
                    glyph_style_label(style),
                    style == current,
                    move |cx| {
                        let mut next = ButtonMapPanel::prefs(cx);
                        next.glyphs = style;
                        ButtonMapPanel::save(next, cx);
                    },
                ));
            }
            menu
        })
        .into_any_element()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelMode {
    Overview,
    Games,
    Test,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Job {
    Input(GamepadInput),
    Move,
}

pub(crate) fn game_and_test_lit_parts() -> Vec<Part> {
    CALIBRATION_ORDER
        .iter()
        .copied()
        .map(Part::Button)
        .collect()
}

pub(super) fn glyph_style_label(style: GlyphStyle) -> SharedString {
    match style {
        GlyphStyle::Auto => t("settings.controller_map.automatic"),
        GlyphStyle::Xbox => "Xbox".into(),
        GlyphStyle::PlayStation => "PlayStation".into(),
        GlyphStyle::Nintendo => "Nintendo".into(),
    }
}

pub(super) fn confirm_label(choice: ConfirmButton) -> SharedString {
    t(match choice {
        ConfirmButton::Auto => "settings.controller_map.confirm.auto",
        ConfirmButton::South => "settings.controller_map.confirm.south",
        ConfirmButton::East => "settings.controller_map.confirm.east",
    })
}

pub(crate) use irori_ui_dialogs::controller_ui::{guide_label, layout_family_name};

pub(super) fn is_round_button(button: PadButton) -> bool {
    matches!(
        button,
        PadButton::South | PadButton::East | PadButton::West | PadButton::North
    )
}

pub(super) fn render_keycap(
    label: SharedString,
    round: bool,
    active: bool,
    cx: &App,
) -> AnyElement {
    let t = cx.theme();
    let (bg, fg, bd) = if active {
        (t.primary, t.primary_foreground, t.primary)
    } else {
        (t.background, t.foreground, t.border)
    };
    let cap = card_box(if round { CAPSULE_RADIUS } else { t.radius }, bg, bd)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .text_color(fg)
        .text_xs()
        .font_semibold()
        .child(label);
    if round {
        cap.size_6()
    } else {
        cap.h_6().min_w(rems(2.0)).px_1p5()
    }
    .into_any_element()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ProfileNameMode {
    Create { clone_from: Option<String> },
    Rename { profile_id: String },
}

pub struct ButtonMapPanel {
    pub(super) mode: PanelMode,
    universal: universal::Controls,
    studio: Option<Box<studio::Studio>>,
    navigation_only: bool,
    devices_only: bool,
    hovered_shortcut: Option<HoveredShortcut>,
    pub(super) hovered_part: Option<Part>,
    preview_button: Option<PadButton>,
    button_list_open: bool,
    pub(super) editing_nav_input: Option<GamepadInput>,
    pub(super) editing_game_btn: Option<PadButton>,
    pub(super) overview_rumble_until: Option<Instant>,
    pub(super) deleting_profile: bool,
    pub(super) profile_usage_for: Option<String>,
    pub(super) profile_usage_games: Vec<(irori_core::GameId, String)>,
    pub(super) profile_name_mode: Option<ProfileNameMode>,
    pub(super) profile_name_input: Entity<InputState>,
    pub(super) steam_bar_open: bool,
    pub(super) has_mangohud_bin: bool,
    pub(super) uinput_status: gamepad::UinputStatus,
    live_sheet: Option<(Shape, Hsla, Hsla, Arc<Image>)>,
    pub(super) base_svgs: HashMap<(Shape, Colours, bool), Arc<Image>>,
    pub(super) window_handle: gpui_kit::AnyWindowHandle,
    calibrate: CalibrateState,
    telemetry_active: bool,
    telemetry_guard: Option<gamepad::TelemetryGuard>,
    cal_capture: Option<gamepad::ButtonCapture>,
    focus: FocusHandle,
    capture: Option<gamepad::ButtonCapture>,
    pub(super) images: Entity<LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for ButtonMapPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ButtonMapPanel {
    pub fn new_overview(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_mode(PanelMode::Overview, window, cx)
    }
    pub fn new_devices(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut panel = Self::new_overview(window, cx);
        panel.devices_only = true;
        panel
    }
    pub fn new_navigation(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut panel = Self::new_overview(window, cx);
        panel.navigation_only = true;
        panel
    }
    pub fn new_games(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_mode(PanelMode::Games, window, cx)
    }
    pub fn new_test(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_mode(PanelMode::Test, window, cx)
    }

    fn new_with_mode(mode: PanelMode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (settings, selected, focus) = (
            models(cx).settings.clone(),
            selected_controller_model(cx),
            cx.focus_handle(),
        );
        let profile_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.controller_map.games.profile_name_placeholder"))
        });
        let mut subscriptions = vec![
            cx.observe(&settings, |panel, model, cx| {
                if let Some(s) = &mut panel.studio {
                    s.refresh_map(&model.read(cx).app.controller);
                }
                cx.notify()
            }),
            cx.observe(&selected, |this, _, cx| {
                this.preview_button = None;
                cx.notify()
            }),
            cx.on_focus_out(&focus, window, |this, _, _, cx| {
                if let Some(s) = &mut this.studio {
                    s.cancel_trial();
                }
                this.stop_editing(cx);
            }),
            cx.on_focus_lost(window, |this, _, cx| this.pause_active_session(cx)),
            cx.observe_window_activation(window, |this, w, cx| {
                if !w.is_window_active() {
                    this.pause_active_session(cx);
                } else if this.studio.is_some() && w.has_active_dialog(cx) {
                    this.capture_studio(w, cx);
                } else if this.mode == PanelMode::Test && this.telemetry_active {
                    this.acquire_calibration_guards(cx);
                }
            }),
            cx.subscribe_in(
                &profile_name_input,
                window,
                |this, _, ev: &InputEvent, w, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. }) {
                        this.commit_profile_name(w, cx);
                    }
                },
            ),
        ];
        if let Some(model) = gamepad::model(cx) {
            subscriptions.push(cx.observe_in(&model, window, |this, model, w, cx| {
                if let Some(studio) = &mut this.studio {
                    let live = model.read(cx).telemetry().clone();
                    if studio.on_snapshot(&live, w, cx) {
                        cx.notify();
                    }
                    return;
                }
                if this.mode == PanelMode::Test && this.telemetry_active {
                    this.calibrate.absorb(model.read(cx).telemetry());
                }
                cx.notify();
            }));
        }
        if let Some(nav) = cx.try_global::<irori_ui::nav::NavigatorHandle>() {
            let nav = nav.0.clone();
            subscriptions.push(cx.observe(&nav, |this, _, cx| this.pause_active_session(cx)));
        }
        let cached_hud = irori_runtime::hud::hardware_linux::cached_linux_hud_env_effective();
        let has_mangohud_bin = cached_hud
            .as_ref()
            .is_some_and(|e| e.mangohud_bin_path.is_some());
        if cached_hud.is_none()
            && irori_settings_schema::HudBackend::current()
                == irori_settings_schema::HudBackend::MangoHud
        {
            let task = irori_ui::run(cx, async {
                Ok(
                    irori_runtime::hud::hardware_linux::detect_linux_hud_env_effective()
                        .mangohud_bin_path
                        .is_some(),
                )
            });
            cx.spawn(async move |this, cx| {
                if let Ok(found) = task.await {
                    let _ = this.update(cx, |this, cx| {
                        if this.has_mangohud_bin != found {
                            this.has_mangohud_bin = found;
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
        let window_handle = window.window_handle();
        cx.on_release(move |this: &mut Self, cx| {
            if let Some((_, _, _, img)) = this.live_sheet.take() {
                irori_ui::art::drop_image_asset_in(img, window_handle, cx);
            }
            for (_, img) in this.base_svgs.drain() {
                irori_ui::art::drop_image_asset_in(img, window_handle, cx);
            }
        })
        .detach();
        Self {
            mode,
            studio: None,
            universal: universal::Controls::new(mode == PanelMode::Games, window, cx),
            navigation_only: false,
            devices_only: false,
            hovered_shortcut: None,
            hovered_part: None,
            preview_button: None,
            button_list_open: false,
            editing_nav_input: None,
            editing_game_btn: None,
            overview_rumble_until: None,
            deleting_profile: false,
            profile_usage_for: None,
            profile_usage_games: Vec::new(),
            profile_name_mode: None,
            profile_name_input,
            steam_bar_open: false,
            has_mangohud_bin,
            uinput_status: backend(cx).uinput_status(),
            live_sheet: None,
            base_svgs: HashMap::with_capacity(6),
            window_handle,
            calibrate: CalibrateState::default(),
            telemetry_active: false,
            telemetry_guard: None,
            cal_capture: None,
            focus,
            capture: None,
            images: LruImageCache::new(16, cx),
            _subscriptions: subscriptions,
        }
    }

    fn pause_active_session(&mut self, cx: &mut Context<Self>) {
        self.release_studio();
        self.stop_editing(cx);
        self.release_calibration_guards();
    }

    pub fn set_telemetry_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.telemetry_active == active {
            return;
        }
        self.telemetry_active = active;
        if active && self.mode == PanelMode::Test {
            self.acquire_calibration_guards(cx);
        } else {
            self.release_calibration_guards();
        }
        cx.notify();
    }

    fn acquire_calibration_guards(&mut self, cx: &mut Context<Self>) {
        if self.telemetry_guard.is_none() {
            self.telemetry_guard = gamepad::start_telemetry(cx);
        }
        if self.cal_capture.is_none() {
            self.cal_capture = Some(gamepad::capture_buttons_raw(cx, |_, _, _, _| {}));
        }
    }

    fn release_calibration_guards(&mut self) {
        self.telemetry_guard = None;
        self.cal_capture = None;
    }

    fn begin_button_capture(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_btn: impl Fn(&mut Self, PadButton, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let (handle, view) = (window.window_handle(), cx.entity().downgrade());
        self.capture = Some(gamepad::capture_buttons_raw(cx, move |button, _, _, cx| {
            let _ = handle.update(cx, |_, w, cx| {
                let _ = view.update(cx, |this, cx| on_btn(this, button, w, cx));
            });
        }));
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn start_editing_nav(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing_nav_input == Some(input) {
            self.stop_editing(cx);
            return;
        }
        self.editing_nav_input = Some(input);
        self.hovered_shortcut = None;
        self.hovered_part = None;
        self.begin_button_capture(window, cx, |this, physical, window, cx| {
            if let Some(inp) = this.editing_nav_input {
                if REBINDABLE.contains(&physical) {
                    this.assign_nav_and_stop(inp, physical, Self::actual_kind(cx), window, cx);
                }
            } else {
                this.capture = None;
            }
        });
    }

    pub(super) fn trigger_overview_rumble(&mut self, cx: &mut Context<Self>) {
        let dur = Duration::from_millis(450);
        gamepad::trigger_rumble(
            RumbleCommand::with_pattern(0.85, 0.85, dur, RumblePattern::Steady),
            cx,
        );
        self.overview_rumble_until = Some(Instant::now() + dur);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(dur).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .overview_rumble_until
                    .is_some_and(|u| Instant::now() >= u)
                {
                    this.overview_rumble_until = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn is_overview_rumbling(&self) -> bool {
        self.overview_rumble_until
            .is_some_and(|u| Instant::now() < u)
    }

    pub(super) fn start_editing_game(
        &mut self,
        logical: PadButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_game_btn = Some(logical);
        self.begin_button_capture(window, cx, |this, physical, _, cx| {
            if let Some(btn) = this.editing_game_btn {
                this.assign_game_button(btn, physical, cx);
            } else {
                this.capture = None;
            }
        });
    }

    pub(super) fn stop_editing(&mut self, cx: &mut Context<Self>) {
        if self.editing_nav_input.take().is_some()
            | self.editing_game_btn.take().is_some()
            | self.capture.take().is_some()
        {
            cx.notify();
        }
    }

    pub(super) fn assign_game_button(
        &mut self,
        logical: PadButton,
        physical: PadButton,
        cx: &mut Context<Self>,
    ) {
        let prefs = Self::prefs(cx);
        let shown = ButtonMap::from_prefs(&prefs).display_kind(Self::actual_kind(cx));
        let pad = Self::active_game_pad(shown, cx);
        let next = ButtonMap::assigning_game_button(
            &prefs,
            &pad.identity(),
            pad.sdl_profile(),
            logical,
            physical,
        );
        Self::save(next, cx);
        self.stop_editing(cx);
        cx.notify();
    }

    pub(super) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (self.editing_game_btn.is_some() || self.editing_nav_input.is_some())
            && event.keystroke.key.eq_ignore_ascii_case("escape")
            && !event.keystroke.modifiers.modified()
        {
            cx.stop_propagation();
            self.stop_editing(cx);
        }
    }

    pub(super) fn prefs(cx: &App) -> ControllerPrefs {
        models(cx).settings.read(cx).app.controller.clone()
    }

    pub(super) fn actual_kind(cx: &App) -> ControllerKind {
        active_controller(cx).map_or(ControllerKind::Xbox, |c| c.kind)
    }

    pub(super) fn save(prefs: ControllerPrefs, cx: &mut App) {
        sync_profile_files_async(prefs.clone(), cx);
        backend(cx).settings.update_app(|s| s.controller = prefs);
    }

    pub(super) fn active_parts(&self) -> Vec<Part> {
        if self.mode != PanelMode::Games {
            return Vec::new();
        }
        self.editing_game_btn
            .map(Part::Button)
            .or(self.hovered_part)
            .into_iter()
            .collect()
    }
}

impl Render for ButtonMapPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.studio.is_some() {
            return self.render_studio(window, cx);
        }
        if self.mode == PanelMode::Overview {
            return self.render_overview(window, cx);
        }
        let prefs = Self::prefs(cx);
        let shown = ButtonMap::from_prefs(&prefs).display_kind(Self::actual_kind(cx));
        let live = gamepad::model(cx)
            .map(|m| m.read(cx).telemetry().clone())
            .unwrap_or_default();
        let (controllers, selected_pad) = (connected_controllers(cx), active_controller(cx));
        let pad = Self::active_game_pad(shown, cx);
        let stage = stage::HeroStageCtx {
            prefs: &prefs,
            pad: &pad,
            selected_pad,
            shown,
            live: &live,
        };
        let content = if self.mode == PanelMode::Games {
            self.render_games_panel(stage, &controllers, window, cx)
        } else {
            self.render_hero_stage(stage, window, cx)
        };

        col()
            .gap_3()
            .track_focus(&self.focus)
            .when(self.editing_game_btn.is_some(), |el| {
                el.capture_key_down(cx.listener(Self::on_key_down))
            })
            .child(content)
            .into_any_element()
    }
}

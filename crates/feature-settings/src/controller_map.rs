//! Settings -> Controller: Interactive controller views for three sub-tabs:
//!
//! 1. **Overview** (`PanelMode::Overview`): connected controller selector strip
//!    with quick vibration test, `Icons` + `Confirm` preferences, direct-manipulation
//!    controller diagram with clickable binding cards and inline remap dock.
//! 2. **In-game remaps** (`PanelMode::Games`): connected controller selector,
//!    global enable switch, named per-controller remap profiles exported via
//!    `SDL_GAMECONTROLLERCONFIG` / `SDL_GAMECONTROLLERCONFIG_FILE`, combined
//!    Steam launch options, and 17-button interactive remap stage.
//! 3. **Test** (`PanelMode::Test`): live 60Hz stick circularity & rest drift,
//!    analog trigger travel gauges, 17-button live monitor, polling rate
//!    (`Hz · ms`), and 2-motor + 5-pattern vibration tester.

mod calibrate;
mod games;
pub(crate) mod overlay_shortcuts;
mod overview;
pub(crate) use overview::CONTROLLER_MAX_WIDTH_REM;
mod profiles;
mod stage;
#[cfg(test)]
mod tests;
pub(crate) mod wizard;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable, Image,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, rems,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, CALIBRATION_ORDER, REBINDABLE};
use irori_bigpicture::gamepad::drawing::{Colours, Part, Shape};
use irori_bigpicture::gamepad::{
    self, ControllerKind, GamepadInput, PadButton, RumbleCommand, RumblePattern,
};
use irori_core::controller_prefs::{ConfirmButton, ControllerPrefs, GlyphStyle};
use irori_ui::art::LruImageCache;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::controllers::{
    ControllerStripSpec, active_controller, connected_controllers, render_controller_strip,
    selected_controller_model,
};
use crate::widgets::CAPSULE_RADIUS;

use self::calibrate::CalibrateState;
use self::overview::HoveredShortcut;
pub(crate) use self::overview::{render_button_badge, render_text_keycap};

/// Serializes background SDL profile file writes and coalesces rapid edits so
/// the GPUI UI thread never performs blocking `std::fs` I/O and concurrent
/// `.tmp` renames cannot race.
static PROFILE_SYNC_GEN: AtomicU64 = AtomicU64::new(0);
static PROFILE_SYNC_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn sync_profile_files_async(prefs: ControllerPrefs, cx: &App) {
    let seq = PROFILE_SYNC_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let paths = irori_core::Paths::get().clone();
    drop(backend(cx).spawn_blocking_erased(Box::new(move || {
        let _guard = PROFILE_SYNC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if PROFILE_SYNC_GEN.load(Ordering::SeqCst) != seq {
            return;
        }
        prefs.sync_profile_files(&paths);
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
        let _guard = PROFILE_SYNC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(err) = prefs.write_profile_file(&profile_id, &path) {
            tracing::warn!(
                profile = %profile_id,
                path = %path.display(),
                error = %err,
                "{context}"
            );
        }
    })));
}

/// Which top-level `Settings -> Controller` sub-tab hosts this panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelMode {
    /// Hardware strip, glyph/confirm preferences, visual diagram, and Irori
    /// navigation tables (`Big Picture` and `Overlay open`).
    Overview,
    /// Dedicated `In-game remaps` sub-tab (`SDL_GAMECONTROLLERCONFIG` profiles).
    Games,
    /// Dedicated `Test` sub-tab (60Hz stick circularity, triggers, polling, rumble).
    Test,
}

/// What a navigation binding names: a rebindable input or the D-pad + left stick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Job {
    Input(GamepadInput),
    Move,
}

/// All parts lit at rest on the `In-game remaps` and `Test` stages.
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

pub(crate) fn guide_label(kind: ControllerKind) -> &'static str {
    match kind {
        ControllerKind::PlayStation4 | ControllerKind::PlayStation5 => "PS",
        ControllerKind::Nintendo => "Home",
        _ => "Guide",
    }
}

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
    let (bg, fg, border) = if active {
        (t.primary, t.primary_foreground, t.primary)
    } else {
        (t.background, t.foreground, t.border)
    };
    let cap = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_xs()
        .font_semibold()
        .child(label);
    if round {
        cap.size_6().rounded(CAPSULE_RADIUS).into_any_element()
    } else {
        cap.h_6()
            .min_w(rems(2.0))
            .px_1p5()
            .rounded(t.radius)
            .into_any_element()
    }
}

/// Short layout family name shown in the controller diagram header and icon badge:
/// always one of `"Xbox"`, `"PlayStation"`, or `"Nintendo"`.
pub(crate) fn layout_family_name(kind: ControllerKind) -> &'static str {
    match Shape::of(kind) {
        Shape::PlayStation => "PlayStation",
        Shape::Nintendo => "Nintendo",
        Shape::Offset => "Xbox",
    }
}

/// Inline profile name editor state for the "In games" tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ProfileNameMode {
    Create { clone_from: Option<String> },
    Rename { profile_id: String },
}

/// Interactive controller panel hosted by `Overview`, `In-game remaps`, and `Test`.
pub(crate) struct ButtonMapPanel {
    pub(super) mode: PanelMode,
    hovered_shortcut: Option<HoveredShortcut>,
    pub(super) hovered_part: Option<Part>,
    pub(super) editing_nav_input: Option<GamepadInput>,
    pub(super) editing_game_btn: Option<PadButton>,
    pub(super) overview_rumble_until: Option<Instant>,
    pub(super) deleting_profile: bool,
    pub(super) profile_name_mode: Option<ProfileNameMode>,
    pub(super) profile_name_input: Entity<InputState>,
    pub(super) steam_bar_open: bool,
    pub(super) has_mangohud_bin: bool,
    pub(super) base_svgs: HashMap<(Shape, Colours), Arc<Image>>,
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
    pub(crate) fn new_overview(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_mode(PanelMode::Overview, window, cx)
    }

    pub(crate) fn new_games(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_mode(PanelMode::Games, window, cx)
    }

    pub(crate) fn new_test(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_mode(PanelMode::Test, window, cx)
    }

    fn new_with_mode(mode: PanelMode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let selected = selected_controller_model(cx);
        let focus = cx.focus_handle();
        let profile_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.controller_map.games.profile_name_placeholder"))
        });
        let mut subscriptions = vec![
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe(&selected, |_, _, cx| cx.notify()),
            cx.on_focus_out(&focus, window, |this, _, _, cx| this.stop_editing(cx)),
            cx.on_focus_lost(window, |this, _, cx| {
                this.stop_editing(cx);
                this.release_calibration_guards();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.stop_editing(cx);
                    this.release_calibration_guards();
                } else if this.mode == PanelMode::Test && this.telemetry_active {
                    this.acquire_calibration_guards(cx);
                }
            }),
            cx.subscribe_in(
                &profile_name_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.commit_profile_name(window, cx);
                    }
                },
            ),
        ];
        if let Some(model) = gamepad::model(cx) {
            subscriptions.push(cx.observe(&model, |this, model, cx| {
                if this.mode == PanelMode::Test && this.telemetry_active {
                    let snap = model.read(cx).telemetry().clone();
                    this.calibrate.absorb(&snap);
                }
                cx.notify();
            }));
        }
        if let Some(nav) = cx.try_global::<irori_ui::nav::NavigatorHandle>() {
            let nav = nav.0.clone();
            subscriptions.push(cx.observe(&nav, |this, _, cx| {
                this.stop_editing(cx);
                this.release_calibration_guards();
            }));
        }
        let cached_hud_env = irori_runtime::hud::hardware_linux::cached_linux_hud_env_effective();
        let has_mangohud_bin = cached_hud_env
            .as_ref()
            .is_some_and(|env| env.mangohud_bin_path.is_some());
        if cached_hud_env.is_none()
            && irori_core::HudBackend::current() == irori_core::HudBackend::MangoHud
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
            for (_, img) in this.base_svgs.drain() {
                irori_ui::art::drop_image_asset_in(img, window_handle, cx);
            }
        })
        .detach();
        Self {
            mode,
            hovered_shortcut: None,
            hovered_part: None,
            editing_nav_input: None,
            editing_game_btn: None,
            overview_rumble_until: None,
            deleting_profile: false,
            profile_name_mode: None,
            profile_name_input,
            steam_bar_open: false,
            has_mangohud_bin,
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

    /// Enable or pause 60Hz telemetry & raw button capture as the `Test` tab
    /// becomes visible or hidden.
    pub(crate) fn set_telemetry_active(&mut self, active: bool, cx: &mut Context<Self>) {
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
            // Suppress Guide / navigation while the user tests all 17 buttons live.
            self.cal_capture = Some(gamepad::capture_buttons_raw(cx, |_, _, _, _| {}));
        }
    }

    fn release_calibration_guards(&mut self) {
        self.telemetry_guard = None;
        self.cal_capture = None;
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
        let handle = window.window_handle();
        let view = cx.entity().downgrade();
        self.capture = Some(gamepad::capture_buttons_raw(cx, move |button, _, _, cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.on_raw_nav_button(button, window, cx);
                });
            });
        }));
        self.focus.focus(window, cx);
        cx.notify();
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
                    .is_some_and(|until| Instant::now() >= until)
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
            .is_some_and(|until| Instant::now() < until)
    }

    pub(super) fn start_editing_game(
        &mut self,
        logical: PadButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_game_btn = Some(logical);
        let handle = window.window_handle();
        let view = cx.entity().downgrade();
        self.capture = Some(gamepad::capture_buttons_raw(cx, move |button, _, _, cx| {
            let _ = handle.update(cx, |_, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.on_raw_game_button(button, cx);
                });
            });
        }));
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn stop_editing(&mut self, cx: &mut Context<Self>) {
        let changed = self.editing_nav_input.take().is_some()
            | self.editing_game_btn.take().is_some()
            | self.capture.take().is_some();
        if changed {
            cx.notify();
        }
    }

    fn on_raw_nav_button(
        &mut self,
        physical: PadButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.editing_nav_input else {
            self.capture = None;
            return;
        };
        if !REBINDABLE.contains(&physical) {
            return;
        }
        let actual = Self::actual_kind(cx);
        self.assign_nav_and_stop(input, physical, actual, window, cx);
    }

    fn on_raw_game_button(&mut self, physical: PadButton, cx: &mut Context<Self>) {
        let Some(logical) = self.editing_game_btn else {
            self.capture = None;
            return;
        };
        self.assign_game_button(logical, physical, cx);
    }

    pub(super) fn assign_game_button(
        &mut self,
        logical: PadButton,
        physical: PadButton,
        cx: &mut Context<Self>,
    ) {
        let prefs = Self::prefs(cx);
        let map = ButtonMap::from_prefs(&prefs);
        let shown = map.display_kind(Self::actual_kind(cx));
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

    /// Physical family of the selected (or primary) connected controller, defaulting to Xbox.
    pub(super) fn actual_kind(cx: &App) -> ControllerKind {
        active_controller(cx)
            .map(|c| c.kind)
            .unwrap_or(ControllerKind::Xbox)
    }

    pub(super) fn save(prefs: ControllerPrefs, cx: &mut App) {
        sync_profile_files_async(prefs.clone(), cx);
        backend(cx).settings.update_app(|s| s.controller = prefs);
    }

    pub(super) fn active_parts(&self) -> Vec<Part> {
        if self.mode != PanelMode::Games {
            return Vec::new();
        }
        if let Some(btn) = self.editing_game_btn {
            return vec![Part::Button(btn)];
        }
        if let Some(part) = self.hovered_part {
            return vec![part];
        }
        Vec::new()
    }

    /// Compact glyph-style picker chip rendered inside the stage header on
    /// `In-game remaps` and `Test`.
    pub(super) fn render_glyph_chip(
        &self,
        prefs: &ControllerPrefs,
        shown: ControllerKind,
    ) -> AnyElement {
        let label: SharedString = if prefs.glyphs == GlyphStyle::Auto {
            t_args(
                "settings.controller_map.overview.automatic_resolved",
                &[("value", layout_family_name(shown))],
            )
        } else {
            glyph_style_label(prefs.glyphs)
        };
        Button::new("controller-glyphs")
            .outline()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .dropdown_caret(true)
            .tooltip(t("settings.controller_map.shown_as"))
            .label(label)
            .dropdown_menu({
                let current = prefs.glyphs;
                move |mut menu, _, _| {
                    for style in [
                        GlyphStyle::Auto,
                        GlyphStyle::Xbox,
                        GlyphStyle::PlayStation,
                        GlyphStyle::Nintendo,
                    ] {
                        menu = menu.item(
                            PopupMenuItem::new(glyph_style_label(style))
                                .checked(style == current)
                                .on_click(move |_, _, cx| {
                                    let mut next = ButtonMapPanel::prefs(cx);
                                    next.glyphs = style;
                                    ButtonMapPanel::save(next, cx);
                                }),
                        );
                    }
                    menu
                }
            })
            .into_any_element()
    }
}

impl Render for ButtonMapPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.mode == PanelMode::Overview {
            return self.render_overview(window, cx);
        }
        let prefs = Self::prefs(cx);
        let map = ButtonMap::from_prefs(&prefs);
        let actual = Self::actual_kind(cx);
        let shown = map.display_kind(actual);
        let live_snap = gamepad::model(cx)
            .map(|m| m.read(cx).telemetry().clone())
            .unwrap_or_default();

        let controllers = connected_controllers(cx);
        let selected_pad = active_controller(cx);
        let game_pad = Self::active_game_pad(shown, cx);

        let games_controller_strip = (self.mode == PanelMode::Games).then(|| {
            let this = cx.entity().downgrade();
            let on_refresh = std::rc::Rc::new(move |cx: &mut App| {
                let _ = this.update(cx, |_, cx| cx.notify());
            });
            render_controller_strip(
                &controllers,
                ControllerStripSpec {
                    id_prefix: "games-controllers",
                    extra_action: None,
                    footer: None,
                },
                Some(on_refresh),
                cx,
            )
        });
        let games_toolbar = (self.mode == PanelMode::Games)
            .then(|| self.render_games_toolbar(&prefs, &game_pad, cx));
        let steam_card = (self.mode == PanelMode::Games
            && prefs.profile_has_remaps(
                prefs.active_game_profile_id(),
                &game_pad.identity().profile_key(),
            ))
        .then(|| self.render_steam_launch_card(&prefs, &game_pad, cx));
        let hero_stage = self.render_hero_stage(
            stage::HeroStageCtx {
                prefs: &prefs,
                pad: &game_pad,
                selected_pad,
                shown,
                live: &live_snap,
            },
            window,
            cx,
        );

        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .track_focus(&self.focus)
            .when(self.editing_game_btn.is_some(), |el| {
                el.capture_key_down(cx.listener(Self::on_key_down))
            })
            .children(games_controller_strip)
            .children(games_toolbar)
            .children(steam_card)
            .child(hero_stage)
            .into_any_element()
    }
}

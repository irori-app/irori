//! Settings -> Controller: Hero clickable controller SVG with three clear modes:
//!
//! 1. **Big Picture** (`Place::Irori`): button bindings for Big Picture & the
//!    in-game overlay (plus Guide chords), with direct-manipulation callouts.
//! 2. **In games** (`Place::Games`): global on/off switch, named per-controller
//!    remap profiles exported via `SDL_GAMECONTROLLERCONFIG` /
//!    `SDL_GAMECONTROLLERCONFIG_FILE`, and combined Steam + MangoHud launch options.
//! 3. **Calibrate & test** (`Place::Calibrate`): live 60Hz stick deadzone rings,
//!    circularity error, resting drift auto-fix, analog trigger fill bars, live
//!    polling rate (Hz / ms), vibration testing, and Linux `evdev` kernel sync.

mod calibrate;
mod games;
mod stage;
#[cfg(test)]
mod tests;
pub(crate) mod wizard;

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable, Image,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, rems,
};
use irori_bigpicture::gamepad::bindings::{self, ButtonMap, CALIBRATION_ORDER};
use irori_bigpicture::gamepad::drawing::{Colours, Part, Shape};
use irori_bigpicture::gamepad::{self, ControllerInfo, ControllerKind, GamepadInput, PadButton};
use irori_core::controller_prefs::{
    ConfirmButton, ControllerPrefs, DEFAULT_GAME_PROFILE_ID, GlyphStyle,
};
use irori_ui::art::LruImageCache;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::controllers::kind_label;

use self::calibrate::CalibrateState;

/// The three controller modes in priority order: Test, In games, and Big Picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Calibrate,
    Games,
    Irori,
}

impl Place {
    pub(crate) const ALL: [Place; 3] = [Place::Calibrate, Place::Games, Place::Irori];

    fn label(self) -> SharedString {
        t(match self {
            Place::Irori => "settings.controller_map.place.irori",
            Place::Games => "settings.controller_map.place.games",
            Place::Calibrate => "settings.controller_map.place.calibrate",
        })
    }
}

/// What a binding names: a job, the D-pad and left stick, or a job with Guide held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Job {
    Input(GamepadInput),
    Move,
    Chord(GamepadInput),
}

/// One binding of the Big Picture tab: the job and the translation key saying what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Entry {
    pub job: Job,
    pub text: &'static str,
}

const fn entry(job: Job, text: &'static str) -> Entry {
    Entry { job, text }
}

/// The bindings of a tab.
pub(crate) fn entries(place: Place) -> &'static [Entry] {
    match place {
        Place::Irori => IRORI_ENTRIES,
        Place::Games | Place::Calibrate => &[],
    }
}

use GamepadInput::{Alt, Back, Confirm, Down, Guide, Menu, NextPage, PrevPage, Search, Up};
use Job::{Chord, Input, Move};

/// Unified binding map for Big Picture & the in-game overlay.
const IRORI_ENTRIES: &[Entry] = &[
    entry(Input(Confirm), "settings.controller_map.screens.confirm"),
    entry(Input(Back), "settings.controller_map.screens.back"),
    entry(Input(Alt), "settings.controller_map.screens.alt"),
    entry(Input(Search), "settings.controller_map.big_picture.search"),
    entry(Input(Menu), "settings.controller_map.screens.menu"),
    entry(Input(PrevPage), "settings.controller_map.screens.prev"),
    entry(Input(NextPage), "settings.controller_map.screens.next"),
    entry(Move, "settings.controller_map.screens.move"),
    entry(Input(Guide), "settings.controller_map.screens.guide"),
    entry(Chord(Alt), "settings.controller_map.guide.clip"),
    entry(Chord(NextPage), "settings.controller_map.guide.screenshot"),
    entry(Chord(Up), "settings.controller_map.guide.volume_up"),
    entry(Chord(Down), "settings.controller_map.guide.volume_down"),
];

pub(super) fn is_rebindable(place: Place, job: Job) -> bool {
    place == Place::Irori && matches!(job, Job::Input(i) if bindings::BINDABLE.contains(&i))
}

/// The parts of the controller a single job uses.
pub(crate) fn parts_for_job(job: Job, map: &ButtonMap, kind: ControllerKind) -> Vec<Part> {
    match job {
        Job::Move => vec![
            Part::Button(PadButton::DPadUp),
            Part::Button(PadButton::DPadDown),
            Part::Button(PadButton::DPadLeft),
            Part::Button(PadButton::DPadRight),
            Part::LeftStick,
        ],
        Job::Input(input) | Job::Chord(input) => map
            .button_for(input, kind)
            .map(Part::Button)
            .into_iter()
            .collect(),
    }
}

/// All parts a tab uses, softly lit on the drawing at rest.
pub(crate) fn lit_parts(place: Place, map: &ButtonMap, kind: ControllerKind) -> Vec<Part> {
    if matches!(place, Place::Games | Place::Calibrate) {
        return CALIBRATION_ORDER
            .iter()
            .copied()
            .map(Part::Button)
            .collect();
    }
    let mut out = Vec::new();
    for e in entries(place) {
        if matches!(e.job, Job::Chord(_)) {
            out.push(Part::Button(PadButton::Guide));
        }
        out.extend(parts_for_job(e.job, map, kind));
    }
    let mut unique = Vec::with_capacity(out.len());
    for part in out {
        if !unique.contains(&part) {
            unique.push(part);
        }
    }
    unique
}

pub(super) fn entry_for_part(
    place: Place,
    part: Part,
    map: &ButtonMap,
    kind: ControllerKind,
) -> Option<Entry> {
    entries(place)
        .iter()
        .copied()
        .find(|e| parts_for_job(e.job, map, kind).contains(&part))
}

pub(super) fn job_title(job: Job) -> SharedString {
    match job {
        Job::Move => t("settings.controller_map.job.move"),
        Job::Input(GamepadInput::Guide) => t("settings.controller_map.job.guide"),
        Job::Input(input) | Job::Chord(input) => job_label(input),
    }
}

pub(super) fn job_label(input: GamepadInput) -> SharedString {
    t(match input {
        GamepadInput::Confirm => "settings.controller_map.job.confirm",
        GamepadInput::Back => "settings.controller_map.job.back",
        GamepadInput::Alt => "settings.controller_map.job.alt",
        GamepadInput::Search => "settings.controller_map.job.search",
        GamepadInput::Menu => "settings.controller_map.job.menu",
        GamepadInput::PrevPage => "settings.controller_map.job.prev",
        GamepadInput::NextPage => "settings.controller_map.job.next",
        GamepadInput::Up => "settings.controller_map.job.volume_up",
        GamepadInput::Down => "settings.controller_map.job.volume_down",
        _ => "settings.controller_map.job.other",
    })
}

fn glyph_style_label(style: GlyphStyle) -> SharedString {
    match style {
        GlyphStyle::Auto => t("settings.controller_map.automatic"),
        GlyphStyle::Xbox => "Xbox".into(),
        GlyphStyle::PlayStation => "PlayStation".into(),
        GlyphStyle::Nintendo => "Nintendo".into(),
    }
}

fn confirm_label(choice: ConfirmButton) -> SharedString {
    t(match choice {
        ConfirmButton::Auto => "settings.controller_map.confirm.auto",
        ConfirmButton::South => "settings.controller_map.confirm.south",
        ConfirmButton::East => "settings.controller_map.confirm.east",
    })
}

pub(super) fn guide_label(kind: ControllerKind) -> &'static str {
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
        cap.size_6().rounded_full().into_any_element()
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
pub(super) fn layout_family_name(kind: ControllerKind) -> &'static str {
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

/// The controller page's Hero interactive button map and live calibration panel.
pub(crate) struct ButtonMapPanel {
    pub(super) place: Place,
    pub(super) hovered_job: Option<Job>,
    pub(super) hovered_game_btn: Option<PadButton>,
    pub(super) hovered_part: Option<Part>,
    pub(super) editing_job: Option<GamepadInput>,
    pub(super) editing_game_btn: Option<PadButton>,
    pub(super) profile_name_mode: Option<ProfileNameMode>,
    pub(super) profile_name_input: Entity<InputState>,
    pub(super) has_mangohud_bin: bool,
    pub(super) base_svgs: HashMap<(Shape, Colours), Arc<Image>>,
    calibrate: CalibrateState,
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
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let focus = cx.focus_handle();
        let profile_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.controller_map.games.profile_name_placeholder"))
        });
        let mut subscriptions = vec![
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.on_focus_out(&focus, window, |this, _, _, cx| this.stop_editing(cx)),
            cx.on_focus_lost(window, |this, _, cx| {
                this.stop_editing(cx);
                this.release_calibration_guards();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.stop_editing(cx);
                    this.release_calibration_guards();
                } else if this.place == Place::Calibrate {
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
                if this.place == Place::Calibrate {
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
        let mut this = Self {
            place: Place::Calibrate,
            hovered_job: None,
            hovered_game_btn: None,
            hovered_part: None,
            editing_job: None,
            editing_game_btn: None,
            profile_name_mode: None,
            profile_name_input,
            has_mangohud_bin,
            base_svgs: HashMap::with_capacity(6),
            calibrate: CalibrateState::default(),
            telemetry_guard: None,
            cal_capture: None,
            focus,
            capture: None,
            images: LruImageCache::new(16, cx),
            _subscriptions: subscriptions,
        };
        this.acquire_calibration_guards(cx);
        this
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

    pub(super) fn set_place(&mut self, place: Place, cx: &mut Context<Self>) {
        if self.place == place {
            return;
        }
        self.place = place;
        self.hovered_job = None;
        self.hovered_game_btn = None;
        self.hovered_part = None;
        self.stop_editing(cx);
        if place == Place::Calibrate {
            self.acquire_calibration_guards(cx);
        } else {
            self.release_calibration_guards();
        }
        cx.notify();
    }

    pub(super) fn set_game_remap_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let mut next = Self::prefs(cx);
        if next.game_remap_enabled != enabled {
            next.game_remap_enabled = enabled;
            Self::save(next, cx);
            cx.notify();
        }
    }

    pub(super) fn select_game_profile(
        &mut self,
        profile_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let mut next = Self::prefs(cx);
        next.active_game_profile = profile_id.filter(|id| id != DEFAULT_GAME_PROFILE_ID);
        Self::save(next, cx);
        self.profile_name_mode = None;
        self.stop_editing(cx);
        cx.notify();
    }

    pub(super) fn open_profile_create(
        &mut self,
        clone_from: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_editing(cx);
        self.profile_name_mode = Some(ProfileNameMode::Create { clone_from });
        self.profile_name_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn open_profile_rename(
        &mut self,
        profile_id: String,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_editing(cx);
        self.profile_name_mode = Some(ProfileNameMode::Rename { profile_id });
        self.profile_name_input.update(cx, |input, cx| {
            input.set_value(current_name, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn cancel_profile_name(&mut self, cx: &mut Context<Self>) {
        if self.profile_name_mode.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn commit_profile_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self.profile_name_mode.take() else {
            return;
        };
        let typed = self.profile_name_input.read(cx).value().trim().to_owned();
        let mut next = Self::prefs(cx);
        match mode {
            ProfileNameMode::Create { clone_from } => {
                let id = next.create_game_profile(&typed, clone_from.as_deref());
                let name = next
                    .game_profile(&id)
                    .map(|p| p.name.clone())
                    .unwrap_or(typed);
                Self::save(next, cx);
                window.push_notification(
                    Notification::success(t_args(
                        "settings.controller_map.games.profile_created_toast",
                        &[("profile", name.as_str())],
                    )),
                    cx,
                );
            }
            ProfileNameMode::Rename { profile_id } => {
                if next.rename_game_profile(&profile_id, &typed) {
                    Self::save(next, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn delete_active_game_profile(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = Self::prefs(cx);
        let active_id = next.active_game_profile_id().to_owned();
        if active_id == DEFAULT_GAME_PROFILE_ID {
            return;
        }
        let name = next
            .game_profile(&active_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| active_id.clone());
        if next.delete_game_profile(&active_id) {
            Self::save(next, cx);
            self.profile_name_mode = None;
            self.stop_editing(cx);
            window.push_notification(
                Notification::info(t_args(
                    "settings.controller_map.games.profile_deleted_toast",
                    &[("profile", name.as_str())],
                )),
                cx,
            );
            cx.notify();
        }
    }

    pub(super) fn active_profile_display_name(prefs: &ControllerPrefs) -> SharedString {
        match prefs.active_game_profile_id() {
            DEFAULT_GAME_PROFILE_ID => t("settings.controller_map.games.profile_default"),
            id => prefs
                .game_profile(id)
                .map(|p| SharedString::from(p.name.clone()))
                .unwrap_or_else(|| t("settings.controller_map.games.profile_default")),
        }
    }

    pub(super) fn active_game_pad(shown: ControllerKind, cx: &App) -> ControllerInfo {
        gamepad::model(cx)
            .and_then(|m| m.read(cx).primary().cloned())
            .or_else(|| gamepad::controllers().into_iter().next())
            .unwrap_or_else(|| ControllerInfo::new(kind_label(shown), shown, None, None))
    }

    pub(super) fn start_editing(
        &mut self,
        job: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_game_btn = None;
        self.editing_job = Some(job);
        let handle = window.window_handle();
        let view = cx.entity().downgrade();
        self.capture = Some(gamepad::capture_buttons(cx, move |button, _, cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.on_physical_button(button, window, cx);
                });
            });
        }));
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn start_editing_game(
        &mut self,
        logical: PadButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_job = None;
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
        if self.editing_job.take().is_some()
            | self.editing_game_btn.take().is_some()
            | self.capture.take().is_some()
        {
            cx.notify();
        }
    }

    fn on_physical_button(
        &mut self,
        button: PadButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(job) = self.editing_job else {
            self.capture = None;
            return;
        };
        if !bindings::REBINDABLE.contains(&button) {
            return;
        }
        self.assign(job, button, window, cx);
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

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if (self.editing_job.is_some() || self.editing_game_btn.is_some())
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

    /// Physical family of the connected controller in hand, defaulting to Xbox.
    pub(super) fn actual_kind(cx: &App) -> ControllerKind {
        gamepad::model(cx)
            .and_then(|m| m.read(cx).controllers().first().map(|c| c.kind))
            .unwrap_or(ControllerKind::Xbox)
    }

    fn save(prefs: ControllerPrefs, cx: &mut App) {
        prefs.sync_profile_files(irori_core::Paths::get());
        backend(cx).settings.update_app(|s| s.controller = prefs);
    }

    pub(super) fn assign(
        &mut self,
        job: GamepadInput,
        button: PadButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefs = Self::prefs(cx);
        match ButtonMap::assigning(&prefs, job, button, Self::actual_kind(cx)) {
            Some(next) => {
                Self::save(next, cx);
                self.stop_editing(cx);
            }
            None => window.push_notification(
                Notification::error(t("settings.controller_map.stranded"))
                    .title(t("settings.controller_map.not_changed")),
                cx,
            ),
        }
        cx.notify();
    }

    pub(super) fn active_parts(&self, map: &ButtonMap, actual: ControllerKind) -> Vec<Part> {
        if self.place == Place::Games {
            if let Some(btn) = self.editing_game_btn {
                return vec![Part::Button(btn)];
            }
            if let Some(btn) = self.hovered_game_btn {
                return vec![Part::Button(btn)];
            }
            if let Some(part) = self.hovered_part {
                return vec![part];
            }
            return Vec::new();
        }
        if self.place == Place::Calibrate {
            return Vec::new();
        }
        if let Some(job) = self.editing_job {
            return parts_for_job(Job::Input(job), map, actual);
        }
        if let Some(job) = self.hovered_job {
            return parts_for_job(job, map, actual);
        }
        if let Some(part) = self.hovered_part {
            if let Some(entry) = entry_for_part(self.place, part, map, actual) {
                return parts_for_job(entry.job, map, actual);
            }
            return vec![part];
        }
        Vec::new()
    }
}

impl Render for ButtonMapPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (border, muted_fg, bg, radius) = {
            let theme = cx.theme();
            (
                theme.border,
                theme.muted_foreground,
                theme.background,
                theme.radius,
            )
        };
        let prefs = Self::prefs(cx);
        let map = ButtonMap::from_prefs(&prefs);
        let actual = Self::actual_kind(cx);
        let shown = map.display_kind(actual);
        let live_snap = gamepad::model(cx)
            .map(|m| m.read(cx).telemetry().clone())
            .unwrap_or_default();

        let glyphs = Button::new("controller-glyphs")
            .outline()
            .small()
            .dropdown_caret(true)
            .label(glyph_style_label(prefs.glyphs))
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
            });

        let confirm = Button::new("controller-confirm")
            .outline()
            .small()
            .dropdown_caret(true)
            .label(confirm_label(prefs.confirm_button))
            .dropdown_menu({
                let current = prefs.confirm_button;
                move |mut menu, _, _| {
                    for choice in [
                        ConfirmButton::Auto,
                        ConfirmButton::South,
                        ConfirmButton::East,
                    ] {
                        menu = menu.item(
                            PopupMenuItem::new(confirm_label(choice))
                                .checked(choice == current)
                                .on_click(move |_, _, cx| {
                                    let mut next = ButtonMapPanel::prefs(cx);
                                    next.confirm_button = choice;
                                    ButtonMapPanel::save(next, cx);
                                }),
                        );
                    }
                    menu
                }
            });

        let glyph_auto = (prefs.glyphs == GlyphStyle::Auto).then(|| {
            t_args(
                "settings.controller_map.resolved_using",
                &[("value", layout_family_name(shown))],
            )
        });
        let confirm_auto = (prefs.confirm_button == ConfirmButton::Auto).then(|| {
            let btn = map
                .button_for(GamepadInput::Confirm, actual)
                .map_or("?", |b| shown.button_label(b));
            t_args("settings.controller_map.resolved_using", &[("value", btn)])
        });

        let labeled_choice =
            |label: SharedString, resolved: Option<SharedString>, control: AnyElement| {
                v_flex()
                    .gap_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(muted_fg)
                                    .child(label),
                            )
                            .when_some(resolved, |row, text| {
                                row.child(Tag::secondary().xsmall().outline().child(text))
                            }),
                    )
                    .child(control)
            };

        let primary_pad = gamepad::model(cx)
            .and_then(|m| m.read(cx).primary().cloned())
            .or_else(|| gamepad::controllers().into_iter().next());
        let game_pad = Self::active_game_pad(shown, cx);
        let is_calibrated = map.has_calibration(&game_pad.identity());
        let clear_calibration = (self.place == Place::Irori && is_calibrated).then(|| {
            let pad = game_pad.clone();
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Tag::primary()
                        .xsmall()
                        .outline()
                        .child(t("settings.controller_map.calibrated")),
                )
                .child(
                    Button::new("controller-clear-calibration")
                        .outline()
                        .small()
                        .icon(IconName::RotateCcw)
                        .label(t("settings.controller_map.clear_calibration"))
                        .on_click(move |_, window, cx| {
                            let next = ButtonMap::clearing_calibration(
                                &ButtonMapPanel::prefs(cx),
                                &pad.identity(),
                            );
                            ButtonMapPanel::save(next, cx);
                            window.push_notification(
                                Notification::info(t_args(
                                    "settings.controller_map.wizard.cleared_toast",
                                    &[("controller", pad.name.as_str())],
                                )),
                                cx,
                            );
                        }),
                )
        });

        let tabs = Place::ALL.into_iter().enumerate().fold(
            h_flex()
                .gap_1()
                .flex_wrap()
                .p_1()
                .rounded(radius)
                .bg(bg.opacity(0.5))
                .border_1()
                .border_color(border),
            |row, (ix, place)| {
                row.child(
                    Button::new(("controller-place", ix))
                        .xsmall()
                        .ghost()
                        .selected(self.place == place)
                        .label(place.label())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_place(place, cx);
                        })),
                )
            },
        );

        let rebound = !prefs.buttons.is_empty();
        let top_bar = h_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .flex_wrap()
            .items_end()
            .justify_between()
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .items_end()
                    .child(tabs)
                    .child(labeled_choice(
                        t("settings.controller_map.shown_as"),
                        glyph_auto,
                        glyphs.into_any_element(),
                    ))
                    .when(self.place == Place::Irori, |row| {
                        row.child(labeled_choice(
                            t("settings.controller_map.confirm_with"),
                            confirm_auto,
                            confirm.into_any_element(),
                        ))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .children(clear_calibration)
                    .when(self.place == Place::Irori && rebound, |row| {
                        row.child(
                            Tag::primary()
                                .xsmall()
                                .outline()
                                .child(t("settings.controller_map.custom")),
                        )
                        .child(
                            Button::new("controller-reset")
                                .outline()
                                .small()
                                .icon(IconName::RotateCcw)
                                .label(t("settings.controller_map.reset"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let next = ButtonMap::reset(&ButtonMapPanel::prefs(cx));
                                    ButtonMapPanel::save(next, cx);
                                    this.stop_editing(cx);
                                })),
                        )
                    }),
            );

        let steam_card = (self.place == Place::Games)
            .then(|| self.render_steam_launch_card(&prefs, &game_pad, cx));
        let games_toolbar =
            (self.place == Place::Games).then(|| self.render_games_toolbar(&prefs, &game_pad, cx));
        let hero_stage = self.render_hero_stage(
            stage::HeroStageCtx {
                prefs: &prefs,
                map: &map,
                pad: &game_pad,
                primary_pad,
                actual,
                shown,
                live: &live_snap,
            },
            cx,
        );

        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::PrevTab, _, cx| {
                    let idx = Place::ALL
                        .iter()
                        .position(|&p| p == this.place)
                        .unwrap_or(0);
                    let prev = (idx + Place::ALL.len() - 1) % Place::ALL.len();
                    this.set_place(Place::ALL[prev], cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::NextTab, _, cx| {
                    let idx = Place::ALL
                        .iter()
                        .position(|&p| p == this.place)
                        .unwrap_or(0);
                    let next = (idx + 1) % Place::ALL.len();
                    this.set_place(Place::ALL[next], cx);
                }),
            )
            .when(
                self.editing_job.is_some() || self.editing_game_btn.is_some(),
                |el| el.capture_key_down(cx.listener(Self::on_key_down)),
            )
            .child(top_bar)
            .children(steam_card)
            .children(games_toolbar)
            .child(hero_stage)
    }
}

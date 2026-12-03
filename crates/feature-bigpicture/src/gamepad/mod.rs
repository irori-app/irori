//! Controller input for the whole application.
//!
//! A dedicated thread reads controllers through gilrs (SDL mappings for Xbox,
//! PlayStation including DualSense, Switch Pro and Steam Deck / Steam Input
//! pads), normalizes buttons and sticks into [`GamepadInput`]s with
//! repeat timing from the settings, and sends them over a channel to a GPUI
//! task. That task routes each input to the focused element of the active
//! window:
//!
//! 1. If the focused element (or an ancestor) handles the matching action
//!    from this module ([`Up`], [`Confirm`], …), the action is dispatched.
//!    Gamepad-first views such as Big Picture handle these directly.
//! 2. Otherwise the input is translated for ordinary screens: directions
//!    send arrow keys (so lists, menus and grids navigate as with a
//!    keyboard) and fall back to moving focus to the previous/next Tab stop;
//!    Confirm presses Enter (activating the focused control), Back presses
//!    Escape and falls back to navigating back, Alt sends Ctrl+Enter (play),
//!    Menu opens the command palette (Ctrl+K) and the shoulders page (Page
//!    Up and Down), else move to the previous/next Tab stop like Shift+Tab
//!    and Tab. A list or grid leaves an arrow at its edge unhandled, so the
//!    directions move on to the controls around it; the shoulders get out of
//!    one that keeps every arrow. Every screen is reachable through Menu
//!    (the palette lists them all) and left with Back. The keys typed this
//!    way count as keyboard input, so focus rings show.
//! 3. Guide toggles Big Picture from anywhere. With the in-game overlay on
//!    (`iroriOverlay`), Guide while a game Irori started runs opens the
//!    overlay instead, and every input goes to it while it is open.
//! 4. Guide + X (Square on PlayStation) saves a clip of the replay buffer,
//!    also while a game has the window. With the overlay on, Guide + RB takes
//!    a screenshot and Guide + Up/Down change the system's volume.
//! 5. A routed input hides the mouse pointer until the mouse moves
//!    (`iroriController.hidePointer`, [`pointer`]).
//!
//! Holding Start (or Select, `iroriUi.bigPictureHoldButton`) for
//! `iroriUi.bigPictureHoldMs` (a second unless changed) opens Big Picture
//! from anywhere in Irori's window while no game runs; a hint shows how long
//! is left ([`HoldHintView`]). That button's usual input (the palette) then
//! comes when it is let go, unless Big Picture opened.
//!
//! With `iroriUi.bigPictureOnController` on, a controller connecting while
//! Irori runs, or one there when it starts, brings Irori to the front in Big
//! Picture unless a game is running ([`ConnectWatch`] tells new controllers
//! from those a system hid while Irori was in the background).
//!
//! Input is ignored while `disable_controller` is set. When Irori is not the
//! active window only Guide is honoured, and only while no game is running:
//! it brings Irori to the front in Big Picture instead of acting on input
//! meant for a game (with the overlay on, it opens the overlay while a game
//! runs, whichever window is active). Guide acts on a short press, so
//! holding it to switch a controller off does nothing. A Guide whose release
//! never came (another program took it) is let go after a while, when
//! controllers come or go and when Irori's window gains or loses the focus,
//! so later presses are not taken for chords.
//!
//! Steam Input must not make a press count twice: controllers Steam lists in
//! `SDL_GAMECONTROLLER_IGNORE_DEVICES` (it drives them through a virtual
//! controller) are not read, and an arrow, Enter or Escape key press that
//! echoes a controller press just handled (Steam's desktop layout types
//! them) is dropped, as is a controller press echoing such a key.

// Only the Linux grab reads raw events; the tests run everywhere.
pub mod bindings;
mod capture;
pub mod drawing;
#[cfg(any(target_os = "linux", test))]
mod evdev;
pub(crate) mod grab;
mod hint;
mod input;
pub(crate) mod pointer;
mod reader;
pub mod telemetry;
#[cfg(windows)]
mod xinput;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use futures::StreamExt as _;
use gpui_kit::{
    Action, AnyWindowHandle, App, AppContext as _, Entity, Global, KeyUpEvent, Keystroke,
    PlatformInput, Window, actions,
};
use irori_ui::Route;
use irori_ui::i18n::{t, t_args};
use irori_ui::nav::{self, navigator};
use parking_lot::RwLock;

pub use capture::{ButtonCapture, capture_buttons, capture_buttons_raw, is_capturing};
pub use hint::HoldHintView;
pub use input::{
    Chord, Chords, ConnectWatch, ControllerKind, Deduper, EchoFilter, GamepadInput, GuideTap,
    HoldRelease, HoldTimer, InputSource, PadButton, PadIdentity, Repeater, SteamIgnoreList,
    StickAxis, hold_button, is_ignored_device, keyboard_equivalent, map_button,
};
use reader::{HoldEvent, Message, SharedConfig};
pub use telemetry::{LivePadSnapshot, RumbleCommand, RumblePattern, TelemetryGuard};

actions!(
    irori_gamepad,
    [
        /// Move up (D-pad, left stick, or the Up arrow in Big Picture).
        Up,
        /// Move down.
        Down,
        /// Move left.
        Left,
        /// Move right.
        Right,
        /// Activate the focused item (A / Cross).
        Confirm,
        /// Close the topmost layer or go back (B / Circle).
        Back,
        /// Secondary action of the focused item, e.g. play directly (X / Square).
        Alt,
        /// Open library search (Y / Triangle) or type Space in the OSK.
        Search,
        /// Open the context or quick menu (Start / Options / +).
        Menu,
        /// Previous page (LB / L1).
        PrevPage,
        /// Next page (RB / R1).
        NextPage,
        /// Guide / PS / Home button.
        Guide
    ]
);

/// Charge state of a controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Battery {
    #[default]
    Unknown,
    Wired,
    /// Running on battery, level in percent.
    Discharging(u8),
    /// Charging, level in percent.
    Charging(u8),
    Full,
}

impl Battery {
    /// Short translated text such as "80%" or "Charging 40%"; `None` when
    /// unknown or wired.
    pub fn label(self) -> Option<String> {
        crate::register_catalogs();
        let text = match self {
            Battery::Discharging(level) => t_args(
                "bigpicture.battery.level",
                &[("level", level.to_string().as_str())],
            ),
            Battery::Charging(level) => t_args(
                "bigpicture.battery.charging",
                &[("level", level.to_string().as_str())],
            ),
            Battery::Full => t("bigpicture.battery.full"),
            Battery::Unknown | Battery::Wired => return None,
        };
        Some(text.to_string())
    }

    /// Whether the level is low enough to warn about.
    pub fn is_low(self) -> bool {
        matches!(self, Battery::Discharging(level) if level <= 20)
    }
}

/// How a connected controller reaches the machine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ConnectionKind {
    #[default]
    Unknown,
    Bluetooth,
    Wireless24GHz,
    Wired,
}

/// A connected controller.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ControllerInfo {
    /// Device name as reported by the driver or SDL mapping.
    pub name: String,
    pub kind: ControllerKind,
    pub battery: Battery,
    /// Detected transport: Bluetooth, 2.4 GHz dongle, USB cable, or unknown.
    pub connection: ConnectionKind,
    /// Whether the controller reports force-feedback (rumble) support.
    pub rumble_supported: bool,
    /// USB ids, when the system reports them.
    pub vendor: Option<u16>,
    pub product: Option<u16>,
    /// 32-character lowercase hex SDL GUID reported by `gilrs`, when available.
    pub sdl_guid: Option<String>,
    /// Its Bluetooth address when it is connected over Bluetooth and the
    /// system lets Irori turn it off (`irori_services::bluetooth`).
    pub bluetooth: Option<String>,
}

impl ControllerInfo {
    /// Construct a controller descriptor (useful for calibration fallbacks and tests).
    pub fn new(
        name: impl Into<String>,
        kind: ControllerKind,
        vendor: Option<u16>,
        product: Option<u16>,
    ) -> Self {
        Self {
            name: name.into(),
            kind,
            battery: Battery::Unknown,
            connection: ConnectionKind::Unknown,
            rumble_supported: false,
            vendor,
            product,
            sdl_guid: None,
            bluetooth: None,
        }
    }

    /// Who this controller is, to tell a new one from one already there.
    pub fn identity(&self) -> PadIdentity {
        PadIdentity {
            vendor: self.vendor,
            product: self.product,
            name: self.name.clone(),
        }
    }

    /// Build the SDL descriptor used to export `SDL_GAMECONTROLLERCONFIG` for this pad.
    pub fn sdl_profile(&self) -> irori_core::controller_prefs::SdlControllerProfile {
        let family_hint = match self.kind {
            ControllerKind::PlayStation4 | ControllerKind::PlayStation5 => "playstation",
            ControllerKind::Nintendo => "nintendo",
            _ => "xbox",
        };
        let guid = self
            .sdl_guid
            .clone()
            .filter(|g| g.len() == 32)
            .or_else(|| {
                let (v, p) = (self.vendor?, self.product?);
                Some(irori_core::controller_prefs::fallback_usb_guid(v, p))
            })
            .unwrap_or_else(|| match self.kind {
                ControllerKind::PlayStation5 => "030000004c050000e60c000011810000".to_owned(),
                ControllerKind::PlayStation4 => "030000004c050000c405000011810000".to_owned(),
                ControllerKind::Nintendo => "030000007e0500000920000011810000".to_owned(),
                _ => "030000005e040000120b00000b050000".to_owned(),
            });
        let base_mapping =
            irori_core::controller_prefs::default_sdl_base_mapping(family_hint, Some(&guid))
                .to_owned();
        irori_core::controller_prefs::SdlControllerProfile {
            guid,
            name: self.name.clone(),
            base_mapping,
        }
    }
}

static CONNECTED: RwLock<Vec<ControllerInfo>> = RwLock::new(Vec::new());

pub(crate) fn set_connected(list: Vec<ControllerInfo>) {
    *CONNECTED.write() = list;
}

/// Names of the connected controllers, for the settings page. Empty until
/// [`install`] ran and a controller is plugged in.
pub fn connected_controllers() -> Vec<String> {
    CONNECTED.read().iter().map(|c| c.name.clone()).collect()
}

/// Details of the connected controllers.
pub fn controllers() -> Vec<ControllerInfo> {
    CONNECTED.read().clone()
}

/// Observable controller state: connected devices and the family of the
/// controller used last (for button glyphs). Owned by the gamepad global.
#[derive(Default)]
pub struct GamepadModel {
    controllers: Vec<ControllerInfo>,
    last_kind: Option<ControllerKind>,
    hold: Option<HoldHint>,
    telemetry: LivePadSnapshot,
}

/// A button being held to open Big Picture: since when, and for how long
/// it must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldHint {
    pub since: Instant,
    pub duration: std::time::Duration,
}

impl GamepadModel {
    pub fn controllers(&self) -> &[ControllerInfo] {
        &self.controllers
    }

    /// Whether any controller is connected.
    pub fn is_connected(&self) -> bool {
        !self.controllers.is_empty()
    }

    /// Family of the controller used most recently, else of the first
    /// connected one; `None` without controllers.
    pub fn active_kind(&self) -> Option<ControllerKind> {
        if self.controllers.is_empty() {
            return None;
        }
        let kind = self
            .last_kind
            .or_else(|| self.controllers.first().map(|c| c.kind))?;
        Some(bindings::current().display_kind(kind))
    }

    /// The hold under way that opens Big Picture, for its hint.
    pub fn hold(&self) -> Option<HoldHint> {
        self.hold
    }

    /// Latest live stick, trigger, button, and polling-rate snapshot (updated
    /// while a [`TelemetryGuard`] is held).
    pub fn telemetry(&self) -> &LivePadSnapshot {
        &self.telemetry
    }

    /// The controller to show in status indicators.
    pub fn primary(&self) -> Option<&ControllerInfo> {
        let kind = self.active_kind()?;
        self.controllers
            .iter()
            .find(|c| c.kind == kind)
            .or_else(|| self.controllers.first())
    }
}

struct GamepadGlobal {
    model: Entity<GamepadModel>,
    shared: Arc<SharedConfig>,
    /// The reader's channel, for the thread that reads the controllers
    /// while the overlay holds them.
    tx: futures::channel::mpsc::UnboundedSender<Message>,
}

impl Global for GamepadGlobal {}

/// The controller model, if [`install`] ran.
pub fn model(cx: &App) -> Option<Entity<GamepadModel>> {
    cx.try_global::<GamepadGlobal>().map(|g| g.model.clone())
}

/// Enable live 60Hz stick, trigger, button, and polling-rate telemetry until
/// the returned [`TelemetryGuard`] is dropped.
pub fn start_telemetry(cx: &App) -> Option<TelemetryGuard> {
    cx.try_global::<GamepadGlobal>()
        .map(|g| g.shared.telemetry.acquire())
}

/// Trigger a non-blocking one-shot vibration pulse on the active controller.
pub fn trigger_rumble(cmd: RumbleCommand, cx: &App) {
    if let Some(global) = cx.try_global::<GamepadGlobal>() {
        global.shared.telemetry.queue_rumble(cmd);
    }
}

/// Clear accumulated high-rate stick circularity peaks in the reader thread.
/// Returns the new monotonic reset epoch so the UI can ignore any stale
/// in-flight snapshots from before the reset.
pub fn reset_telemetry(cx: &App) -> u64 {
    cx.try_global::<GamepadGlobal>()
        .map_or(0, |g| g.shared.telemetry.request_reset())
}

/// Start controller support: the reader thread and the GPUI task that routes
/// its inputs. Call once after `irori_ui::init`; later calls do nothing.
/// Follows `disable_controller`, `gamepad_initial_repeat_delay` and
/// `gamepad_repeat_delay` live.
pub fn install(cx: &mut App) {
    if cx.has_global::<GamepadGlobal>() {
        return;
    }
    let settings = cx
        .try_global::<irori_ui::Models>()
        .map(|m| m.settings.clone());
    let capture_flag = capture::state(cx).active_flag();
    let shared = {
        let (initial, repeat, overlay) = settings
            .as_ref()
            .map(|s| {
                let app = &s.read(cx).app;
                (
                    app.gamepad_initial_repeat_delay,
                    app.gamepad_repeat_delay,
                    overlay_shortcuts(app),
                )
            })
            .unwrap_or((300, 50, Chords::default()));
        let shared = SharedConfig::new(false, initial, repeat, overlay, capture_flag);
        if let Some(settings) = &settings {
            shared.set_hold(&settings.read(cx).app.ui);
        }
        Arc::new(shared)
    };
    if let Some(nav) = cx.try_global::<irori_ui::nav::NavigatorHandle>() {
        let nav = nav.0.clone();
        let shared = shared.clone();
        let showing = |nav: &irori_ui::nav::Navigator| nav.current() == &Route::BigPicture;
        shared
            .big_picture
            .store(showing(nav.read(cx)), Ordering::Relaxed);
        cx.observe(&nav, move |nav, cx| {
            shared
                .big_picture
                .store(showing(nav.read(cx)), Ordering::Relaxed);
        })
        .detach();
    }
    let model = cx.new(|_| GamepadModel::default());
    if let Some(settings) = &settings {
        bindings::set(bindings::ButtonMap::from_prefs(
            &settings.read(cx).app.controller,
        ));
    }
    if let Some(settings) = settings {
        let shared = shared.clone();
        let model = model.clone();
        cx.observe(&settings, move |settings, cx| {
            let app = &settings.read(cx).app;
            // Hints redraw with the buttons' new jobs.
            if bindings::set(bindings::ButtonMap::from_prefs(&app.controller)) {
                model.update(cx, |_, cx| cx.notify());
            }
            let app = &settings.read(cx).app;
            shared.set_hold(&app.ui);
            shared
                .initial_ms
                .store(app.gamepad_initial_repeat_delay, Ordering::Relaxed);
            shared
                .repeat_ms
                .store(app.gamepad_repeat_delay, Ordering::Relaxed);
            shared.set_chords(overlay_shortcuts(app));
        })
        .detach();
    }

    pointer::install(cx);
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    cx.set_global(GamepadGlobal {
        model: model.clone(),
        shared: shared.clone(),
        tx: tx.clone(),
    });

    #[cfg(windows)]
    watch_back_start(tx.clone(), cx);
    let thread_shared = shared.clone();
    if let Err(e) = std::thread::Builder::new()
        .name("irori-gamepad".into())
        .spawn(move || reader::run(thread_shared, tx))
    {
        tracing::warn!("starting the controller reader: {e}");
        return;
    }
    let echoes = Rc::new(RefCell::new(EchoFilter::default()));
    {
        let echoes = echoes.clone();
        cx.intercept_keystrokes(move |event, _, cx| {
            let keystroke = &event.keystroke;
            if SYNTHESIZING.get() || keystroke.key.eq_ignore_ascii_case("f24") {
                return;
            }
            set_last_input_source(InputSource::Keyboard);
            if keystroke.modifiers.modified() {
                return;
            }
            if let Some(input) = keyboard_equivalent(&keystroke.key)
                && !echoes
                    .borrow_mut()
                    .accept(InputSource::Keyboard, input, Instant::now())
            {
                cx.stop_propagation();
            }
        })
        .detach();
    }
    let watch = RefCell::new(ConnectWatch::default());
    cx.spawn(async move |cx| {
        while let Some(message) = rx.next().await {
            let disabled = shared.disabled.load(Ordering::Relaxed);
            cx.update(|cx| on_message(message, disabled, &watch, &model, &echoes, cx));
        }
    })
    .detach();
}

/// Whether Back + Start should be read now (see `xinput`): the overlay and
/// the chord are on, this system needs the chord, and a game runs.
// Only Windows reads the chord; the rule is tested everywhere.
#[cfg_attr(not(windows), allow(dead_code))]
fn back_start_wanted(prefs: &irori_core::settings::OverlayPrefs, game_running: bool) -> bool {
    let support = crate::overlay::support::Support::current();
    support.available && support.back_start && prefs.enabled && prefs.back_start && game_running
}

/// Read Back + Start through XInput while it is wanted.
#[cfg(windows)]
fn watch_back_start(tx: futures::channel::mpsc::UnboundedSender<Message>, cx: &mut App) {
    let Some(models) = cx.try_global::<irori_ui::Models>() else {
        return;
    };
    let (statuses, settings) = (models.statuses.clone(), models.settings.clone());
    let wanted = Arc::new(xinput::Wanted::default());
    xinput::start(wanted.clone(), tx);
    let update = {
        let wanted = wanted.clone();
        move |cx: &mut App| {
            let prefs = crate::overlay::prefs(cx);
            wanted.set(back_start_wanted(&prefs, game_running(cx)));
        }
    };
    update(cx);
    let again = update.clone();
    cx.observe(&statuses, move |_, cx| again(cx)).detach();
    cx.observe(&settings, move |_, cx| update(cx)).detach();
}

/// One of Irori's windows gained or lost the focus: the reader lets go of a
/// held Guide, whose release another program may have taken.
fn focus_changed(cx: &App) {
    if let Some(global) = cx.try_global::<GamepadGlobal>() {
        global.shared.focus_changes.fetch_add(1, Ordering::Relaxed);
    }
}

/// The overlay's controller shortcuts that are on.
fn overlay_shortcuts(app: &irori_core::settings::AppSettings) -> Chords {
    Chords::from_prefs(
        &app.overlay,
        crate::overlay::support::Support::current().available,
    )
}

/// Hold the controllers from the game while the overlay is open (see
/// `grab`); `None` when there is nothing to hold or this system can't.
pub(crate) fn start_grab(cx: &App) -> Option<grab::Grab> {
    let global = cx.try_global::<GamepadGlobal>()?;
    let devices = global.shared.devices.lock().clone();
    grab::Grab::start(devices, global.shared.clone(), global.tx.clone())
}

/// Whether a controller connecting opens Big Picture: when the user asked
/// for that and Irori isn't `busy` (see [`open_for_controller`]).
fn opens_big_picture(enabled: bool, connected: bool, busy: bool) -> bool {
    enabled && connected && !busy
}

/// Bring Irori to the front in Big Picture for a controller that just
/// connected (see [`ConnectWatch`]), when the user asked for that. Not while
/// a game runs, Big Picture or the welcome flow shows, or Irori sits in the
/// tray without a window.
fn open_for_controller(cx: &mut App) {
    let enabled = cx
        .try_global::<irori_ui::Models>()
        .is_some_and(|m| m.settings.read(cx).app.ui.big_picture_on_controller);
    let busy = game_running(cx)
        || cx.windows().is_empty()
        || !cx.has_global::<irori_ui::nav::NavigatorHandle>()
        || matches!(
            navigator(cx).read(cx).current(),
            Route::BigPicture | Route::Onboarding
        );
    if !opens_big_picture(enabled, true, busy) {
        return;
    }
    if let Some(handle) = cx.windows().into_iter().next() {
        activate_window_handle(handle, cx);
    }
    nav::navigate(Route::BigPicture, cx);
}

thread_local! {
    /// Set while Irori types a key itself for a controller input, so the
    /// echo filter lets it through.
    static SYNTHESIZING: Cell<bool> = const { Cell::new(false) };
    /// Source of the most recent user input (controller vs physical keyboard
    /// or mouse). Persists across GPUI's deferred action queue so handlers
    /// running after `route_in_window` returns still see `Controller`.
    static LAST_INPUT_SOURCE: Cell<InputSource> = const { Cell::new(InputSource::Keyboard) };
}

/// Source of the most recent navigation input.
pub fn last_input_source() -> InputSource {
    LAST_INPUT_SOURCE.get()
}

/// Record whether the latest user input came from a controller or keyboard/mouse.
pub fn set_last_input_source(source: InputSource) {
    LAST_INPUT_SOURCE.set(source);
}

/// Whether Irori is currently synthesizing a keystroke on behalf of a controller.
pub fn is_synthesizing() -> bool {
    SYNTHESIZING.get()
}

fn hint_family(kind: ControllerKind) -> irori_ui::controller_hint::HintFamily {
    match kind {
        ControllerKind::PlayStation4 | ControllerKind::PlayStation5 => {
            irori_ui::controller_hint::HintFamily::PlayStation
        }
        ControllerKind::Nintendo => irori_ui::controller_hint::HintFamily::Nintendo,
        _ => irori_ui::controller_hint::HintFamily::Xbox,
    }
}

fn on_message(
    message: Message,
    disabled: bool,
    watch: &RefCell<ConnectWatch>,
    model: &Entity<GamepadModel>,
    echoes: &RefCell<EchoFilter>,
    cx: &mut App,
) {
    match message {
        Message::Controllers(list) => {
            let pads: Vec<PadIdentity> = list.iter().map(ControllerInfo::identity).collect();
            let active = cx.active_window().is_some();
            let connected = watch.borrow_mut().update(&pads, active, Instant::now());
            if list.is_empty() {
                irori_ui::controller_hint::clear(cx);
            }
            model.update(cx, |m, cx| {
                if list.is_empty() {
                    m.last_kind = None;
                }
                m.controllers = list;
                cx.notify();
            });
            if connected && !disabled {
                open_for_controller(cx);
            }
        }
        Message::RawButton {
            button,
            kind,
            identity,
        } => {
            if let Some(mapped) = bindings::input(button, kind) {
                echoes
                    .borrow_mut()
                    .accept(InputSource::Controller, mapped, Instant::now());
            }
            model.update(cx, |m, cx| {
                if m.last_kind != Some(kind) {
                    m.last_kind = Some(kind);
                    cx.notify();
                }
            });
            capture::deliver(button, kind, identity, cx);
        }
        Message::Chord(chord) => {
            if !capture::is_capturing(cx) {
                on_chord(chord, cx);
            }
        }
        Message::BackStart if !disabled => {
            if capture::is_capturing(cx) {
                return;
            }
            if crate::overlay::is_open(cx) {
                crate::overlay::close(cx);
            } else if crate::overlay::wanted(cx) {
                crate::overlay::open(cx);
            }
        }
        Message::BackStart => {}
        Message::Telemetry => {
            if let Some(global) = cx.try_global::<GamepadGlobal>() {
                let snap = global.shared.telemetry.latest();
                model.update(cx, |m, cx| {
                    m.telemetry = snap;
                    cx.notify();
                });
            }
        }
        Message::Hold(event) => {
            if capture::is_capturing(cx) {
                model.update(cx, |m, cx| {
                    if m.hold.take().is_some() {
                        cx.notify();
                    }
                });
                return;
            }
            on_hold(event, disabled, model, cx);
        }
        Message::Input { input, kind } => {
            if disabled
                || capture::is_capturing(cx)
                || !echoes
                    .borrow_mut()
                    .accept(InputSource::Controller, input, Instant::now())
            {
                return;
            }
            let shown = bindings::current().display_kind(kind);
            irori_ui::controller_hint::set_active(hint_family(shown), cx);
            model.update(cx, |m, cx| {
                if m.last_kind != Some(kind) {
                    m.last_kind = Some(kind);
                    cx.notify();
                }
            });
            if crate::overlay::input(input, cx) {
                return;
            }
            if input == GamepadInput::Guide && crate::overlay::wanted(cx) {
                crate::overlay::open(cx);
                return;
            }
            dispatch_input(input, cx);
        }
    }
}

/// Holding the button that opens Big Picture (see the module docs). It
/// counts only while Irori's window is active, outside Big Picture and with
/// no game running, as a press of Start in another program or a game is
/// none of Irori's business.
fn on_hold(event: HoldEvent, disabled: bool, model: &Entity<GamepadModel>, cx: &mut App) {
    let applies = !disabled
        && !game_running(cx)
        && cx.active_window().is_some()
        && cx.has_global::<irori_ui::nav::NavigatorHandle>()
        && navigator(cx).read(cx).current() != &Route::BigPicture;
    let hint = match event {
        HoldEvent::Started(duration) if applies => Some(HoldHint {
            since: Instant::now(),
            duration,
        }),
        _ => None,
    };
    model.update(cx, |m, cx| {
        if m.hold != hint {
            m.hold = hint;
            cx.notify();
        }
    });
    if event == HoldEvent::Completed && applies {
        nav::navigate(Route::BigPicture, cx);
    }
}

/// A button pressed with Guide held (see the module docs).
fn on_chord(chord: Chord, cx: &mut App) {
    let backend = irori_ui::backend(cx);
    match chord {
        Chord::Clip => {
            if backend.replay().is_some() || game_running(cx) {
                backend.save_clip();
            }
        }
        Chord::Screenshot => {
            let game = cx
                .try_global::<irori_ui::Models>()
                .and_then(|m| m.statuses.read(cx).playing().next().cloned());
            backend.take_screenshot(game);
        }
        Chord::MarkMoment => {
            let game = cx
                .try_global::<irori_ui::Models>()
                .and_then(|m| m.statuses.read(cx).playing().next().cloned());
            if let Some(game) = game {
                crate::overlay::mark_moment(game, false, cx);
            }
        }
        Chord::VolumeUp | Chord::VolumeDown => {
            let prefs = crate::overlay::prefs(cx);
            let step = match chord {
                Chord::VolumeUp => prefs.volume_step(),
                _ => -prefs.volume_step(),
            };
            // The open overlay shows the volume itself.
            if !prefs.level_notice || crate::overlay::is_open(cx) {
                backend.step_system_volume(step);
                return;
            }
            let task = irori_ui::state::run_infallible(cx, async move {
                backend.change_system_volume(step).await
            });
            cx.spawn(async move |cx| {
                if let Some(Some(volume)) = task.await {
                    cx.update(|cx| crate::overlay::level::show(volume, cx));
                }
            })
            .detach();
        }
    }
}

/// The action dispatched for an input when the focused element handles it.
pub fn action_for(input: GamepadInput) -> Box<dyn Action> {
    match input {
        GamepadInput::Up => Box::new(Up),
        GamepadInput::Down => Box::new(Down),
        GamepadInput::Left => Box::new(Left),
        GamepadInput::Right => Box::new(Right),
        GamepadInput::Confirm => Box::new(Confirm),
        GamepadInput::Back => Box::new(Back),
        GamepadInput::Alt => Box::new(Alt),
        GamepadInput::Search => Box::new(Search),
        GamepadInput::Menu => Box::new(Menu),
        GamepadInput::PrevPage => Box::new(PrevPage),
        GamepadInput::NextPage => Box::new(NextPage),
        GamepadInput::Guide => Box::new(Guide),
    }
}

fn game_running(cx: &App) -> bool {
    cx.try_global::<irori_ui::Models>()
        .is_some_and(|m| m.statuses.read(cx).playing().next().is_some())
}

/// Whether controller input hides the mouse pointer
/// (`iroriController.hidePointer`).
fn hides_pointer(cx: &App) -> bool {
    cx.try_global::<irori_ui::Models>()
        .is_none_or(|m| m.settings.read(cx).app.controller.hide_pointer)
}

fn activate_window_handle(handle: AnyWindowHandle, cx: &mut App) {
    let _ = handle.update(cx, |_, window, cx| {
        window.activate_window();
        irori_ui::state::run_infallible(cx, irori_services::power::activate_window()).detach();
    });
}

fn active_window(cx: &mut App) -> Option<AnyWindowHandle> {
    if let Some(window) = cx.active_window() {
        return Some(window);
    }
    cx.windows().into_iter().find(|handle| {
        handle
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false)
    })
}

/// Route one input to the active window (see the module docs).
/// Suppressed while a [`ButtonCapture`] guard is active.
///
/// Outside Big Picture (desktop screens), controllers do not hijack desktop
/// mouse/keyboard navigation: only `Guide` opens Big Picture (when no game is
/// running). Inside Big Picture (and the in-game overlay, handled earlier),
/// every controller input routes normally.
pub fn dispatch_input(input: GamepadInput, cx: &mut App) {
    if capture::is_capturing(cx) {
        return;
    }
    let in_desktop_mode = cx.has_global::<irori_ui::nav::NavigatorHandle>()
        && navigator(cx).read(cx).current() != &Route::BigPicture;
    if in_desktop_mode {
        if input == GamepadInput::Guide
            && !game_running(cx)
            && let Some(handle) = active_window(cx).or_else(|| cx.windows().into_iter().next())
        {
            activate_window_handle(handle, cx);
            nav::navigate(Route::BigPicture, cx);
        }
        return;
    }
    match active_window(cx) {
        Some(handle) => {
            let hide = hides_pointer(cx);
            let _ = handle.update(cx, |_, window, cx| {
                pointer::hide(hide, window, cx);
                route_in_window(input, window, cx);
            });
        }
        None if input == GamepadInput::Guide && !game_running(cx) => {
            if let Some(handle) = cx.windows().into_iter().next() {
                activate_window_handle(handle, cx);
                if navigator(cx).read(cx).current() != &Route::BigPicture {
                    nav::navigate(Route::BigPicture, cx);
                }
            }
        }
        None => {}
    }
}

/// Deliver a physical controller button press for a default device identity:
/// while a [`ButtonCapture`] guard is active, invoke the capture callback and
/// suppress normal UI navigation (returning `true`); otherwise map through the
/// active [`bindings`] and dispatch normally (returning `false`).
pub fn dispatch_raw_button(button: PadButton, kind: ControllerKind, cx: &mut App) -> bool {
    dispatch_raw_button_for(button, kind, PadIdentity::default(), cx)
}

/// Deliver a physical controller button press for a specific [`PadIdentity`].
/// In raw capture mode (`capture_buttons_raw`), the button is delivered
/// untranslated; in calibrated capture or normal mode, per-device calibration
/// translates the physical button first.
pub fn dispatch_raw_button_for(
    button: PadButton,
    kind: ControllerKind,
    identity: PadIdentity,
    cx: &mut App,
) -> bool {
    match capture::mode(cx) {
        Some(capture::CaptureMode::Raw) => return capture::deliver(button, kind, identity, cx),
        Some(capture::CaptureMode::Calibrated) => {
            let translated = bindings::translate_physical(button, &identity);
            return capture::deliver(translated, kind, identity, cx);
        }
        None => {}
    }
    let translated = bindings::translate_physical(button, &identity);
    if let Some(input) = bindings::input(translated, kind) {
        dispatch_input(input, cx);
    }
    false
}

/// Route one input inside `window`: the matching action when the focused
/// element handles it, otherwise the keyboard/focus translation.
pub fn route_in_window(input: GamepadInput, window: &mut Window, cx: &mut App) {
    set_last_input_source(InputSource::Controller);
    let action = action_for(input);
    if window.is_action_available(action.as_ref(), cx) {
        window.dispatch_action(action, cx);
        return;
    }
    match input {
        GamepadInput::Guide => crate::toggle_big_picture(cx),
        GamepadInput::Up | GamepadInput::Down | GamepadInput::Left | GamepadInput::Right => {
            let (key, dir, forward) = match input {
                GamepadInput::Up => ("up", irori_ui::focus_zones::Direction::Up, false),
                GamepadInput::Down => ("down", irori_ui::focus_zones::Direction::Down, true),
                GamepadInput::Left => ("left", irori_ui::focus_zones::Direction::Left, false),
                GamepadInput::Right => ("right", irori_ui::focus_zones::Direction::Right, true),
                _ => unreachable!(),
            };
            if !press(window, key, cx) && !irori_ui::focus_zones::route_direction(dir, window, cx) {
                if forward {
                    window.focus_next(cx);
                } else {
                    window.focus_prev(cx);
                }
            }
        }
        GamepadInput::Confirm => activate(window, cx),
        GamepadInput::Back => {
            if !press(window, "escape", cx) {
                nav::go_back(cx);
            }
        }
        GamepadInput::Alt => {
            press(window, "ctrl-enter", cx);
        }
        GamepadInput::Menu | GamepadInput::Search => {
            press(window, "ctrl-k", cx);
        }
        GamepadInput::PrevPage => {
            if window.is_action_available(&irori_ui::focus_zones::PrevTab, cx) {
                window.dispatch_action(Box::new(irori_ui::focus_zones::PrevTab), cx);
            } else if !press(window, "pageup", cx) {
                window.focus_prev(cx);
            }
        }
        GamepadInput::NextPage => {
            if window.is_action_available(&irori_ui::focus_zones::NextTab, cx) {
                window.dispatch_action(Box::new(irori_ui::focus_zones::NextTab), cx);
            } else if !press(window, "pagedown", cx) {
                window.focus_next(cx);
            }
        }
    }
}

/// Press a key as if typed; returns whether something handled it.
fn press(window: &mut Window, key: &str, cx: &mut App) -> bool {
    match Keystroke::parse(key) {
        Ok(keystroke) => synthesize(|| window.dispatch_keystroke(keystroke, cx)),
        Err(_) => false,
    }
}

/// Run `f`, which types keys for a controller input, past the echo filter.
fn synthesize<R>(f: impl FnOnce() -> R) -> R {
    let previous = SYNTHESIZING.replace(true);
    let result = f();
    SYNTHESIZING.set(previous);
    result
}

/// Press and release Enter, which activates the focused control (GPUI
/// clicks a focused element on the release of Enter after its press).
fn activate(window: &mut Window, cx: &mut App) {
    let Ok(keystroke) = Keystroke::parse("enter") else {
        return;
    };
    if synthesize(|| window.dispatch_keystroke(keystroke.clone(), cx)) {
        return;
    }
    window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        TestAppContext, Window, div,
    };

    use super::*;

    /// An ordinary screen: two Tab stops, no gamepad handlers.
    struct Plain {
        first: FocusHandle,
        second: FocusHandle,
    }

    impl Render for Plain {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(div().id("first").track_focus(&self.first).child("First"))
                .child(div().id("second").track_focus(&self.second).child("Second"))
        }
    }

    /// A gamepad-aware screen that counts `Down` actions.
    struct Aware {
        focus: FocusHandle,
        downs: usize,
    }

    impl Render for Aware {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &Down, _, cx| {
                    this.downs += 1;
                    cx.notify();
                }))
                .child("Aware")
        }
    }

    #[gpui_kit::test]
    fn directions_move_focus_on_ordinary_screens(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, cx| Plain {
            first: cx.focus_handle().tab_stop(true),
            second: cx.focus_handle().tab_stop(true),
        });
        let focused = |cx: &mut TestAppContext, second: bool| {
            window
                .update(cx, |plain, window, _| {
                    let handle = if second { &plain.second } else { &plain.first };
                    handle.is_focused(window)
                })
                .unwrap()
        };
        cx.update_window(window.into(), |_, window, cx| {
            route_in_window(GamepadInput::Down, window, cx)
        })
        .unwrap();
        cx.run_until_parked();
        assert!(focused(cx, false));
        cx.update_window(window.into(), |_, window, cx| {
            route_in_window(GamepadInput::Right, window, cx)
        })
        .unwrap();
        cx.run_until_parked();
        assert!(focused(cx, true));
        cx.update_window(window.into(), |_, window, cx| {
            route_in_window(GamepadInput::Up, window, cx)
        })
        .unwrap();
        cx.run_until_parked();
        assert!(focused(cx, false));
        // Nothing pages here: the shoulders move like Tab and Shift+Tab.
        cx.update_window(window.into(), |_, window, cx| {
            route_in_window(GamepadInput::NextPage, window, cx)
        })
        .unwrap();
        cx.run_until_parked();
        assert!(focused(cx, true));
        let keyboard = cx
            .update_window(window.into(), |_, window, _| {
                window.last_input_was_keyboard()
            })
            .unwrap();
        assert!(keyboard, "focus rings show for controller moves");
        cx.update_window(window.into(), |_, window, cx| {
            route_in_window(GamepadInput::PrevPage, window, cx)
        })
        .unwrap();
        cx.run_until_parked();
        assert!(focused(cx, false));
    }

    #[gpui_kit::test]
    fn gamepad_aware_views_receive_actions(cx: &mut TestAppContext) {
        let window = cx.add_window(|window, cx| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            Aware { focus, downs: 0 }
        });
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            route_in_window(GamepadInput::Down, window, cx)
        })
        .unwrap();
        cx.run_until_parked();
        let downs = window.update(cx, |aware, _, _| aware.downs).unwrap();
        assert_eq!(downs, 1);
    }

    #[gpui_kit::test]
    fn shoulders_switch_desktop_tabs_when_available(cx: &mut TestAppContext) {
        struct Tabbed {
            focus: FocusHandle,
            tab: usize,
        }
        impl Render for Tabbed {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div()
                    .track_focus(&self.focus)
                    .on_action(
                        cx.listener(|this, _: &irori_ui::focus_zones::PrevTab, _, _| {
                            this.tab = this.tab.saturating_sub(1);
                        }),
                    )
                    .on_action(
                        cx.listener(|this, _: &irori_ui::focus_zones::NextTab, _, _| {
                            this.tab += 1;
                        }),
                    )
                    .child("Tabbed")
            }
        }
        let window = cx.add_window(|window, cx| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            Tabbed { focus, tab: 0 }
        });
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            route_in_window(GamepadInput::NextPage, window, cx);
            route_in_window(GamepadInput::NextPage, window, cx);
            route_in_window(GamepadInput::PrevPage, window, cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(window.update(cx, |t, _, _| t.tab).unwrap(), 1);
    }

    #[gpui_kit::test]
    fn holding_the_button_shows_its_hint_then_opens_big_picture(cx: &mut TestAppContext) {
        use std::time::Duration;
        cx.executor().allow_parking();
        let backend = crate::view::tests::start_backend();
        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(backend, cx);
            crate::register_catalogs();
        });
        let model = cx.update(|cx| {
            let model = cx.new(|_| GamepadModel::default());
            let (tx, _rx) = futures::channel::mpsc::unbounded();
            let capture_flag = capture::state(cx).active_flag();
            cx.set_global(GamepadGlobal {
                model: model.clone(),
                shared: Arc::new(SharedConfig::new(
                    false,
                    300,
                    50,
                    Chords::default(),
                    capture_flag,
                )),
                tx,
            });
            model
        });
        let window = cx.add_window(|_, cx| Plain {
            first: cx.focus_handle().tab_stop(true),
            second: cx.focus_handle().tab_stop(true),
        });
        cx.update_window(window.into(), |_, window, _| window.activate_window())
            .unwrap();
        let hint = cx
            .update_window(window.into(), |_, window, cx| HoldHintView::new(window, cx))
            .unwrap();
        cx.run_until_parked();
        let held = |cx: &mut TestAppContext| cx.read(|cx| model.read(cx).hold().is_some());
        let route =
            |cx: &mut TestAppContext| cx.read(|cx| navigator(cx).read(cx).current().clone());
        let second = Duration::from_secs(1);

        // Input turned off: no hint.
        cx.update(|cx| on_hold(HoldEvent::Started(second), true, &model, cx));
        assert!(!held(cx));

        cx.update(|cx| on_hold(HoldEvent::Started(second), false, &model, cx));
        cx.run_until_parked();
        assert!(held(cx), "the hint shows while the button is held");
        assert!(
            cx.read(|cx| hint.read(cx).hint.is_some()),
            "the view follows"
        );
        cx.update(|cx| on_hold(HoldEvent::Cancelled, false, &model, cx));
        assert!(!held(cx), "let go early");
        assert_ne!(route(cx), Route::BigPicture);

        cx.update(|cx| on_hold(HoldEvent::Started(second), false, &model, cx));
        cx.update(|cx| on_hold(HoldEvent::Completed, false, &model, cx));
        cx.run_until_parked();
        assert!(!held(cx));
        assert_eq!(route(cx), Route::BigPicture, "held long enough");

        // Inside Big Picture the button keeps its own meaning.
        cx.update(|cx| on_hold(HoldEvent::Started(second), false, &model, cx));
        assert!(!held(cx));

        // Another window taking the focus tells the reader to let go of a
        // held Guide.
        let changes = |cx: &mut TestAppContext| {
            cx.read(|cx| {
                cx.global::<GamepadGlobal>()
                    .shared
                    .focus_changes
                    .load(Ordering::Relaxed)
            })
        };
        let before = changes(cx);
        let other = cx.add_window(|_, cx| Plain {
            first: cx.focus_handle(),
            second: cx.focus_handle(),
        });
        cx.update_window(other.into(), |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        assert!(changes(cx) > before, "the focus moved");
    }

    #[test]
    fn back_and_start_are_read_only_while_a_game_runs_with_the_overlay_on() {
        let on = irori_core::settings::OverlayPrefs {
            enabled: true,
            ..Default::default()
        };
        // Only Windows needs the chord: elsewhere Guide reaches Irori.
        assert_eq!(back_start_wanted(&on, true), cfg!(windows));
        assert!(!back_start_wanted(&on, false), "no game");
        let off = irori_core::settings::OverlayPrefs {
            back_start: false,
            ..on.clone()
        };
        assert!(!back_start_wanted(&off, true), "chord turned off");
        let disabled = irori_core::settings::OverlayPrefs::default();
        assert!(!back_start_wanted(&disabled, true), "overlay off");
    }

    #[test]
    fn a_new_controller_opens_big_picture_only_when_asked() {
        use super::opens_big_picture;
        assert!(opens_big_picture(true, true, false));
        assert!(!opens_big_picture(false, true, false), "off");
        assert!(!opens_big_picture(true, false, false), "no new one");
        assert!(!opens_big_picture(true, true, true), "playing or open");
    }
}

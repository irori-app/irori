//! Controller input routing for the whole application.
//!
//! Hardware polling, bindings, chords, diagrams, and telemetry live in
//! `irori-gamepad`, and the shared GPUI model, actions, and button capture
//! bridge live in `irori_ui::gamepad`. This module starts the reader thread
//! and owns the GPUI task that routes inputs to the active window:
//!
//! 1. If the focused element (or an ancestor) handles the matching action
//!    from `irori_ui::gamepad` ([`Up`], [`Confirm`], ...), the action is
//!    dispatched. Gamepad-first views such as Big Picture handle these
//!    directly.
//! 2. Otherwise the input is translated for ordinary screens: directions
//!    send arrow keys (so lists, menus and grids navigate as with a
//!    keyboard) and fall back to moving focus to the previous/next Tab stop;
//!    Confirm presses Enter (activating the focused control), Back presses
//!    Escape and falls back to navigating back, Alt sends Ctrl+Enter (play),
//!    Menu opens the command palette (Ctrl+K) and the shoulders page (Page
//!    Up and Down), else move to the previous/next Tab stop like Shift+Tab
//!    and Tab.
//! 3. Inside Big Picture, Guide opens the quick menu or closes an active
//!    overlay. Outside Big Picture (Desktop mode), Guide stays free for Steam
//!    by default; setting `iroriUi.bigPictureHoldButton` to `guide` lets a
//!    short press of Guide open Big Picture while an Irori window is focused
//!    and no game is running.
//! 4. `Select + Start` switches between a running game and Big Picture (read
//!    through XInput on Windows while a game has focus).
//! 5. Guide + X (Square on PlayStation) saves a clip of the replay buffer on
//!    Linux, Guide + RB takes a screenshot, Guide + Y marks a moment in the
//!    journal, and Guide + Up/Down change the system volume (on Windows, read
//!    in-game via `XInputGetStateEx` ordinal 100 while a game runs).
//! 6. A routed input hides the mouse pointer until the mouse moves
//!    (`iroriController.hidePointer`, [`mod@pointer`]).
//!
//! Holding Start or Select (or short-pressing Guide, depending on
//! `iroriUi.bigPictureHoldButton`) opens Big Picture from Irori's focused
//! Desktop window while no game runs; for hold triggers, a hint shows how long
//! is left ([`HoldHintView`]) and that button's usual input comes on release
//! unless Big Picture opened.
//!
//! With `iroriUi.bigPictureOnController` on, a controller connecting while
//! Irori runs, or one there when it starts, brings Irori to the front in Big
//! Picture unless a game is running ([`ConnectWatch`] tells new controllers
//! from those a system hid while Irori was in the background).

use irori_services_media_tuning::MediaTuningServiceExt as _;
mod hint;
mod labels;
pub(crate) mod pointer;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use futures::StreamExt as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Entity, KeyUpEvent, Keystroke, PlatformInput, Window,
};
use irori_ui::Route;
pub use irori_ui::gamepad::*;
use irori_ui::nav::{self, navigator};
use parking_lot::RwLock;

pub use hint::HoldHintView;
pub use labels::{BatteryExt, ControllerKindExt};

static WEBVIEW_POINTER: RwLock<Option<irori_ui::hooks::WebViewPointerSink>> = RwLock::new(None);
/// Minimum interval between consecutive `Select + Start` game<->Big Picture
/// switches so holding the chord across the focus/grab handoff cannot bounce
/// right back to the game.
const BACK_START_COOLDOWN: std::time::Duration = std::time::Duration::from_millis(750);
static LAST_BACK_START: RwLock<Option<Instant>> = RwLock::new(None);
/// Short deduplication window for identical Guide chords so simultaneous WGI
/// and background XInput delivery on Windows cannot double-fire an action.
const CHORD_DEDUPE_WINDOW: std::time::Duration = std::time::Duration::from_millis(150);
static LAST_CHORD: RwLock<Option<(Chord, Instant)>> = RwLock::new(None);

/// Attach or clear the active in-app WebView (`irori-sign-in --store`)
/// virtual-pointer sink so controller navigation drives the Nexus download
/// window while it sits above Big Picture.
pub(crate) fn set_webview_pointer(sink: Option<irori_ui::hooks::WebViewPointerSink>) {
    *WEBVIEW_POINTER.write() = sink;
}

fn forward_webview_pointer(input: GamepadInput) -> bool {
    use irori_ui::hooks::WebViewPointerCmd;
    let Some(sink) = WEBVIEW_POINTER.read().clone() else {
        return false;
    };
    let cmd = match input {
        GamepadInput::Left => Some(WebViewPointerCmd::Move { dx: -36, dy: 0 }),
        GamepadInput::Right => Some(WebViewPointerCmd::Move { dx: 36, dy: 0 }),
        GamepadInput::Up => Some(WebViewPointerCmd::Move { dx: 0, dy: -36 }),
        GamepadInput::Down => Some(WebViewPointerCmd::Move { dx: 0, dy: 36 }),
        GamepadInput::Confirm => Some(WebViewPointerCmd::Click),
        GamepadInput::Alt => Some(WebViewPointerCmd::Scroll { dy: 240 }),
        GamepadInput::Search => Some(WebViewPointerCmd::Scroll { dy: -240 }),
        GamepadInput::PrevPage => Some(WebViewPointerCmd::Back),
        GamepadInput::NextPage => Some(WebViewPointerCmd::Forward),
        GamepadInput::Back => {
            *WEBVIEW_POINTER.write() = None;
            Some(WebViewPointerCmd::Close)
        }
        _ => None,
    };
    if let Some(cmd) = cmd {
        sink(cmd);
    }
    true
}

/// Start controller support: the reader thread and the GPUI task that routes
/// its inputs. Call once after `irori_ui::init`; later calls do nothing.
/// Follows `disable_controller`, `gamepad_initial_repeat_delay` and
/// `gamepad_repeat_delay` live.
pub fn install(cx: &mut App) {
    if irori_ui::gamepad::is_installed(cx) {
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
    irori_ui::gamepad::install_global(
        model.clone(),
        shared.clone(),
        tx.clone(),
        Some(Arc::new(dispatch_input)),
        cx,
    );

    #[cfg(windows)]
    watch_back_start(shared.clone(), tx.clone(), cx);
    #[cfg(not(target_os = "linux"))]
    {
        let thread_shared = shared.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("irori-gamepad".into())
            .spawn(move || reader::run(thread_shared, tx))
        {
            tracing::warn!("starting the controller reader: {e}");
            return;
        }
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
        #[cfg(target_os = "linux")]
        let _lazy_watch = {
            let thread_shared = shared.clone();
            cx.background_executor()
                .spawn(async move { lazy_linux::start_or_watch(thread_shared, tx) })
                .await
        };
        while let Some(message) = rx.next().await {
            let disabled = shared.disabled.load(Ordering::Relaxed);
            cx.update(|cx| on_message(message, disabled, &watch, &model, &echoes, cx));
        }
    })
    .detach();
}

/// Whether background Windows XInput polling (`Select + Start` and in-game
/// Guide chords) should run now: this system needs it, the chord preference is
/// enabled, and a game Irori started is running.
// Only Windows reads XInput; the rule is tested everywhere.
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
fn back_start_wanted(prefs: &irori_core::settings::OverlayPrefs, game_running: bool) -> bool {
    let support = crate::overlay::support::Support::current();
    support.available && support.back_start && prefs.back_start && game_running
}

/// Read Back + Start and in-game Guide chords through XInput while a game runs.
#[cfg(windows)]
fn watch_back_start(
    shared: Arc<SharedConfig>,
    tx: futures::channel::mpsc::UnboundedSender<Message>,
    cx: &mut App,
) {
    let Some(models) = cx.try_global::<irori_ui::Models>() else {
        return;
    };
    let (statuses, settings) = (models.statuses.clone(), models.settings.clone());
    let wanted = Arc::new(xinput::Wanted::default());
    xinput::start(wanted.clone(), shared, tx);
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
    if let Some(shared) = irori_ui::gamepad::shared_config(cx) {
        shared.focus_changes.fetch_add(1, Ordering::Relaxed);
    }
}

/// The overlay's controller shortcuts that are on.
fn overlay_shortcuts(app: &irori_core::settings::AppSettings) -> Chords {
    Chords::from_prefs(
        &app.overlay,
        crate::overlay::support::Support::current().available,
    )
}

/// Hold the controllers from the game while Big Picture is focused over a
/// running game via the single-owner [`InGameInputRouter`].
pub(crate) fn start_grab(cx: &App) -> Option<InputLease> {
    irori_ui::gamepad::input_router(cx).map(|router| router.acquire(InputOwner::BigPicture))
}

fn overlay_toggle_cooldown_ok() -> bool {
    let now = Instant::now();
    let mut last = LAST_BACK_START.write();
    if last.is_some_and(|t| now.saturating_duration_since(t) < BACK_START_COOLDOWN) {
        return false;
    }
    *last = Some(now);
    true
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
                if m.set_controllers(list) {
                    cx.notify();
                }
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
                if m.set_last_kind(kind) {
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
            if capture::is_capturing(cx) || !overlay_toggle_cooldown_ok() {
                return;
            }
            if crate::overlay::drawer::is_open(cx) {
                crate::overlay::drawer::close(cx);
            } else if in_active_big_picture(cx) {
                if game_running(cx)
                    && let Some(handle) = active_window(cx)
                {
                    let _ = handle.update(cx, |_, window, cx| {
                        window.dispatch_action(Box::new(ResumeRunningGame), cx);
                    });
                }
            } else if let Some(game) = crate::overlay::running_game(cx) {
                crate::overlay::toggle_in_game_overlay(game, cx);
            }
        }
        Message::BackStart => {}
        Message::Telemetry => {
            if let Some(shared) = irori_ui::gamepad::shared_config(cx) {
                let snap = shared.telemetry.latest();
                model.update(cx, |m, cx| {
                    m.set_telemetry(snap);
                    cx.notify();
                });
            }
        }
        Message::Hold(event) => {
            if capture::is_capturing(cx) {
                model.update(cx, |m, cx| {
                    if m.set_hold(None) {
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
                if m.set_last_kind(kind) {
                    cx.notify();
                }
            });
            if crate::overlay::osk::is_open(cx) {
                crate::overlay::osk::handle_input(input, cx);
                return;
            }
            if forward_webview_pointer(input) {
                return;
            }
            dispatch_input(input, cx);
        }
    }
}

/// Whether Big Picture is currently the active focused Irori window.
fn in_active_big_picture(cx: &App) -> bool {
    cx.active_window().is_some()
        && cx.has_global::<irori_ui::nav::NavigatorHandle>()
        && navigator(cx).read(cx).current() == &Route::BigPicture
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
        if m.set_hold(hint) {
            cx.notify();
        }
    });
    if event == HoldEvent::Completed && applies {
        nav::navigate(Route::BigPicture, cx);
    }
}

/// A button pressed with Guide held (see the module docs).
fn on_chord(chord: Chord, cx: &mut App) {
    let now = Instant::now();
    {
        let mut last = LAST_CHORD.write();
        if last.is_some_and(|(prev, at)| {
            prev == chord && now.saturating_duration_since(at) < CHORD_DEDUPE_WINDOW
        }) {
            return;
        }
        *last = Some((chord, now));
    }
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
                crate::overlay::mark_moment(game, cx);
            }
        }
        Chord::Osk => {
            crate::overlay::osk::toggle(cx);
        }
        Chord::VolumeUp | Chord::VolumeDown => {
            let prefs = crate::overlay::prefs(cx);
            let step = match chord {
                Chord::VolumeUp => prefs.volume_step(),
                _ => -prefs.volume_step(),
            };
            if !prefs.level_notice {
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

/// Whether `iroriUi.bigPictureHoldButton` is set to open Big Picture on a
/// short press of the Guide button.
fn guide_opens_big_picture(cx: &App) -> bool {
    cx.try_global::<irori_ui::Models>().is_some_and(|m| {
        m.settings.read(cx).app.ui.big_picture_hold_button
            == irori_core::settings::HoldButton::Guide
    })
}

/// Route one input to the active window (see the module docs).
/// Suppressed while a [`ButtonCapture`] guard is active.
///
/// Outside Big Picture (desktop screens), controllers do not hijack desktop
/// mouse/keyboard navigation and `Guide`/`Home` is left untouched for Steam by
/// default: `iroriUi.bigPictureHoldButton` opens Big Picture from Desktop
/// (hold Start/Select by default, or short-press Guide when explicitly chosen
/// while an Irori window is focused and no game is running), and
/// `Select + Start` switches between a running game and Big Picture. Inside
/// Big Picture, every controller input routes normally.
pub fn dispatch_input(input: GamepadInput, cx: &mut App) {
    if capture::is_capturing(cx) {
        return;
    }
    if crate::overlay::drawer::is_open(cx) {
        if input == GamepadInput::Guide && !overlay_toggle_cooldown_ok() {
            return;
        }
        crate::overlay::drawer::dispatch_input(input, cx);
        return;
    }
    if input == GamepadInput::Guide
        && active_window(cx).is_none()
        && let Some(game) = crate::overlay::running_game(cx)
    {
        let trigger = crate::overlay::prefs(cx)
            .effective_toggle_trigger(irori_core::platform::in_steam_game_mode());
        if trigger == irori_core::settings::OverlayToggleTrigger::Guide
            && overlay_toggle_cooldown_ok()
        {
            crate::overlay::toggle_in_game_overlay(game, cx);
        }
        return;
    }
    let in_desktop_mode = cx.has_global::<irori_ui::nav::NavigatorHandle>()
        && navigator(cx).read(cx).current() != &Route::BigPicture;
    if in_desktop_mode {
        if input == GamepadInput::Guide
            && guide_opens_big_picture(cx)
            && !game_running(cx)
            && let Some(handle) = active_window(cx)
        {
            activate_window_handle(handle, cx);
            nav::navigate(Route::BigPicture, cx);
        }
        return;
    }
    if let Some(handle) = active_window(cx) {
        let hide = hides_pointer(cx);
        let _ = handle.update(cx, |_, window, cx| {
            pointer::hide(hide, window, cx);
            route_in_window(input, window, cx);
        });
    }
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
        GamepadInput::PrevTrigger | GamepadInput::NextTrigger => {}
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
mod tests;

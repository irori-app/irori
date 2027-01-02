//! In-game overlay subsystem:
//! - Interactive Linux Wayland `wlr-layer-shell` Quick Access drawer (`drawer`)
//!   with `KeyboardInteractivity::None` by default and single-owner `EVIOCGRAB`
//!   isolation via `InGameInputRouter`.
//! - Windows GPUI popup over a verified foreground game. XInput is shared.
//! - Passive in-game HUD toasts (achievement unlocks and volume indicator),
//!   silent in-game shortcuts (screenshots, clips, mark moment, volume), and
//!   fallback switching to Big Picture on unsupported surfaces.

#[cfg(any(target_os = "linux", windows, test))]
pub(crate) mod drawer;
#[cfg(not(any(target_os = "linux", windows, test)))]
#[path = "drawer/stub.rs"]
pub(crate) mod drawer;
#[cfg(any(target_os = "macos", windows))]
mod hotkey;
pub(crate) mod level;
pub(crate) mod model;
mod notice;
pub(crate) mod osk;
pub mod support;
#[cfg(test)]
mod tests;
mod window;

#[cfg(any(target_os = "macos", windows))]
pub use hotkey::{GlobalShortcut, QUICK_LAUNCH_LABEL, register_quick_launch};
pub use notice::show_unlocks;
pub use window::take_foreground;

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{App, AppContext as _, Entity, Global, Subscription, Task};
use irori_core::GameId;

use model::Toasts;

type ShowIrori = Rc<dyn Fn(&mut App)>;

/// Maximum time to wait for the compositor to activate Irori's main window
/// after requesting a game-to-Big-Picture switch before skipping background
/// audio mute, FPS cap, and playtime pause.
const SWITCH_ACTIVATION_WAIT: Duration = Duration::from_millis(600);

/// Zero-sized entity used solely to register temporary `observe_window_activation`
/// listeners during an in-flight Big Picture switch.
struct ActivationProbe;

pub use irori_ui_bigpicture::overlay_state::{
    PendingBpDest, mark_moment, overlay_prefs as prefs, request_compose_osk, running_game,
    take_pending_bp_dest, take_pending_compose_osk, take_pending_ingame_return,
};

#[derive(Default)]
struct OverlayState {
    show_irori: Option<ShowIrori>,
    toasts: Toasts,
    notice: Option<notice::Shown>,
    toasts_running: bool,
    toast_turn: u64,
    /// Non-activating live in-game OSK window (Wayland layer-shell / X11 popup).
    live_osk: Option<osk::LiveOsk>,
    /// In-flight game-to-Big-Picture switch task; dropped when superseded.
    pending_switch: Option<Task<()>>,
    switch_probe: Option<Entity<ActivationProbe>>,
    switch_subs: Vec<Subscription>,
}

impl Global for OverlayState {}

fn state(cx: &mut App) -> &mut OverlayState {
    cx.default_global::<OverlayState>()
}

/// Register the shell callback that shows/raises Irori's main window.
pub fn install_show_irori(show: impl Fn(&mut App) + 'static, cx: &mut App) {
    state(cx).show_irori = Some(Rc::new(show));
}

/// Start global in-game keyboard shortcuts on Windows/macOS.
pub(crate) fn install(cx: &mut App) {
    #[cfg(any(target_os = "macos", windows))]
    hotkey::install(cx);
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = cx;
}

/// Toggle the native drawer, falling back to full Big Picture when unavailable.
pub(crate) fn toggle_in_game_overlay(game: GameId, cx: &mut App) {
    if drawer::toggle_or_try_open(game.clone(), cx) {
        return;
    }
    switch_to_big_picture_from_game(game, cx);
}

/// Promote cleanly from the in-game overlay drawer to full Big Picture at `dest`
/// (applying background game minimize/mute/FPS-cap rules only when leaving the
/// overlay for full Big Picture).
#[cfg(target_os = "linux")]
pub(crate) fn promote_to_big_picture(game: GameId, dest: PendingBpDest, cx: &mut App) {
    irori_ui_bigpicture::overlay_state::set_pending_bp_dest(Some(dest), cx);
    switch_to_big_picture_from_game(game, cx);
}

fn navigate_big_picture(cx: &mut App) {
    if cx.has_global::<irori_ui::nav::NavigatorHandle>() {
        irori_ui::nav::navigate(irori_ui::Route::BigPicture, cx);
    }
}

type BoxFutureSend = Pin<Box<dyn Future<Output = ()> + Send>>;

struct SwitchHooks {
    minimize_window: Box<dyn FnOnce(irori_services::Backend, GameId) -> BoxFutureSend>,
    activate_windows: Box<dyn FnOnce(&mut App)>,
    apply_background: Box<dyn FnOnce(irori_services::Backend, GameId) -> BoxFutureSend>,
    restore_on_blur: Box<dyn FnOnce(irori_services::Backend) -> BoxFutureSend>,
}

impl SwitchHooks {
    fn live() -> Self {
        Self {
            minimize_window: Box::new(|bg, game| {
                Box::pin(async move {
                    match tokio::time::timeout(
                        Duration::from_millis(900),
                        bg.minimize_game_to_background(&game, false),
                    )
                    .await
                    {
                        Ok(Ok(_)) => {}
                        Ok(Err(err)) => {
                            tracing::debug!("minimizing game window before Big Picture: {err:#}");
                        }
                        Err(_) => {
                            tracing::debug!("minimizing game window before Big Picture timed out");
                        }
                    }
                })
            }),
            activate_windows: Box::new(|cx| {
                for handle in cx.windows() {
                    if let Err(err) = handle.update(cx, |_, window, _| {
                        window.activate_window();
                        window.refresh();
                    }) {
                        tracing::debug!(?err, "activating window during Big Picture switch failed");
                    }
                }
            }),
            apply_background: Box::new(|bg, game| {
                Box::pin(async move {
                    if let Err(err) = bg.minimize_game_to_background(&game, true).await {
                        tracing::debug!("applying background game state failed: {err:#}");
                    }
                })
            }),
            restore_on_blur: Box::new(|bg| {
                Box::pin(async move {
                    bg.restore_minimized_games_on_blur().await;
                })
            }),
        }
    }
}

fn any_window_active(cx: &mut App) -> bool {
    if cx.active_window().is_some() {
        return true;
    }
    cx.windows().into_iter().any(|handle| {
        handle
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false)
    })
}

fn game_still_playing(game: &GameId, cx: &App) -> bool {
    cx.try_global::<irori_ui::Models>()
        .is_some_and(|m| m.statuses.read(cx).is_playing(game))
}

fn clear_switch_wait(cx: &mut App) {
    let s = state(cx);
    s.switch_subs.clear();
    s.switch_probe = None;
}

fn clear_pending_switch_flags(cx: &mut App) {
    let _ = take_pending_ingame_return(cx);
    let _ = take_pending_bp_dest(cx);
    let _ = take_pending_compose_osk(cx);
}

enum ActivationWait {
    AlreadyActive,
    NoWindows,
    Wait(futures::channel::oneshot::Receiver<()>),
}

fn prepare_activation_wait(cx: &mut App) -> ActivationWait {
    if any_window_active(cx) {
        return ActivationWait::AlreadyActive;
    }
    let windows = cx.windows();
    if windows.is_empty() {
        return ActivationWait::NoWindows;
    }
    let probe = cx.new(|_| ActivationProbe);
    let (tx, rx) = futures::channel::oneshot::channel();
    let tx = Rc::new(RefCell::new(Some(tx)));
    let mut subs = Vec::with_capacity(windows.len());
    for handle in windows {
        let probe_handle = probe.clone();
        let tx = Rc::clone(&tx);
        if let Ok(sub) = handle.update(cx, |_, window, cx| {
            probe_handle.update(cx, |_, cx| {
                cx.observe_window_activation(window, move |_, window, _| {
                    if window.is_window_active()
                        && let Some(sender) = tx.borrow_mut().take()
                        && sender.send(()).is_err()
                    {
                        tracing::debug!("Big Picture activation waiter dropped before focus");
                    }
                })
            })
        }) {
            subs.push(sub);
        }
    }
    if subs.is_empty() {
        return ActivationWait::NoWindows;
    }
    let s = state(cx);
    s.switch_probe = Some(probe);
    s.switch_subs = subs;
    ActivationWait::Wait(rx)
}

/// Switch from a running game straight to Big Picture: ask the compositor to
/// minimize the game window first, raise Irori on `Route::BigPicture`, and
/// apply background audio mute / MangoHud FPS cap / playtime pause only once
/// Irori's window actually gains foreground focus.
#[doc(hidden)]
pub fn switch_to_big_picture_from_game(game: GameId, cx: &mut App) {
    switch_to_big_picture_with(game, SWITCH_ACTIVATION_WAIT, SwitchHooks::live(), cx);
}

fn switch_to_big_picture_with(
    game: GameId,
    activation_wait: Duration,
    hooks: SwitchHooks,
    cx: &mut App,
) {
    clear_switch_wait(cx);
    state(cx).pending_switch = None;
    irori_ui_bigpicture::overlay_state::set_pending_ingame_return(true, cx);
    let b = irori_ui::backend(cx);
    let minimize_task = b.spawn((hooks.minimize_window)(b.clone(), game.clone()));
    navigate_big_picture(cx);
    let show = state(cx).show_irori.clone();
    let activate_windows = hooks.activate_windows;
    let apply_background = hooks.apply_background;
    let restore_on_blur = hooks.restore_on_blur;
    let task = cx.spawn(async move |cx| {
        if let Err(err) = minimize_task.await {
            tracing::debug!("minimize window task join failed: {err}");
        }
        let wait = cx.update(|cx| {
            if let Some(show) = show {
                show(cx);
            }
            // Re-assert Big Picture after `show(cx)` in case tray restore recreated the window.
            navigate_big_picture(cx);
            activate_windows(cx);
            prepare_activation_wait(cx)
        });
        let activated = match wait {
            ActivationWait::AlreadyActive => true,
            ActivationWait::NoWindows => false,
            ActivationWait::Wait(rx) => {
                let timer = cx.background_executor().timer(activation_wait);
                match futures::future::select(rx, timer).await {
                    futures::future::Either::Left((Ok(()), _)) => true,
                    futures::future::Either::Left((Err(_), _))
                    | futures::future::Either::Right(((), _)) => false,
                }
            }
        };
        let should_apply = cx.update(|cx| {
            clear_switch_wait(cx);
            if activated && any_window_active(cx) {
                return game_still_playing(&game, cx);
            }
            clear_pending_switch_flags(cx);
            tracing::warn!(
                compositor = cx.compositor_name(),
                "compositor did not activate Irori over running game; skipping background mute/cap"
            );
            false
        });
        if !should_apply {
            return;
        }
        let apply_task = b.spawn(apply_background(b.clone(), game));
        if let Err(err) = apply_task.await {
            tracing::debug!("background game state task join failed: {err}");
            return;
        }
        // Close the TOCTOU window if Irori lost focus while `pactl`/MangoHud ran.
        if !cx.update(any_window_active) {
            b.spawn(restore_on_blur(b.clone()));
        }
    });
    state(cx).pending_switch = Some(task);
}

pub(crate) fn toasts(cx: &mut App) -> &mut Toasts {
    &mut state(cx).toasts
}

/// Show queued unlock notices one after another over the game.
pub(crate) fn start_toasts(cx: &mut App) {
    refresh_toasts(cx);
    let s = state(cx);
    if s.toasts_running || s.toasts.current().is_none() {
        return;
    }
    s.toasts_running = true;
    cx.spawn(async move |cx| {
        loop {
            let turn = cx.update(|cx| state(cx).toast_turn);
            cx.background_executor().timer(notice::TOAST_TIME).await;
            let more = cx.update(|cx| {
                if state(cx).toast_turn == turn {
                    advance_toast(cx)
                } else {
                    state(cx).toasts.current().is_some()
                }
            });
            if !more {
                cx.update(|cx| state(cx).toasts_running = false);
                break;
            }
        }
    })
    .detach();
}

pub(crate) fn next_toast(cx: &mut App) {
    cx.defer(|cx| {
        advance_toast(cx);
    });
}

fn advance_toast(cx: &mut App) -> bool {
    let s = state(cx);
    s.toast_turn += 1;
    let more = s.toasts.advance();
    if !more && let Some(shown) = s.notice.take() {
        notice::close(shown, cx);
    }
    refresh_toasts(cx);
    more
}

fn refresh_toasts(cx: &mut App) {
    if let Some(view) = state(cx).notice.as_ref().map(|n| n.view.clone()) {
        view.update(cx, |_, cx| cx.notify());
    }
}

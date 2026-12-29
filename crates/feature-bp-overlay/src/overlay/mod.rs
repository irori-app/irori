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
mod window;

#[cfg(any(target_os = "macos", windows))]
pub use hotkey::{GlobalShortcut, QUICK_LAUNCH_LABEL, register_quick_launch};
pub use notice::show_unlocks;
pub use window::take_foreground;

use std::rc::Rc;

use gpui_kit::{App, Global};
use irori_core::GameId;

use model::Toasts;

type ShowIrori = Rc<dyn Fn(&mut App)>;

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

/// Windows rebinds the foreground window against every controllable launch.
/// On other platforms no implicit shortcut may guess between two sessions.
pub(crate) fn drawer_hint(cx: &App) -> Option<GameId> {
    #[cfg(windows)]
    {
        cx.try_global::<irori_ui::Models>()?;
        irori_ui::activity::controlled(cx).into_iter().next()
    }
    #[cfg(not(windows))]
    running_game(cx)
}

/// Toggle the native drawer, falling back to full Big Picture when unavailable.
pub(crate) fn toggle_in_game_overlay(game: GameId, cx: &mut App) {
    irori_core::activity_metrics::mark("guide");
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

/// Switch from a running game straight to Big Picture: minimize/mute/cap the
/// game first, then raise Irori on `Route::BigPicture` (skipping splash and
/// opening Quick Access on `Resume <Game>`).
#[doc(hidden)]
pub fn switch_to_big_picture_from_game(game: GameId, cx: &mut App) {
    irori_ui_bigpicture::overlay_state::set_pending_ingame_return(true, cx);
    let b = irori_ui::backend(cx);
    let bg = b.clone();
    let minimize_task = b.spawn(async move {
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(900),
            bg.minimize_game_to_background(&game),
        )
        .await;
    });
    navigate_big_picture(cx);
    let show = state(cx).show_irori.clone();
    cx.spawn(async move |cx| {
        let _ = minimize_task.await;
        cx.update(|cx| {
            if let Some(show) = show {
                show(cx);
            }
            // Re-assert Big Picture after `show(cx)` in case tray restore recreated the window.
            navigate_big_picture(cx);
            for handle in cx.windows() {
                let _ = handle.update(cx, |_, window, _| {
                    window.activate_window();
                    window.refresh();
                });
            }
        });
    })
    .detach();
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

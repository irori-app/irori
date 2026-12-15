//! Passive in-game HUD toasts (achievement unlocks and volume indicator),
//! silent in-game shortcuts (screenshots, clips, mark moment, volume), and
//! switching directly between a running game and Irori Big Picture.
//!
//! Interactive in-game navigation lives exclusively in Big Picture itself
//! (toggled via `Select + Start` while a game is running), avoiding compositor
//! focus conflicts with fullscreen games and the Steam Overlay.

#[cfg(any(target_os = "macos", windows))]
mod hotkey;
pub(crate) mod level;
pub(crate) mod model;
mod notice;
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

/// What "Back to Irori" runs to raise or reopen the main window.
type ShowIrori = Rc<dyn Fn(&mut App)>;

#[derive(Default)]
struct OverlayState {
    show_irori: Option<ShowIrori>,
    /// Unlock notices queued over the running game so each shows once.
    toasts: Toasts,
    /// Passive achievement unlock card shown over the game.
    notice: Option<notice::Shown>,
    /// Whether the timer advancing unlock notices is running.
    toasts_running: bool,
    /// Counts notices put away, so a clicked notice does not cut the next short.
    toast_turn: u64,
    /// Set when switching to Big Picture from a running game so `BigPictureView`
    /// skips the startup splash and opens the Quick Access sidebar focused on
    /// `Resume <Game>`.
    pending_ingame_return: bool,
}

impl Global for OverlayState {}

fn state(cx: &mut App) -> &mut OverlayState {
    cx.default_global::<OverlayState>()
}

/// Register the shell callback that shows/raises Irori's main window.
/// Call once at startup.
pub fn install_show_irori(show: impl Fn(&mut App) + 'static, cx: &mut App) {
    state(cx).show_irori = Some(Rc::new(show));
}

/// Start global in-game keyboard shortcuts where the platform has them
/// (Windows/macOS). Call once after `irori_ui::init`.
pub(crate) fn install(cx: &mut App) {
    #[cfg(any(target_os = "macos", windows))]
    hotkey::install(cx);
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = cx;
}

/// In-game shortcut and toast preferences (`iroriOverlay`).
pub(crate) fn prefs(cx: &App) -> irori_core::settings::OverlayPrefs {
    cx.try_global::<irori_ui::Models>()
        .map(|m| m.settings.read(cx).app.overlay.clone())
        .unwrap_or_default()
}

/// The running game Irori started most recently.
pub(crate) fn running_game(cx: &App) -> Option<GameId> {
    let models = cx.try_global::<irori_ui::Models>()?;
    let backend = irori_ui::backend(cx);
    models
        .statuses
        .read(cx)
        .playing()
        .min_by_key(|id| backend.playing_for(id).unwrap_or_default())
        .cloned()
}

/// Mark this moment of `game`: capture a screenshot and add a journal note
/// placeholder, then emit a notice.
pub(crate) fn mark_moment(game: GameId, cx: &App) {
    use irori_core::{Notice, NoticeLevel};
    let backend = irori_ui::backend(cx);
    let b = backend.clone();
    backend.spawn(async move {
        let marked = b.mark_moment(&game).await;
        let title = marked.title.as_str();
        let notice = match &marked.capture {
            Ok(_) => Notice::new(NoticeLevel::Success, format!("Moment of {title} marked")).keys(
                "bigpicture.overlay.moment_marked",
                Some("bigpicture.overlay.moment_marked_message"),
                &[("title", title)],
            ),
            Err(e) => Notice::new(
                NoticeLevel::Warning,
                format!("Moment of {title} marked without a screenshot"),
            )
            .message(e.clone())
            .keys(
                "bigpicture.overlay.moment_no_screenshot",
                None,
                &[("title", title)],
            ),
        };
        b.bus.notice(notice.game(game));
    });
}

pub(crate) fn take_pending_ingame_return(cx: &mut App) -> bool {
    cx.has_global::<OverlayState>()
        && std::mem::take(&mut cx.global_mut::<OverlayState>().pending_ingame_return)
}

/// Switch from a running game straight to Irori Big Picture: minimize/mute/cap
/// the game in the background first (so fullscreen games/gamescope yield focus
/// cleanly), then raise Irori on `Route::BigPicture` without the startup splash
/// and open the Quick Access sidebar focused on `Resume <Game>`.
pub(crate) fn switch_to_big_picture_from_game(game: GameId, cx: &mut App) {
    state(cx).pending_ingame_return = true;
    let b = irori_ui::backend(cx);
    let bg = b.clone();
    let minimize_task = b.spawn(async move {
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(900),
            bg.minimize_game_to_background(&game),
        )
        .await;
    });
    if cx.has_global::<irori_ui::nav::NavigatorHandle>() {
        irori_ui::nav::navigate(irori_ui::Route::BigPicture, cx);
    }
    let show = state(cx).show_irori.clone();
    cx.spawn(async move |cx| {
        let _ = minimize_task.await;
        cx.update(|cx| {
            if let Some(show) = show {
                show(cx);
            }
            // Re-assert Big Picture AFTER `show(cx)`: when `minimizeOnLaunch`
            // hid Irori to the tray, `open_main_window` recreates the window on
            // `initial_route()` (`Route::Library`) unless we navigate here.
            if cx.has_global::<irori_ui::nav::NavigatorHandle>() {
                irori_ui::nav::navigate(irori_ui::Route::BigPicture, cx);
            }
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

/// The queued unlock notices, for `notice.rs`.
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

/// Dismiss the currently displayed unlock notice early (clicked).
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
    let card = state(cx).notice.as_ref().map(|n| n.view.clone());
    if let Some(view) = card {
        view.update(cx, |_, cx| cx.notify());
    }
}

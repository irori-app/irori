//! In-game overlay subsystem:
//! - Interactive Linux Wayland `wlr-layer-shell` Quick Access drawer ([`drawer`])
//!   with `KeyboardInteractivity::None` by default and single-owner `EVIOCGRAB`
//!   isolation via `InGameInputRouter`.
//! - Passive in-game HUD toasts (achievement unlocks and volume indicator),
//!   silent in-game shortcuts (screenshots, clips, mark moment, volume), and
//!   fallback switching to Big Picture on GNOME Wayland, X11, Windows, and macOS.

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

/// Destination tab/view when promoting from the in-game overlay drawer to full
/// Big Picture.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PendingBpDest {
    QuickAccess,
    Home,
    Library,
    Mods,
}

#[derive(Default)]
struct OverlayState {
    show_irori: Option<ShowIrori>,
    toasts: Toasts,
    notice: Option<notice::Shown>,
    toasts_running: bool,
    toast_turn: u64,
    pending_ingame_return: bool,
    /// Non-activating live in-game OSK window (Wayland layer-shell / X11 popup).
    live_osk: Option<osk::LiveOsk>,
    /// Set when the in-game OSK chord or Quick Access asks Big Picture to open
    /// the Compose & Send modal (`Overlay::GameOsk`).
    pending_compose_osk: bool,
    #[cfg(any(target_os = "linux", test))]
    pending_bp_dest: Option<PendingBpDest>,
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

/// Mark this moment of `game` (capture screenshot + journal note) and emit a notice.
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

pub(crate) fn request_compose_osk(cx: &mut App) {
    state(cx).pending_compose_osk = true;
}

pub(crate) fn take_pending_compose_osk(cx: &mut App) -> bool {
    cx.has_global::<OverlayState>()
        && std::mem::take(&mut cx.global_mut::<OverlayState>().pending_compose_osk)
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn take_pending_bp_dest(cx: &mut App) -> Option<PendingBpDest> {
    cx.has_global::<OverlayState>()
        .then(|| cx.global_mut::<OverlayState>().pending_bp_dest.take())
        .flatten()
}

/// Toggle the interactive Linux LayerShell overlay drawer over `game`, falling
/// back to full Big Picture on compositors/platforms without `wlr-layer-shell`
/// (GNOME Wayland, X11, Windows, macOS).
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
    state(cx).pending_bp_dest = Some(dest);
    switch_to_big_picture_from_game(game, cx);
}

/// Switch from a running game straight to Big Picture: minimize/mute/cap the
/// game first, then raise Irori on `Route::BigPicture` (skipping splash and
/// opening Quick Access on `Resume <Game>`).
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
    let nav_bp = |cx: &mut App| {
        if cx.has_global::<irori_ui::nav::NavigatorHandle>() {
            irori_ui::nav::navigate(irori_ui::Route::BigPicture, cx);
        }
    };
    nav_bp(cx);
    let show = state(cx).show_irori.clone();
    cx.spawn(async move |cx| {
        let _ = minimize_task.await;
        cx.update(|cx| {
            if let Some(show) = show {
                show(cx);
            }
            // Re-assert Big Picture after `show(cx)` in case tray restore recreated the window.
            nav_bp(cx);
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

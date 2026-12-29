//! "Back to the game": bring a running game's window to the front
//! (`Backend::focus_game_window`), and say so when the desktop can't or the
//! game has no window yet. The game page, the library, Big Picture and the
//! command palette all call this one function.

use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Window};
use irori_core::GameId;
use irori_services::game_window::Raised;

use crate::i18n::t;

/// Bring the running game `id`'s window to the front, telling the user in
/// `window` when that can't be done.
pub fn back_to_game(id: GameId, window: &mut Window, cx: &mut App) {
    let b = crate::backend(cx);
    let task = crate::run(cx, async move { b.resume_game_from_background(&id).await });
    window
        .spawn(cx, async move |cx| {
            let note = match task.await {
                Ok(Raised::Raised) => return,
                Ok(Raised::NoWindow) => Notification::info(t("ui.game_window.no_window")),
                Ok(Raised::Unsupported) => Notification::info(t("ui.game_window.unsupported")),
                Err(e) => Notification::error(format!("{e:#}")).title(t("ui.game_window.failed")),
            };
            let _ = cx.update(|window, cx| window.push_notification(note, cx));
        })
        .detach();
}

fn until_minute(elapsed: Duration) -> Duration {
    Duration::from_secs(60 - elapsed.as_secs() % 60)
        - Duration::from_nanos(u64::from(elapsed.subsec_nanos()))
}

/// One wakeup per displayed minute. The owner cancels by dropping the task.
/// Only a visible, active view can schedule another tick during render.
pub fn session_tick<T: 'static>(
    elapsed: Duration,
    clear: fn(&mut T),
    cx: &mut gpui_kit::Context<T>,
) -> gpui_kit::Task<()> {
    let delay = until_minute(elapsed);
    cx.spawn(async move |view, cx| {
        cx.background_executor().timer(delay).await;
        if view
            .update(cx, |view, cx| {
                clear(view);
                cx.notify();
            })
            .is_err()
        {
            tracing::trace!("session view closed before the next minute");
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_sleeps_until_a_real_minute_boundary() {
        assert_eq!(until_minute(Duration::ZERO), Duration::from_secs(60));
        assert_eq!(
            until_minute(Duration::from_millis(119_999)),
            Duration::from_millis(1)
        );
    }
}

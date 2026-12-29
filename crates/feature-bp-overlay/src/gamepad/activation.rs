//! Confirm and Alt can launch games. Neither a queued action from an old
//! focus nor a final burst of gameplay should activate a newly revealed tile.
use super::{App, Instant, game_running, routing};
use gpui_kit::Global;
use std::time::Duration;

const GAME_RETURN: Duration = Duration::from_millis(120);

#[derive(Default)]
struct Guard {
    boundary: Option<Instant>,
    hidden: bool,
    game_while_hidden: bool,
    returned: Option<Instant>,
}

impl Global for Guard {}

impl Guard {
    fn visibility(&mut self, hidden: bool, running: bool, now: Instant) {
        if self.hidden == hidden {
            return;
        }
        self.boundary = Some(now);
        self.hidden = hidden;
        if hidden {
            self.game_while_hidden = running;
            self.returned = None;
        } else {
            self.returned = (self.game_while_hidden || running).then_some(now);
            self.game_while_hidden = false;
        }
    }

    fn reject(&self, queued: Instant, big_picture: bool, overlay: bool) -> Option<&'static str> {
        if self.boundary.is_some_and(|at| queued < at) {
            return Some("pad_stale_focus");
        }
        if overlay {
            return None;
        }
        if self.hidden {
            return Some("pad_hidden");
        }
        // Compare producer time even if drawing the first frame took longer.
        if big_picture
            && self
                .returned
                .is_some_and(|at| queued.saturating_duration_since(at) < GAME_RETURN)
        {
            return Some("pad_game_return");
        }
        None
    }
}

pub(super) fn install(cx: &mut App) {
    if let Some(m) = cx.try_global::<irori_ui::Models>() {
        let statuses = m.statuses.clone();
        cx.observe(&statuses, |_, cx| {
            // A launcher may be minimized before the game is discovered.
            if cx
                .try_global::<Guard>()
                .is_some_and(|g| g.hidden && !g.game_while_hidden)
                && game_running(cx)
            {
                cx.default_global::<Guard>().game_while_hidden = true;
            }
        })
        .detach();
    }
}

pub(super) fn focus_changed(cx: &mut App) {
    cx.default_global::<Guard>().boundary = Some(Instant::now());
}

pub(super) fn visibility(hidden: bool, cx: &mut App) {
    let running = game_running(cx);
    cx.default_global::<Guard>()
        .visibility(hidden, running, Instant::now());
}

pub(super) fn accept(queued: Instant, cx: &App) -> bool {
    let Some(guard) = cx.try_global::<Guard>() else {
        return true;
    };
    let overlay = crate::overlay::drawer::is_open(cx) || crate::overlay::osk::is_open(cx);
    let reason = guard.reject(queued, !routing::in_desktop_mode(cx), overlay);
    if let Some(reason) = reason {
        irori_core::activity_metrics::mark(reason);
        false
    } else {
        true
    }
}

#[cfg(test)]
#[path = "activation_tests.rs"]
mod tests;

//! Full-screen splash shown while a game launches from Big Picture: the
//! game's hero art and logo cover the screen from the Play press until the
//! game is running.
//!
//! The splash follows the game's status, not its window (finding a game's
//! window needs polling and is impossible on GNOME and KDE Plasma under
//! Wayland). `Launching`, and the busy steps around it such as a save sync or
//! redistributables, keep it up. `Playing` keeps it too, counting the session
//! up, until Irori's window loses the screen to the game (an event, not a
//! poll), B skips it or the game ends; client-owned launches (Steam and
//! others) only reach `Playing` once the game's own process appears
//! (`irori_services` `games/watch_start.rs`). A status that ends without
//! `Playing` (cancelled, failed) closes it at once. The launch
//! task returns once the game is spawned (the session is followed in the
//! background), or with an error before or after any status was set; its
//! end is reported through [`BigPictureView::launch_task_finished`].
//!
//! B never cancels: once a store's client has the launch, the game opens
//! anyway and cancelling would only stop Irori following it. Cancelling
//! stays on the game page.
//!
//! Nothing runs while it is closed: its status subscription, session clock
//! and fade-out live in [`LaunchSplash`] and are dropped with it.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::{Bounds, Context, Pixels, SharedString, Subscription, Task};
use irori_core::big_picture_prefs::LaunchSplashLayout;
use irori_core::{GameId, GameInfo, GameStatus, StatusKind};
use irori_ui::models;
use irori_ui::style::reduce_motion;

use super::{BigPictureView, PageView};
use crate::text::status_with_percent;

mod motion;
mod render;

#[cfg(test)]
pub(crate) use motion::FADE_OUT;

/// Where a logo was last laid out, in window coordinates: the game page
/// notes its header logo here so the splash can glide it from there.
pub(crate) type LogoSpot = Rc<Cell<Option<Bounds<Pixels>>>>;

/// Numbers each splash, so its animations start over every time.
static OPENED: AtomicU64 = AtomicU64::new(0);

/// How often the session clock moves on.
const CLOCK_TICK: Duration = Duration::from_secs(1);

/// What the splash does after the game's status changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplashStep {
    Stay,
    /// The game runs: show the session clock until its window takes over.
    Playing,
    CloseNow,
}

/// The step for the game's current `status`. `seen_launch` is whether a busy
/// status was seen since Play: until the backend reports the launch, no
/// status (or one left over from an earlier operation) is expected.
pub(crate) fn next_step(status: Option<StatusKind>, seen_launch: bool) -> SplashStep {
    match status {
        Some(StatusKind::Playing) => SplashStep::Playing,
        Some(kind) if kind.is_busy() => SplashStep::Stay,
        _ if seen_launch => SplashStep::CloseNow,
        _ => SplashStep::Stay,
    }
}

/// The status line's words for the game's live `status`: the busy step it
/// is in (with its progress, when known, "Playing" once the game runs),
/// else "Launching".
pub(crate) fn status_line(status: Option<&GameStatus>) -> SharedString {
    match status {
        Some(s) if s.kind.is_busy() => {
            status_with_percent(s.kind, s.progress.as_ref().and_then(|p| p.percent))
        }
        _ => status_with_percent(StatusKind::Launching, None),
    }
}

/// How long the game has been running, as a clock: "0:07", "12:34",
/// "1:02:03".
pub(crate) fn session_clock(elapsed: Duration) -> SharedString {
    let secs = elapsed.as_secs();
    let (hours, minutes, seconds) = (secs / 3600, secs / 60 % 60, secs % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}").into()
    } else {
        format!("{minutes}:{seconds:02}").into()
    }
}

/// An open launch splash.
pub(crate) struct LaunchSplash {
    pub(crate) game: Arc<GameInfo>,
    /// Read once at Play, so the splash doesn't move while it is up.
    layout: LaunchSplashLayout,
    /// Keys the animations of this splash.
    number: u64,
    /// The page header's logo spot when Play was pressed there, for the
    /// glide. Kept live: the header can still settle after Play.
    logo_from: Option<LogoSpot>,
    /// Where the splash itself and its logo were laid out last frame.
    root_spot: LogoSpot,
    logo_spot: LogoSpot,
    seen_launch: bool,
    /// Moves the session clock on, once the game is `Playing`.
    clock: Option<Task<()>>,
    /// The fade-out, once the splash is on its way out.
    leaving: Option<Task<()>>,
    _statuses: Subscription,
}

impl LaunchSplash {
    /// Whether the splash is fading out: the launch is over for it.
    pub(crate) fn is_leaving(&self) -> bool {
        self.leaving.is_some()
    }

    /// Whether the game runs and the splash shows its session clock.
    pub(crate) fn is_playing(&self) -> bool {
        self.clock.is_some()
    }
}

impl BigPictureView {
    /// Cover the screen with `game`'s splash until its launch ends, unless
    /// the user turned the splash off.
    pub(super) fn open_launch_splash(&mut self, game: Arc<GameInfo>, cx: &mut Context<Self>) {
        let layout = models(cx).settings.read(cx).app.big_picture.launch_splash;
        if layout == LaunchSplashLayout::Off {
            return;
        }
        // Only the hero view shows the header logo the glide starts from.
        let logo_from = self
            .page
            .as_ref()
            .filter(|p| p.id == game.id() && p.view == PageView::Hero)
            .filter(|p| p.logo_spot.get().is_some())
            .map(|p| p.logo_spot.clone());
        let statuses = models(cx).statuses.clone();
        let subscription = cx.observe(&statuses, |this, _, cx| this.follow_launch_status(cx));
        self.launch_splash = Some(LaunchSplash {
            game,
            layout,
            number: OPENED.fetch_add(1, Ordering::Relaxed),
            logo_from,
            root_spot: LogoSpot::default(),
            logo_spot: LogoSpot::default(),
            seen_launch: false,
            clock: None,
            leaving: None,
            _statuses: subscription,
        });
        self.follow_launch_status(cx);
        cx.notify();
    }

    fn follow_launch_status(&mut self, cx: &mut Context<Self>) {
        let window_active = self.was_window_active;
        let Some(splash) = self.launch_splash.as_mut().filter(|s| !s.is_leaving()) else {
            return;
        };
        // The registry, not the status model: the model catches up through
        // batched events, and a native game is already `Playing` when its
        // launch task returns.
        let status = irori_ui::backend(cx)
            .statuses
            .get(&splash.game.id())
            .map(|s| s.kind);
        if status.is_some_and(StatusKind::is_busy) {
            splash.seen_launch = true;
        }
        match next_step(status, splash.seen_launch) {
            SplashStep::Stay => {}
            // Irori already lost the screen (to a launcher, then the game):
            // there is nothing left to cover.
            SplashStep::Playing if !window_active => self.close_launch_splash(cx),
            SplashStep::Playing => {
                if splash.clock.is_none() {
                    splash.clock = Some(cx.spawn(async move |this, cx| {
                        loop {
                            cx.background_executor().timer(CLOCK_TICK).await;
                            if this.update(cx, |_, cx| cx.notify()).is_err() {
                                break;
                            }
                        }
                    }));
                    cx.notify();
                }
            }
            SplashStep::CloseNow => self.close_launch_splash(cx),
        }
    }

    /// Fade the splash out, then drop it; at once with reduced motion.
    pub(super) fn close_launch_splash(&mut self, cx: &mut Context<Self>) {
        let animate = !reduce_motion(cx);
        let Some(splash) = self.launch_splash.as_mut().filter(|s| !s.is_leaving()) else {
            return;
        };
        if animate {
            splash.leaving = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(motion::FADE_OUT).await;
                if this
                    .update(cx, |this, cx| this.drop_launch_splash(cx))
                    .is_err()
                {
                    tracing::debug!("launch splash: Big Picture closed during the fade-out");
                }
            }));
        } else {
            self.launch_splash = None;
        }
        cx.notify();
    }

    fn drop_launch_splash(&mut self, cx: &mut Context<Self>) {
        if self.launch_splash.take().is_some() {
            cx.notify();
        }
    }

    /// Irori's window lost the screen. Once the game runs, that is the game
    /// taking over, and the splash is done.
    pub(super) fn launch_splash_lost_focus(&mut self, cx: &mut Context<Self>) {
        if self
            .launch_splash
            .as_ref()
            .is_some_and(LaunchSplash::is_playing)
        {
            self.close_launch_splash(cx);
        }
    }

    /// The launch task of `id` returned. A failure closes the splash. A
    /// success means the backend took the launch on: from now on a status
    /// that isn't busy means the launch is over (a game that ran briefly, or
    /// one no status follows, such as a browser app), and `Playing` or a
    /// launcher still starting the game keep following the rules above.
    pub(super) fn launch_task_finished(
        &mut self,
        id: &GameId,
        succeeded: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(splash) = self
            .launch_splash
            .as_mut()
            .filter(|splash| &splash.game.id() == id)
        else {
            return;
        };
        if succeeded {
            splash.seen_launch = true;
            self.follow_launch_status(cx);
        } else {
            self.close_launch_splash(cx);
        }
    }

    /// B on the splash: step aside and let the launch carry on.
    pub(super) fn skip_launch_splash(&mut self, cx: &mut Context<Self>) {
        if self
            .launch_splash
            .as_ref()
            .is_none_or(LaunchSplash::is_leaving)
        {
            return;
        }
        self.emit_cue(crate::nav_sound::Cue::Back, cx);
        self.close_launch_splash(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_the_backend_before_any_status_can_close_it() {
        assert_eq!(next_step(None, false), SplashStep::Stay);
        assert_eq!(next_step(Some(StatusKind::Done), false), SplashStep::Stay);
        assert_eq!(next_step(Some(StatusKind::Error), false), SplashStep::Stay);
    }

    #[test]
    fn busy_steps_before_the_game_keep_it_up() {
        for kind in [
            StatusKind::Launching,
            StatusKind::SyncingSaves,
            StatusKind::Redist,
            StatusKind::Winetricks,
        ] {
            assert_eq!(next_step(Some(kind), true), SplashStep::Stay, "{kind:?}");
        }
    }

    #[test]
    fn playing_keeps_it_up_with_the_session_clock() {
        assert_eq!(
            next_step(Some(StatusKind::Playing), false),
            SplashStep::Playing
        );
        assert_eq!(
            next_step(Some(StatusKind::Playing), true),
            SplashStep::Playing
        );
    }

    #[test]
    fn the_session_clock_reads_like_a_stopwatch() {
        let at = |secs| session_clock(Duration::from_secs(secs));
        assert_eq!(at(0), "0:00");
        assert_eq!(at(7), "0:07");
        assert_eq!(at(754), "12:34");
        assert_eq!(at(3723), "1:02:03");
        assert_eq!(at(36_000), "10:00:00");
    }

    #[test]
    fn the_status_line_names_the_step_under_way() {
        let id = GameId::new(irori_core::Runner::Gog, "a");
        let launching = status_line(None);
        assert_ne!(
            launching,
            status_line(Some(&GameStatus::new(id.clone(), StatusKind::Playing))),
            "a running game says so"
        );
        assert_eq!(
            launching,
            status_line(Some(&GameStatus::new(id.clone(), StatusKind::Error)))
        );
        let syncing = status_line(Some(&GameStatus::new(id.clone(), StatusKind::SyncingSaves)));
        assert_ne!(syncing, launching);
        let mut redist = GameStatus::new(id, StatusKind::Redist);
        let unknown = status_line(Some(&redist));
        redist.progress = Some(irori_core::InstallProgress {
            percent: Some(42.0),
            ..Default::default()
        });
        assert_ne!(status_line(Some(&redist)), unknown, "progress is shown");
    }

    #[test]
    fn a_launch_that_ends_without_playing_closes_it_at_once() {
        assert_eq!(next_step(None, true), SplashStep::CloseNow);
        assert_eq!(
            next_step(Some(StatusKind::Canceled), true),
            SplashStep::CloseNow
        );
        assert_eq!(
            next_step(Some(StatusKind::Error), true),
            SplashStep::CloseNow
        );
    }
}

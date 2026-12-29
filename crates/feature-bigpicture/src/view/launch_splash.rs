//! Full-screen splash shown while a game launches from Big Picture: the
//! game's hero art and logo cover the screen from the Play press until the
//! game is running.
//!
//! A running process can still be showing a temporary launcher. Keep the
//! splash through short focus changes and only finish the handoff while
//! Irori stays in the background. Tracked Wayland games need presentation
//! evidence. Elsewhere, sustained focus loss is the fallback.
//! The user can skip with B. The splash also closes when the game
//! ends or [`PLAYING_CAP`] passes; client-owned launches (Steam and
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
//! Nothing runs while it is closed: its status subscription, cap timer and
//! fade-out live in [`LaunchSplash`] and are dropped with it.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{AnyElement, Context, SharedString, Subscription, Task, Window};
use irori_core::big_picture_prefs::LaunchSplashLayout;
use irori_core::{GameId, GameInfo, GameStatus, StatusKind};
use irori_ui::models;
use irori_ui::style::reduce_motion;
pub(crate) use irori_ui_bigpicture::launch_splash::LogoSpot;
#[cfg(test)]
pub(super) use irori_ui_bigpicture::launch_splash::handoff::FOCUS_GRACE;
use irori_ui_bigpicture::launch_splash::render::{
    LaunchSplashRenderProps, render_launch_splash_view,
};
use irori_ui_bigpicture::launch_splash::{handoff, motion};

use super::{BigPictureView, Colors, PageView};
use crate::text::status_with_percent;

#[cfg(test)]
pub(crate) use motion::FADE_OUT;

/// Numbers each splash, so its animations start over every time.
static OPENED: AtomicU64 = AtomicU64::new(0);

/// How long the splash may wait for the game's window once the game is
/// `Playing`. A window always shows by then; the cap is for a system that
/// never says Irori lost the screen, where the splash would otherwise persist all session.
pub(crate) const PLAYING_CAP: Duration = Duration::from_secs(60);

/// Only say we are waiting for a window after sustained Playing.
const WINDOW_HINT: Duration = Duration::from_millis(2100);

/// What the splash does after the game's status changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplashStep {
    Stay,
    /// The game runs: stay until its window takes over.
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

/// Use the current step's percentage in its label and the reduced-motion
/// bar only. The animated rail spans the entire launch, across steps.
fn status_line(status: Option<&GameStatus>) -> (SharedString, Option<f32>) {
    let Some(s) = status.filter(|s| s.kind.is_busy() && s.kind != StatusKind::Playing) else {
        return (status_with_percent(StatusKind::Launching, None), None);
    };
    let percent = s
        .progress
        .as_ref()
        .and_then(|p| p.percent)
        .filter(|p| (0.0..=100.0).contains(p));
    (status_with_percent(s.kind, percent), percent)
}

/// An open launch splash.
pub(crate) struct LaunchSplash {
    pub(crate) game: Arc<GameInfo>,
    /// Read once at Play, so the splash doesn't move while it is up.
    layout: LaunchSplashLayout,
    /// Keys the animations of this splash.
    number: u64,
    opened_at: Instant,
    waiting_for_window: bool,
    /// The page header's logo spot when Play was pressed there, for the
    /// glide. Kept live: the header can still settle after Play.
    logo_from: Option<LogoSpot>,
    /// Where the splash itself and its logo were laid out last frame.
    root_spot: LogoSpot,
    logo_spot: LogoSpot,
    seen_launch: bool,
    /// Closes the splash after [`PLAYING_CAP`], once the game is `Playing`.
    playing: Option<Task<()>>,
    /// Scoped to one uninterrupted loss of focus. Dropping it cancels both waits.
    presentation: Option<Task<()>>,
    /// The fade-out, once the splash is on its way out.
    leaving: Option<Task<()>>,
    _statuses: Subscription,
}

impl LaunchSplash {
    /// Whether the splash is fading out: the launch is over for it.
    pub(crate) fn is_leaving(&self) -> bool {
        self.leaving.is_some()
    }

    /// Whether the game runs and the splash waits for its window.
    pub(crate) fn is_playing(&self) -> bool {
        self.playing.is_some()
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
            opened_at: Instant::now(),
            waiting_for_window: false,
            logo_from,
            root_spot: LogoSpot::default(),
            logo_spot: LogoSpot::default(),
            seen_launch: false,
            playing: None,
            presentation: None,
            leaving: None,
            _statuses: subscription,
        });
        self.follow_launch_status(cx);
        cx.notify();
    }

    fn follow_launch_status(&mut self, cx: &mut Context<Self>) {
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
            SplashStep::Stay => {
                splash.playing = None;
                splash.waiting_for_window = false;
                splash.presentation = None;
            }
            SplashStep::Playing => {
                if splash.playing.is_none() {
                    splash.playing = Some(cx.spawn(async move |this, cx| {
                        // Both deadlines are scoped to this Playing interval.
                        let cap = cx.background_executor().timer(PLAYING_CAP);
                        cx.background_executor().timer(WINDOW_HINT).await;
                        if this
                            .update(cx, |this, cx| {
                                if let Some(splash) =
                                    this.launch_splash.as_mut().filter(|s| !s.is_leaving())
                                {
                                    splash.waiting_for_window = true;
                                    if this.was_window_active {
                                        cx.notify();
                                    }
                                }
                            })
                            .is_err()
                        {
                            return;
                        }
                        cap.await;
                        if this
                            .update(cx, |this, cx| this.close_launch_splash(cx))
                            .is_err()
                        {
                            tracing::debug!("launch splash: Big Picture closed before the cap");
                        }
                    }));
                    self.sync_launch_handoff(cx);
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
        splash.presentation = None;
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
            self.drop_launch_splash(cx);
            return;
        }
        cx.notify();
    }

    fn drop_launch_splash(&mut self, cx: &mut Context<Self>) {
        if self.launch_splash.take().is_some() {
            if let Some(trim) = &mut self.hidden_trim {
                trim.splash_ended();
            }
            cx.notify();
        }
    }

    /// Focus can change before or after Playing. Both orders use the same
    /// cancellable wait. Returning to Irori resets it, even on a rapid re-blur.
    pub(super) fn sync_launch_handoff(&mut self, cx: &mut Context<Self>) {
        let Some(splash) = self.launch_splash.as_mut() else {
            return;
        };
        if self.was_window_active || !splash.is_playing() || splash.is_leaving() {
            splash.presentation = None;
            return;
        }
        if splash.presentation.is_some() {
            return;
        }
        let number = splash.number;
        let id = splash.game.id();
        let backend = irori_ui::backend(cx);
        let executor = cx.background_executor().clone();
        splash.presentation = Some(cx.spawn(async move |this, cx| {
            if !handoff::wait(&backend, &id, &executor).await {
                return;
            }
            this.update(cx, |this, cx| {
                if !this.was_window_active
                    && this
                        .launch_splash
                        .as_ref()
                        .is_some_and(|s| s.number == number && s.is_playing() && !s.is_leaving())
                {
                    irori_core::activity_metrics::mark("splash_handoff");
                    // Already behind the game. A fade would redraw the hidden
                    // surface and could leak into a subsequent Alt+Tab.
                    this.drop_launch_splash(cx);
                }
            })
            .ok();
        }));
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
    pub(in crate::view) fn render_launch_splash(
        &self,
        c: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let splash = self.launch_splash.as_ref()?;
        let (words, percent) = if splash.waiting_for_window {
            (irori_ui::i18n::t("bigpicture.launch_splash.waiting"), None)
        } else if splash.is_playing() {
            // The observer can confirm the process before batched UI events arrive.
            status_line(None)
        } else {
            status_line(models(cx).statuses.read(cx).get(&splash.game.id()))
        };
        let weak = cx.weak_entity();
        let on_skip = Rc::new(move |_window: &mut Window, cx: &mut gpui_kit::App| {
            if let Err(err) = weak.update(cx, |this, cx| this.skip_launch_splash(cx)) {
                tracing::debug!(?err, "launch splash skip dropped");
            }
        });
        let props = LaunchSplashRenderProps {
            game: &splash.game,
            layout: splash.layout,
            number: splash.number,
            elapsed: splash.opened_at.elapsed(),
            leaving: splash.is_leaving(),
            compact: self.metrics(window).compact,
            words,
            percent,
            process_started: splash.is_playing(),
            logo_from: splash.logo_from.as_ref(),
            logo_spot: &splash.logo_spot,
            root_spot: &splash.root_spot,
            image_cache: &self.image_cache,
            hero_image_cache: &self.hero_image_cache,
            on_skip,
        };
        Some(render_launch_splash_view(props, c, window, cx))
    }
}

#[cfg(test)]
mod tests;

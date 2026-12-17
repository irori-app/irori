//! Full-screen splash shown while a game launches from Big Picture: the
//! game's hero art and logo cover the screen from the Play press until the
//! game is running.
//!
//! The splash follows the game's status, not its window (finding a game's
//! window needs polling and is impossible on GNOME and KDE Plasma under
//! Wayland). `Launching`, and the busy steps around it such as a save sync or
//! redistributables, keep it up. `Playing` closes it after [`PLAYING_GRACE`],
//! so a launcher's window has time to give way to the game's; client-owned
//! launches (Steam and others) only reach `Playing` once the game's own
//! process appears (`irori_services` `games/watch_start.rs`). A status that
//! ends without `Playing` (cancelled, failed) closes it at once. The launch
//! task returns once the game is spawned (the session is followed in the
//! background), or with an error before or after any status was set; its
//! end is reported through [`BigPictureView::launch_task_finished`].
//!
//! Nothing runs while it is closed: its status subscription and grace timer
//! live in [`LaunchSplash`] and are dropped with it.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::StyledExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription,
    Task, Window, div, rems,
};
use irori_core::{GameId, GameInfo, StatusKind};
use irori_ui::components::{art_img, physical_width};
use irori_ui::models;
use irori_ui::style::visible_size;

use super::{BigPictureView, Colors};

/// How long the splash stays once the game is `Playing`, so the game's
/// window can appear before Big Picture shows through again.
pub(crate) const PLAYING_GRACE: Duration = Duration::from_millis(1500);
/// Height and widest extent of the game's logo, in rem.
const LOGO_H: f32 = 9.0;
const LOGO_MAX_W: f32 = 34.0;

/// What the splash does after the game's status changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplashStep {
    Stay,
    CloseAfterGrace,
    CloseNow,
}

/// The step for the game's current `status`. `seen_launch` is whether a busy
/// status was seen since Play: until the backend reports the launch, no
/// status (or one left over from an earlier operation) is expected.
pub(crate) fn next_step(status: Option<StatusKind>, seen_launch: bool) -> SplashStep {
    match status {
        Some(StatusKind::Playing) => SplashStep::CloseAfterGrace,
        Some(kind) if kind.is_busy() => SplashStep::Stay,
        _ if seen_launch => SplashStep::CloseNow,
        _ => SplashStep::Stay,
    }
}

/// An open launch splash.
pub(crate) struct LaunchSplash {
    pub(crate) game: Arc<GameInfo>,
    seen_launch: bool,
    /// The grace timer, once the game is `Playing`.
    closing: Option<Task<()>>,
    _statuses: Subscription,
}

impl BigPictureView {
    /// Cover the screen with `game`'s splash until its launch ends.
    pub(super) fn open_launch_splash(&mut self, game: Arc<GameInfo>, cx: &mut Context<Self>) {
        let statuses = models(cx).statuses.clone();
        let subscription = cx.observe(&statuses, |this, _, cx| this.follow_launch_status(cx));
        self.launch_splash = Some(LaunchSplash {
            game,
            seen_launch: false,
            closing: None,
            _statuses: subscription,
        });
        self.follow_launch_status(cx);
        cx.notify();
    }

    fn follow_launch_status(&mut self, cx: &mut Context<Self>) {
        let Some(splash) = self.launch_splash.as_mut() else {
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
            SplashStep::CloseAfterGrace => {
                if splash.closing.is_none() {
                    splash.closing = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(PLAYING_GRACE).await;
                        let _ = this.update(cx, |this, cx| this.close_launch_splash(cx));
                    }));
                }
            }
            SplashStep::CloseNow => self.close_launch_splash(cx),
        }
    }

    pub(super) fn close_launch_splash(&mut self, cx: &mut Context<Self>) {
        if self.launch_splash.take().is_some() {
            cx.notify();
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

    /// B on the splash: cancel the launch while it is being prepared; the
    /// cleared status then closes the splash. Past that point (the game is
    /// already `Playing`) there is nothing to cancel, so just step aside.
    pub(super) fn cancel_from_launch_splash(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.launch_splash.as_ref().map(|s| s.game.id()) else {
            return;
        };
        self.emit_cue(crate::nav_sound::Cue::Back, cx);
        if !irori_ui::backend(cx).cancel_launch(&id) {
            self.close_launch_splash(cx);
        }
    }

    pub(super) fn render_launch_splash(
        &self,
        c: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let game = &self.launch_splash.as_ref()?.game;
        // The page's backdrop asks for the hero art at this width, so the
        // splash reuses the copy already decoded for it.
        let art_width = (f32::from(visible_size(window).width) * window.scale_factor())
            .round()
            .clamp(640.0, 3840.0) as u32;
        let art = game
            .hero_art()
            .and_then(|url| art_img(url, art_width, false, cx));
        let logo = game
            .art_logo
            .as_deref()
            .filter(|url| !url.is_empty())
            .and_then(|url| art_img(url, physical_width(rems(LOGO_MAX_W), window), true, cx));
        let title = match logo {
            Some(logo) => logo
                .image_cache(&self.image_cache)
                .h(rems(LOGO_H))
                .max_w(rems(LOGO_MAX_W))
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None => div()
                .max_w(rems(LOGO_MAX_W))
                .text_center()
                .text_size(rems(3.2))
                .font_extrabold()
                .line_clamp(2)
                .text_color(c.foreground)
                .child(game.title.clone())
                .into_any_element(),
        };
        Some(
            div()
                .id("bp-launch-splash")
                .role(Role::Status)
                .aria_label(SharedString::from(game.title.clone()))
                .absolute()
                .inset_0()
                .size_full()
                .occlude()
                .bg(c.background)
                .when_some(art, |d, art| {
                    d.child(
                        art.image_cache(&self.hero_image_cache)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(title),
                )
                .into_any_element(),
        )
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
    fn playing_closes_it_after_the_grace_period() {
        assert_eq!(
            next_step(Some(StatusKind::Playing), false),
            SplashStep::CloseAfterGrace
        );
        assert_eq!(
            next_step(Some(StatusKind::Playing), true),
            SplashStep::CloseAfterGrace
        );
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

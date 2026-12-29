//! Merge an immediate keyboard shortcut into the first desktop presentation.
//! GPUI still dispatches input and rebuilds dirty keyboard routes normally.
use super::{AppShell, Context, Route, Window, navigator};
use gpui_kit::Task;
use irori_ui::surface::BackgroundSurface;
use std::time::Duration;

#[derive(Default)]
pub(super) struct Frames {
    hidden: bool,
    pending: Option<Task<()>>,
    surface: BackgroundSurface,
}

impl Frames {
    fn should_coalesce(&mut self, hidden: bool, desktop: bool) -> bool {
        let returning = std::mem::replace(&mut self.hidden, hidden);
        returning && !hidden && desktop
    }
}

impl AppShell {
    pub(super) fn game_surface_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_os = "linux") && self.resume.surface.frame() {
            // The last trim was for a running game. Recheck the session
            // before actually releasing anything in the delayed callback.
            self.sync_game_surface(true, window, cx);
        }
    }

    pub(super) fn sync_game_surface(
        &mut self,
        playing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !cfg!(target_os = "linux") {
            return;
        }
        let resumed = self
            .resume
            .surface
            .sync(playing, window, |window, mut delay| {
                cx.spawn_in(window, async move |this, cx| {
                    loop {
                        cx.background_executor().timer(delay).await;
                        let Ok(Some(remaining)) = this.update_in(cx, |this, window, cx| {
                            let surface = &mut this.resume.surface;
                            if let Some(remaining) = surface.retry_after() {
                                return Some(remaining);
                            }
                            let activity = irori_ui::backend(cx).activity.snapshot();
                            let playing = activity.entries().iter().any(|entry| entry.playing());
                            if surface.trim(playing, window) {
                                irori_core::activity_metrics::mark("game_surface_trim");
                            }
                            None
                        }) else {
                            break;
                        };
                        delay = remaining;
                    }
                })
            });
        if resumed {
            irori_core::activity_metrics::mark("game_surface_resume");
        }
    }

    pub(super) fn present_palette(&mut self, window: &mut Window, cx: &mut gpui_kit::App) {
        if self.resume.pending.take().is_some() {
            irori_ui::art::prioritize_command(window, cx);
            window.hold_hidden_frames(false);
        }
    }

    pub(super) fn on_frame_visibility(
        &mut self,
        hidden: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let desktop = !matches!(
            navigator(cx).read(cx).current(),
            Route::BigPicture | Route::Onboarding
        );
        // Dropping the previous task cancels a release after a rapid re-hide.
        self.resume.pending = None;
        if !self.resume.should_coalesce(hidden, desktop) {
            window.hold_hidden_frames(hidden);
            return;
        }
        // An expose can arrive a fraction of a millisecond before the keys.
        // Keep the existing hold for one short input burst, never a polling loop.
        self.resume.pending = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(6))
                .await;
            this.update_in(cx, |this, window, _| {
                this.resume.pending = None;
                if !this.resume.hidden {
                    window.hold_hidden_frames(false);
                }
            })
            .ok();
        }));
    }
}

#[cfg(test)]
#[path = "resume_tests.rs"]
mod tests;

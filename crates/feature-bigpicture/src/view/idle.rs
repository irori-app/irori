//! Big Picture's idle screen (`iroriBigPicture.idleMinutes`, `idleScreen`):
//! timer lifecycle and input handling live here, while the pure state machine
//! and fullscreen overlay renderer live in `irori_ui_bigpicture::idle`.

use std::rc::Rc;
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use gpui_kit::{AnyElement, Context, Task};
use irori_core::GameInfo;
use irori_core::big_picture_prefs::{BigPicturePrefs, IdleScreen};
use irori_ui::gamepad::GamepadInput;
use irori_ui::models;
use irori_ui_bigpicture::idle::render_idle_screen;
pub(super) use irori_ui_bigpicture::idle::{Next, SLIDE, next, step_slide};

use super::{BigPictureView, Colors};

/// The idle screen's state.
pub(super) struct Idle {
    last_input: Instant,
    pub(super) showing: bool,
    /// The slideshow's picture, counted up from when the screen showed.
    slide: usize,
    slides: Vec<Arc<GameInfo>>,
    task: Option<Task<()>>,
}

impl Idle {
    fn current(&self) -> Option<&GameInfo> {
        self.slides
            .get(self.slide.checked_rem(self.slides.len())?)
            .map(Arc::as_ref)
    }

    pub(super) fn suspend(&mut self) {
        self.task = None;
        self.showing = false;
        self.slides = Vec::new();
        self.last_input = Instant::now();
    }

    pub(super) fn new() -> Self {
        Self {
            last_input: Instant::now(),
            showing: false,
            slide: 0,
            slides: Vec::new(),
            task: None,
        }
    }
}

impl BigPictureView {
    fn idle_prefs(cx: &gpui_kit::App) -> BigPicturePrefs {
        models(cx).settings.read(cx).app.big_picture.clone()
    }

    // Materialize once on entry or a library revision, never in render.
    pub(super) fn sync_slides(&mut self, cx: &gpui_kit::App) {
        if !self.idle.showing || Self::idle_prefs(cx).idle_screen != IdleScreen::Slideshow {
            self.idle.slides = Vec::new();
            return;
        }
        let games = if self.tab == super::Tab::Home && !self.rows.is_empty() {
            self.rows
                .iter()
                .flat_map(|row| &row.games)
                .filter(|g| g.hero_art().is_some())
                .cloned()
                .collect()
        } else {
            let source = if self.library.games.is_empty() {
                &self.catalog.0.games[..]
            } else {
                &self.library.games[..]
            };
            source
                .iter()
                .filter(|g| {
                    g.hero_art().is_some() && !self.catalog.1.hidden.contains(&g.id().key())
                })
                .cloned()
                .collect()
        };
        self.idle.slides = games;
    }

    /// Handle controller/keyboard input while the idle screen is visible.
    /// In Slideshow mode, `Left`/`Right`/`LB`/`RB` browse slides, `Confirm`
    /// wakes and opens the displayed game's page, and `Back`/anything else
    /// wakes without changing selection.
    pub(super) fn handle_idle_input(
        &mut self,
        input: GamepadInput,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.idle.showing {
            return false;
        }
        if Self::idle_prefs(cx).idle_screen == IdleScreen::Slideshow {
            let games = &self.idle.slides;
            match input {
                GamepadInput::Left
                | GamepadInput::PrevPage
                | GamepadInput::Right
                | GamepadInput::NextPage
                    if !games.is_empty() =>
                {
                    let forward = matches!(input, GamepadInput::Right | GamepadInput::NextPage);
                    self.idle.slide = step_slide(self.idle.slide, games.len(), forward);
                    self.idle.last_input = Instant::now();
                    self.schedule_idle(cx);
                    crate::nav_sound::play(crate::nav_sound::Cue::Move, cx);
                    cx.notify();
                    return true;
                }
                GamepadInput::Confirm if !games.is_empty() => {
                    let game = games[self.idle.slide % games.len()].clone();
                    self.note_input(cx);
                    crate::nav_sound::play(crate::nav_sound::Cue::Confirm, cx);
                    self.open_page(game.id(), cx);
                    return true;
                }
                _ => {}
            }
        }
        self.note_input(cx);
        true
    }

    /// Note input. Returns whether it woke Big Picture from the idle screen
    /// (the input is then spent).
    pub(super) fn note_input(&mut self, cx: &mut Context<Self>) -> bool {
        self.idle.last_input = Instant::now();
        irori_ui::ambient_media::note_activity(cx);
        crate::nav_sound::warm(cx);
        let woke = std::mem::take(&mut self.idle.showing);
        if woke {
            self.idle.slides = Vec::new();
            cx.notify();
        }
        if woke || self.idle.task.is_none() {
            self.schedule_idle(cx);
        }
        woke
    }

    /// Start the timer, or stop it when the idle screen is off.
    pub(super) fn schedule_idle(&mut self, cx: &mut Context<Self>) {
        if self.hidden || Self::idle_prefs(cx).idle_after().is_none() {
            let showing = self.idle.showing;
            self.idle.suspend();
            if showing {
                cx.notify();
            }
            return;
        }
        self.idle.task = Some(cx.spawn(async move |this, cx| {
            loop {
                let step = this.update(cx, |this, cx| {
                    let prefs = Self::idle_prefs(cx);
                    let step = next(
                        prefs.idle_after(),
                        this.idle.showing,
                        prefs.idle_screen,
                        this.idle.last_input,
                        Instant::now(),
                    );
                    match step {
                        Next::Show => {
                            this.idle.showing = true;
                            this.idle.slide = 0;
                            this.sync_slides(cx);
                            cx.notify();
                        }
                        Next::Slide => {
                            this.idle.slide = this.idle.slide.wrapping_add(1);
                            cx.notify();
                        }
                        Next::Stop | Next::Wait(_) => {}
                    }
                    step
                });
                let wait = match step {
                    Ok(Next::Wait(wait)) => wait,
                    Ok(Next::Show) | Ok(Next::Slide) => SLIDE,
                    Ok(Next::Stop) | Err(_) => break,
                };
                cx.background_executor().timer(wait).await;
            }
        }));
    }

    /// The idle screen over everything, while it shows.
    pub(super) fn render_idle(&self, c: Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.idle.showing {
            return None;
        }
        let weak = cx.weak_entity();
        let on_wake = Rc::new(
            move |_window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
                if let Err(err) = weak.update(cx, |this, cx| {
                    this.note_input(cx);
                }) {
                    tracing::debug!(?err, "bp idle wake dropped after view drop");
                }
            },
        );
        Some(render_idle_screen(self.idle.current(), c, on_wake, cx))
    }
}

#[cfg(test)]
mod tests;

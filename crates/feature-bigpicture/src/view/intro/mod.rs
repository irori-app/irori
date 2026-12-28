//! Big Picture startup splash animation lifecycle (`BigPictureView` wiring);
//! pure texture decoding and frame rendering live in `irori_ui_bigpicture::intro`.

use std::time::{Duration, Instant};

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, AnyWindowHandle, App, Context,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, Styled as _, Task, Window,
    div, rgb,
};
use irori_core::big_picture_prefs::StartupIntroMode;
use irori_ui::gamepad::GamepadInput;
use irori_ui::models;
pub(super) use irori_ui_bigpicture::intro::FULL_DURATION;
use irori_ui_bigpicture::intro::{IntroAssets, render_full_frame, render_reduced_frame};

use super::BigPictureView;
use crate::nav_sound::{self, IntroAudioHandle};

/// Short pure-black lead-in so Wayland/X11 fullscreen transitions settle while
/// PNG textures and cold audio prepare off the UI thread.
const FULLSCREEN_LEAD_IN: Duration = Duration::from_millis(180);
/// Minimum visible splash playback before user input can dismiss it, so a
/// Guide/Home button bounce, secondary HID key, or stick nudge right after
/// opening Big Picture never cancels the boot logo.
const SKIP_GRACE_PERIOD: Duration = Duration::from_millis(450);
/// Shortened fade-only duration under `reduce_motion`.
const REDUCED_DURATION: Duration = Duration::from_millis(900);

enum IntroPhase {
    LeadIn,
    Playing {
        generation: u64,
        started_at: Instant,
        assets: IntroAssets,
    },
}

/// Active startup splash state. Evicts GPU textures and stops any playing
/// boot jingle when dismissed, finished, or when Big Picture closes.
pub(crate) struct IntroState {
    window_handle: AnyWindowHandle,
    duration: Duration,
    reduced: bool,
    phase: IntroPhase,
    audio: Option<IntroAudioHandle>,
    _task: Task<()>,
}

impl IntroState {
    pub(crate) fn can_skip(&self, now: Instant) -> bool {
        match &self.phase {
            IntroPhase::LeadIn => false,
            IntroPhase::Playing { started_at, .. } => {
                now.saturating_duration_since(*started_at) >= SKIP_GRACE_PERIOD
            }
        }
    }

    pub(crate) fn cleanup(mut self, cx: &mut App) {
        if let Some(audio) = self.audio.as_mut() {
            audio.stop();
        }
        if let IntroPhase::Playing { assets, .. } = self.phase {
            let (all, wordmark) = (assets.all(), assets.wordmark);
            if self
                .window_handle
                .update(cx, |_, window, cx| {
                    for image in all.iter().cloned() {
                        cx.drop_image(image, Some(window));
                    }
                })
                .is_err()
            {
                for image in all {
                    cx.drop_image(image, None);
                }
            }
            irori_ui::art::drop_image_asset_in(wordmark, self.window_handle, cx);
        }
    }
}

/// Pure trigger predicate: play on fresh Big Picture entry when enabled and no
/// game is currently running (e.g. returning from a minimized game session).
pub(crate) fn should_play_startup_intro(mode: StartupIntroMode, running_games: usize) -> bool {
    mode != StartupIntroMode::Off && running_games == 0
}

/// Deliberate controller buttons allowed to skip the startup splash once past
/// [`SKIP_GRACE_PERIOD`]. Excludes `Guide` (the Home button used to open Big
/// Picture) and directional/shoulder inputs so thumb bumps never skip the logo.
pub(super) fn is_skip_gamepad_input(input: GamepadInput) -> bool {
    use GamepadInput::*;
    matches!(input, Confirm | Back | Alt | Search | Menu)
}

/// Deliberate keyboard presses allowed to skip the startup splash. Ignores
/// controller-synthesized `f24` pointer-hide events, auto-repeat held keys,
/// modifier chords, and OS/HID Home keys emitted by controller Guide buttons.
pub(super) fn is_skip_key(event: &KeyDownEvent) -> bool {
    let m = event.keystroke.modifiers;
    if irori_ui_bigpicture::gamepad_ext::is_synthesizing()
        || event.is_held
        || m.control
        || m.alt
        || m.platform
        || m.function
    {
        return false;
    }
    let key = event.keystroke.key.as_str();
    let ignored = ["f24", "home", "super", "meta"]
        .iter()
        .any(|k| key.eq_ignore_ascii_case(k))
        || key.to_ascii_lowercase().starts_with("xf86");
    !ignored
        && (matches!(key, "escape" | "enter" | "space" | "backspace" | "tab")
            || key.chars().count() == 1)
}

fn next_generation() -> u64 {
    static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl BigPictureView {
    /// Start the startup splash + boot jingle on fresh Big Picture entry.
    pub(super) fn start_intro(&mut self, window: &Window, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let prefs = models(cx).settings.read(cx).app.big_picture.clone();
        let running = irori_ui::backend(cx).activity.snapshot().entries().len();
        if !should_play_startup_intro(prefs.startup_intro, running) {
            return;
        }
        if matches!(
            prefs.startup_intro,
            StartupIntroMode::VoiceAndChime | StartupIntroMode::ChimeOnly
        ) {
            irori_ui::audio::warm_cues();
        }
        self.begin_intro(
            prefs.startup_intro,
            prefs.sound_volume,
            window.window_handle(),
            true,
            cx,
        );
    }

    #[cfg(test)]
    pub(crate) fn start_intro_for_test(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.begin_intro(
            StartupIntroMode::VisualOnly,
            40,
            window.window_handle(),
            false,
            cx,
        );
    }

    #[cfg(test)]
    pub(crate) fn start_intro_lead_in_for_test(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.begin_intro(
            StartupIntroMode::VisualOnly,
            40,
            window.window_handle(),
            true,
            cx,
        );
    }

    fn begin_intro(
        &mut self,
        mode: StartupIntroMode,
        volume: u32,
        window_handle: AnyWindowHandle,
        with_lead_in: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(old) = self.intro.take() {
            old.cleanup(cx);
        }
        let reduced = models(cx).settings.read(cx).app.ui.reduce_motion;
        let duration = if reduced {
            REDUCED_DURATION
        } else {
            FULL_DURATION
        };
        let backend = irori_ui::backend(cx);

        let phase = if with_lead_in {
            IntroPhase::LeadIn
        } else {
            let Some(assets) = IntroAssets::decode() else {
                return;
            };
            IntroPhase::Playing {
                generation: next_generation(),
                started_at: Instant::now() - SKIP_GRACE_PERIOD,
                assets,
            }
        };

        let task = cx.spawn(async move |this, cx| {
            if with_lead_in {
                let (prep_tx, prep_rx) = futures::channel::oneshot::channel();
                let prep_backend = backend.clone();
                backend.spawn(async move {
                    let decode_backend = prep_backend.clone();
                    let decode_fut = decode_backend.spawn_blocking(IntroAssets::decode);
                    let audio_fut = nav_sound::prepare_intro_path(mode, volume, prep_backend);
                    let (decoded, audio_path) = futures::future::join(decode_fut, audio_fut).await;
                    let assets = decoded.ok().flatten();
                    if prep_tx.send((assets, audio_path)).is_err() {
                        tracing::debug!("intro prep receiver dropped before decode finished");
                    }
                });
                let ((), prepared) = futures::future::join(
                    cx.background_executor().timer(FULLSCREEN_LEAD_IN),
                    prep_rx,
                )
                .await;
                let Ok((Some(assets), ready_path)) = prepared else {
                    if let Err(err) = this.update(cx, |this, cx| this.finish_intro(cx)) {
                        tracing::debug!(?err, "intro finish dropped");
                    }
                    return;
                };
                let started = this.update(cx, |this, cx| {
                    let Some(state) = this.intro.as_mut() else {
                        return false;
                    };
                    state.phase = IntroPhase::Playing {
                        generation: next_generation(),
                        started_at: Instant::now(),
                        assets,
                    };
                    if let Some(path) = ready_path {
                        state.audio = nav_sound::play_prepared_intro(path, cx);
                    }
                    cx.notify();
                    true
                });
                if !matches!(started, Ok(true)) {
                    return;
                }
            }
            cx.background_executor().timer(duration).await;
            if let Err(err) = this.update(cx, |this, cx| {
                this.finish_intro(cx);
            }) {
                tracing::debug!(?err, "intro timer completion dropped");
            }
        });

        self.intro = Some(IntroState {
            window_handle,
            duration,
            reduced,
            phase,
            audio: None,
            _task: task,
        });
        irori_ui::ambient_media::set_intro_active(true, cx);
    }

    fn finish_intro(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.intro.take() {
            state.cleanup(cx);
            irori_ui::ambient_media::set_intro_active(false, cx);
            cx.notify();
        }
    }

    pub(super) fn try_skip_intro(&mut self, cx: &mut Context<Self>) {
        if self
            .intro
            .as_ref()
            .is_some_and(|state| state.can_skip(Instant::now()))
        {
            self.finish_intro(cx);
        }
    }

    pub(super) fn on_key_down_during_intro(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.intro.is_none() {
            return;
        }
        if is_skip_key(event) {
            self.try_skip_intro(cx);
        }
        if !irori_ui_bigpicture::gamepad_ext::is_synthesizing() {
            cx.stop_propagation();
        }
    }

    pub(super) fn render_intro(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.intro.as_ref()?;
        let vh = f32::from(irori_ui::style::visible_size(window).height).max(480.0);
        let rem_px = f32::from(window.rem_size()).max(12.0);
        let mark_size = (vh * 0.26).clamp(230.0, 345.0);
        let root = div()
            .id("bp-startup-intro-root")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .bg(rgb(0x000000))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.try_skip_intro(cx);
                }),
            );

        match &state.phase {
            IntroPhase::LeadIn => Some(root.into_any_element()),
            IntroPhase::Playing {
                generation, assets, ..
            } => {
                let duration = state.duration;
                let reduced = state.reduced;
                let assets = assets.clone();
                let anim_id =
                    gpui_kit::ElementId::NamedInteger("bp-startup-intro".into(), *generation);
                Some(
                    root.with_animation(anim_id, Animation::new(duration), move |el, t| {
                        if reduced {
                            render_reduced_frame(el, &assets, mark_size, rem_px, t)
                        } else {
                            render_full_frame(el, &assets, mark_size, vh, rem_px, t)
                        }
                    })
                    .into_any_element(),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests;

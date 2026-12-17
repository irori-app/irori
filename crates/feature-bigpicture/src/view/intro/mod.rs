//! Big Picture startup splash animation (2.8s after a 180ms fullscreen settle
//! lead-in): pure deep-black canvas, official pixel-art sword plunging into the
//! smoldering logs right on the sword-sheath lock sound, smooth radial hearth
//! bloom and Steam-style amber rings centered on the exact blade-meets-logs
//! impact point, 8-frame upward-wave pixel-art bonfire ignition and loop,
//! delicate glowing micro-embers, `irori` wordmark reveal, and crossfade into Home.
//!
//! All 12 frames and radial glow textures are pre-decoded off the UI thread into
//! BGRA `Arc<RenderImage>` during the 180ms fullscreen lead-in so GPUI renders
//! every single frame synchronously with zero async-decode blinking, then drops
//! all GPU textures cleanly via `cx.drop_image` once finished or skipped.

mod assets;

use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, AnyWindowHandle, App, Context, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _,
    RenderImage, Styled as _, Task, Window, div, img, px, rems, rgb,
};
use irori_core::big_picture_prefs::StartupIntroMode;
use irori_ui::models;

use self::assets::{IntroAssets, WORDMARK_ASPECT};
use super::BigPictureView;
use crate::gamepad::GamepadInput;
use crate::nav_sound::{self, IntroAudioHandle};

/// Short pure-black lead-in so Wayland/X11 fullscreen transitions settle while
/// PNG textures and cold audio prepare off the UI thread.
const FULLSCREEN_LEAD_IN: Duration = Duration::from_millis(180);
/// Minimum visible splash playback before user input can dismiss it, so a
/// Guide/Home button bounce, secondary HID key, or stick nudge right after
/// opening Big Picture never cancels the boot logo.
const SKIP_GRACE_PERIOD: Duration = Duration::from_millis(450);
/// Full startup splash animation duration (`<= 3s`).
pub(super) const FULL_DURATION: Duration = Duration::from_millis(2800);
/// Shortened fade-only duration under `reduce_motion`.
const REDUCED_DURATION: Duration = Duration::from_millis(900);
/// Fraction of [`FULL_DURATION`] when the sword locks into the logs (`0.465s / 2.80s`,
/// compensating ~35 ms PipeWire stream open latency so visual strike and steel lock align).
pub(super) const IMPACT_T: f32 = 0.166;
/// Pixel-art bonfire loop cadence in frames per second after ignition (8-frame upward wave).
pub(super) const FIRE_FPS: f32 = 12.0;

enum IntroPhase {
    /// Pure deep-black screen while fullscreen settles, PNG frames decode off
    /// the UI thread, and cold audio prepares.
    LeadIn,
    /// Active GPUI animation clock synchronized with audio start and ready
    /// `RenderImage` frames (zero async decode blanking).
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
            let all = assets.all();
            let wordmark = assets.wordmark;
            let dropped = self
                .window_handle
                .update(cx, |_, window, cx| {
                    for image in all.iter().cloned() {
                        cx.drop_image(image, Some(window));
                    }
                })
                .is_ok();
            if !dropped {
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
    matches!(
        input,
        GamepadInput::Confirm
            | GamepadInput::Back
            | GamepadInput::Alt
            | GamepadInput::Search
            | GamepadInput::Menu
    )
}

/// Deliberate keyboard presses allowed to skip the startup splash. Ignores
/// controller-synthesized `f24` pointer-hide events, auto-repeat held keys,
/// modifier chords, and OS/HID Home keys emitted by controller Guide buttons.
pub(super) fn is_skip_key(event: &KeyDownEvent) -> bool {
    if crate::gamepad::is_synthesizing() || event.is_held {
        return false;
    }
    let m = event.keystroke.modifiers;
    if m.control || m.alt || m.platform || m.function {
        return false;
    }
    let key = event.keystroke.key.as_str();
    if key.eq_ignore_ascii_case("f24")
        || key.eq_ignore_ascii_case("home")
        || key.eq_ignore_ascii_case("super")
        || key.eq_ignore_ascii_case("meta")
        || key.to_ascii_lowercase().starts_with("xf86")
    {
        return false;
    }
    matches!(key, "escape" | "enter" | "space" | "backspace" | "tab") || key.chars().count() == 1
}

fn next_generation() -> u64 {
    static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn seg(t: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return if t >= end { 1.0 } else { 0.0 };
    }
    clamp01((t - start) / (end - start))
}

fn ease_out_quint(u: f32) -> f32 {
    let x = 1.0 - clamp01(u);
    1.0 - x * x * x * x * x
}

fn ease_in_cubic(u: f32) -> f32 {
    let x = clamp01(u);
    x * x * x
}

fn ease_in_out_cubic(u: f32) -> f32 {
    let x = clamp01(u);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

fn lerp_rgb(a: u32, b: u32, u: f32) -> Hsla {
    let u = clamp01(u);
    let mix = |shift: u32| -> u32 {
        let ca = ((a >> shift) & 0xff) as f32;
        let cb = ((b >> shift) & 0xff) as f32;
        (ca + (cb - ca) * u).round().clamp(0.0, 255.0) as u32
    };
    rgb((mix(16) << 16) | (mix(8) << 8) | mix(0)).into()
}

/// Multi-wave glowing micro-embers rising from the bonfire after impact:
/// `(x_frac, y_frac, delay, life, drift_x, rise_px, sway_amp, sway_freq, size_px, hot_hex, cool_hex)`.
type EmberRow = (f32, f32, f32, f32, f32, f32, f32, f32, f32, u32, u32);

#[rustfmt::skip]
const EMBERS: [EmberRow; 14] = [
    (0.44, 0.78, 0.168, 0.34, -44.0, 132.0,  7.0, 1.2, 4.2, 0xfff3b0, 0xfc6c24),
    (0.56, 0.78, 0.168, 0.36,  48.0, 146.0, -8.0, 1.3, 4.2, 0xfff3b0, 0xfc8418),
    (0.38, 0.74, 0.172, 0.30, -26.0, 108.0,  5.0, 1.5, 3.4, 0xfcea6c, 0xfc5430),
    (0.62, 0.74, 0.174, 0.32,  30.0, 118.0, -6.0, 1.4, 3.4, 0xfcd21e, 0xd82a54),
    (0.50, 0.72, 0.180, 0.42,  10.0, 174.0, 11.0, 1.8, 3.8, 0xfff6c4, 0xfc6c24),
    (0.31, 0.66, 0.205, 0.48, -14.0, 158.0, 14.0, 1.6, 3.4, 0xfcd21e, 0xfc5430),
    (0.67, 0.58, 0.225, 0.50,  18.0, 168.0,-15.0, 1.5, 3.8, 0xfcea6c, 0xfc6c24),
    (0.24, 0.62, 0.260, 0.46, -18.0, 138.0, 12.0, 1.9, 3.0, 0xfca80c, 0xc82452),
    (0.58, 0.54, 0.295, 0.48,  12.0, 162.0,-11.0, 1.7, 3.4, 0xfff3b0, 0xfc6c24),
    (0.41, 0.60, 0.340, 0.46,  -8.0, 148.0, 13.0, 1.5, 3.0, 0xfcd21e, 0xfc5430),
    (0.73, 0.62, 0.380, 0.44,  20.0, 142.0,-12.0, 1.8, 3.0, 0xfc8418, 0xc82452),
    (0.35, 0.58, 0.430, 0.42, -10.0, 152.0, 10.0, 1.6, 3.4, 0xfcea6c, 0xfc6c24),
    (0.63, 0.50, 0.480, 0.40,  14.0, 144.0,-13.0, 1.7, 3.0, 0xfcd21e, 0xfc5430),
    (0.48, 0.56, 0.530, 0.36,  -6.0, 136.0,  9.0, 2.0, 2.5, 0xfff3b0, 0xd82a54),
];

impl BigPictureView {
    /// Start the startup splash + boot jingle on fresh Big Picture entry.
    pub(super) fn start_intro(&mut self, window: &Window, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let prefs = models(cx).settings.read(cx).app.big_picture.clone();
        let running = irori_ui::backend(cx).running_games().len();
        if !should_play_startup_intro(prefs.startup_intro, running) {
            return;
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
                // Test-only immediate mode starts past the grace period so skip tests stay instant.
                started_at: Instant::now() - SKIP_GRACE_PERIOD,
                assets,
            }
        };

        let task = cx.spawn(async move |this, cx| {
            if with_lead_in {
                // Concurrently wait 180ms for fullscreen settle, pre-decode all
                // 10 PNGs + 2 radial glows into GPU-ready BGRA RenderImages, and
                // prepare any cold audio cache so playback starts with zero blink.
                let (prep_tx, prep_rx) = futures::channel::oneshot::channel();
                let prep_backend = backend.clone();
                backend.spawn(async move {
                    let decode_backend = prep_backend.clone();
                    let decode_fut = decode_backend.spawn_blocking(IntroAssets::decode);
                    let audio_fut = nav_sound::prepare_intro_path(mode, volume, prep_backend);
                    let (decoded, audio_path) = futures::future::join(decode_fut, audio_fut).await;
                    let assets = decoded.ok().flatten();
                    let _ = prep_tx.send((assets, audio_path));
                });
                let ((), prepared) = futures::future::join(
                    cx.background_executor().timer(FULLSCREEN_LEAD_IN),
                    prep_rx,
                )
                .await;
                let Ok((Some(assets), ready_path)) = prepared else {
                    let _ = this.update(cx, |this, cx| this.finish_intro(cx));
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
            let _ = this.update(cx, |this, cx| {
                this.finish_intro(cx);
            });
        });

        self.intro = Some(IntroState {
            window_handle,
            duration,
            reduced,
            phase,
            audio: None,
            _task: task,
        });
    }

    fn finish_intro(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.intro.take() {
            state.cleanup(cx);
            cx.notify();
        }
    }

    /// Skip the startup splash if it is visible past the anti-bounce grace period.
    pub(super) fn try_skip_intro(&mut self, cx: &mut Context<Self>) {
        if self
            .intro
            .as_ref()
            .is_some_and(|state| state.can_skip(Instant::now()))
        {
            self.finish_intro(cx);
        }
    }

    /// Keyboard input while the startup splash shows: deliberate keys skip
    /// it, and nothing reaches the views beneath (keys the gamepad layer
    /// synthesizes still pass, to be handled as controller input).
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
        if !crate::gamepad::is_synthesizing() {
            cx.stop_propagation();
        }
    }

    pub(super) fn render_intro(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.intro.as_ref()?;
        let vh = f32::from(window.viewport_size().height).max(480.0);
        let rem_px = f32::from(window.rem_size()).max(12.0);
        // Console sweet-spot (~26% of screen height, 230..345 px): prominent without
        // magnifying individual pixel-art blocks too far on 1440p/4K displays.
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

fn lcd_wordmark(wordmark_rems: gpui_kit::Rems, assets: &IntroAssets) -> gpui_kit::Img {
    img(assets.wordmark.clone())
        .h(wordmark_rems)
        .w(wordmark_rems * WORDMARK_ASPECT)
        .flex_shrink_0()
}

fn render_reduced_frame(
    el: gpui_kit::Stateful<gpui_kit::Div>,
    assets: &IntroAssets,
    mark_size: f32,
    rem_px: f32,
    t: f32,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let fade_in = ease_out_quint(seg(t, 0.0, 0.28));
    let fade_out = 1.0 - ease_in_out_cubic(seg(t, 0.72, 1.0));
    let alpha = clamp01(fade_in * fade_out);
    let wordmark_rems = rems((mark_size * 0.285) / rem_px);

    el.opacity(fade_out).child(
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(mark_size * 0.09))
            .opacity(alpha)
            .child(img(assets.fire[0].clone()).size(px(mark_size)))
            .child(lcd_wordmark(wordmark_rems, assets)),
    )
}

/// Render a radial-gradient `RenderImage` inset by 6 px inside an
/// `overflow_hidden` circle so GPUI's texture-atlas UV borders (`0.0`/`1.0`)
/// are never sampled on screen (eliminating 1 px edge hairlines on all 4 sides).
fn clipped_radial(
    image: Arc<RenderImage>,
    cx: f32,
    cy: f32,
    size: f32,
    alpha: f32,
) -> gpui_kit::Div {
    let inset = 6.0;
    let vis = (size - inset * 2.0).max(1.0);
    div()
        .absolute()
        .left(px(cx - vis * 0.5))
        .top(px(cy - vis * 0.5))
        .w(px(vis))
        .h(px(vis))
        .rounded_full()
        .overflow_hidden()
        .child(
            img(image)
                .absolute()
                .left(px(-inset))
                .top(px(-inset))
                .w(px(size))
                .h(px(size))
                .opacity(alpha),
        )
}

fn render_full_frame(
    el: gpui_kit::Stateful<gpui_kit::Div>,
    assets: &IntroAssets,
    mark_size: f32,
    vh: f32,
    rem_px: f32,
    t: f32,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let exit_alpha = 1.0 - ease_in_out_cubic(seg(t, 0.82, 1.0));
    let scale = mark_size / 212.0;
    let impact_x: f32 = mark_size * 0.50;
    let impact_y: f32 = mark_size * 0.78;

    let logs_alpha = ease_out_quint(seg(t, 0.0, 0.07));
    let impact_u = seg(t, IMPACT_T, IMPACT_T + 0.07);
    let impact_recoil = if t >= IMPACT_T && impact_u < 1.0 {
        (impact_u * std::f32::consts::PI).sin() * (1.0 - impact_u) * 4.5 * scale
    } else {
        0.0
    };

    let plunge_u = seg(t, 0.01, IMPACT_T);
    let sword_y = -160.0 * scale * (1.0 - ease_in_cubic(plunge_u));
    let sword_alpha = ease_out_quint(seg(t, 0.01, 0.05));

    let fire_t = (t - IMPACT_T).max(0.0);
    let glow_rise = ease_out_quint(seg(t, IMPACT_T, IMPACT_T + 0.14));
    let glow_pulse = 0.08 * (TAU * 4.8 * fire_t).sin() + 0.04 * (TAU * 9.3 * fire_t).cos();
    let glow_alpha = if t < IMPACT_T {
        0.10 * logs_alpha
    } else {
        clamp01(0.10 + (0.76 + glow_pulse) * glow_rise)
    };
    let glow_size = (480.0 + 130.0 * glow_rise + 18.0 * glow_pulse * glow_rise) * scale;

    let flash_u = seg(t, IMPACT_T, IMPACT_T + 0.13);
    let flash_alpha = if t >= IMPACT_T && flash_u < 1.0 {
        (1.0 - flash_u).powi(2) * 0.90
    } else {
        0.0
    };
    let flash_size = (110.0 + 240.0 * ease_out_quint(flash_u)) * scale;

    let ring1_u = seg(t, IMPACT_T, 0.54);
    let ring1_size = mark_size * 0.42 + (vh * 1.08) * ease_out_quint(ring1_u);
    let ring1_alpha = if t >= IMPACT_T && ring1_u < 1.0 {
        (1.0 - ring1_u).powi(2) * 0.56
    } else {
        0.0
    };

    let ring2_u = seg(t, IMPACT_T + 0.045, 0.62);
    let ring2_size = mark_size * 0.34 + (vh * 1.32) * ease_out_quint(ring2_u);
    let ring2_alpha = if t >= IMPACT_T + 0.045 && ring2_u < 1.0 {
        (1.0 - ring2_u).powi(2) * 0.36
    } else {
        0.0
    };

    let word_u = ease_out_quint(seg(t, 0.26, 0.44));
    let word_y = 14.0 * scale * (1.0 - word_u);
    let accent_w = 124.0 * scale * ease_out_quint(seg(t, 0.29, 0.50));
    let accent_alpha = word_u * 0.55;
    let wordmark_rems = rems((mark_size * 0.285) / rem_px);

    let mut sparks_layer = div().absolute().inset_0();
    for &e in &EMBERS {
        let su = seg(t, e.2, e.2 + e.3);
        if su > 0.0 && su < 1.0 {
            let fade = (su * 5.5).min(1.0) * (1.0 - su).powf(1.55);
            let rise = e.5 * scale * ease_out_quint(su * 0.90 + 0.10 * su * su);
            let sy = mark_size * e.1 - rise;
            let curl = e.6 * scale * (su * TAU * e.7).sin() * (0.35 + 0.65 * su);
            let sx = mark_size * e.0 + e.4 * scale * ease_out_quint(su) + curl;
            let sz = (e.8 * (1.0 - 0.45 * su)).clamp(2.0, 4.2);
            let halo = sz * 2.8;
            let base_color = lerp_rgb(e.9, e.10, su);
            sparks_layer = sparks_layer
                .child(
                    div()
                        .absolute()
                        .left(px(sx - (halo - sz) * 0.5))
                        .top(px(sy - (halo - sz * 1.45) * 0.5))
                        .w(px(halo))
                        .h(px(halo))
                        .rounded_full()
                        .bg(base_color.opacity(fade * 0.24)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(sx))
                        .top(px(sy))
                        .w(px(sz))
                        .h(px(sz * 1.45))
                        .rounded_full()
                        .bg(base_color.opacity(fade * 0.92)),
                );
        }
    }

    let emblem_stage = div()
        .relative()
        .w(px(mark_size))
        .h(px(mark_size))
        .child(clipped_radial(
            assets.glow.clone(),
            impact_x,
            impact_y - glow_size * 0.04,
            glow_size,
            glow_alpha,
        ))
        .when(ring1_alpha > 0.005, |d| {
            d.child(
                div()
                    .absolute()
                    .left(px(impact_x - ring1_size * 0.5))
                    .top(px(impact_y - ring1_size * 0.5))
                    .w(px(ring1_size))
                    .h(px(ring1_size))
                    .rounded_full()
                    .border(px(2.0))
                    .border_color(Hsla::from(rgb(0xf5a623)).opacity(ring1_alpha)),
            )
        })
        .when(ring2_alpha > 0.005, |d| {
            d.child(
                div()
                    .absolute()
                    .left(px(impact_x - ring2_size * 0.5))
                    .top(px(impact_y - ring2_size * 0.5))
                    .w(px(ring2_size))
                    .h(px(ring2_size))
                    .rounded_full()
                    .border(px(1.5))
                    .border_color(Hsla::from(rgb(0xf06430)).opacity(ring2_alpha)),
            )
        })
        .when(t < IMPACT_T, |d| {
            d.child(
                img(assets.sword.clone())
                    .absolute()
                    .left_0()
                    .top(px(sword_y))
                    .size(px(mark_size))
                    .opacity(sword_alpha),
            )
            .child(
                img(assets.logs.clone())
                    .absolute()
                    .inset_0()
                    .size(px(mark_size))
                    .opacity(logs_alpha),
            )
        })
        .when(t >= IMPACT_T, |d| {
            d.child(
                img(assets.active_bonfire_frame(t))
                    .absolute()
                    .left_0()
                    .top(px(impact_recoil))
                    .size(px(mark_size)),
            )
            .child(sparks_layer)
        })
        .when(flash_alpha > 0.005, |d| {
            d.child(clipped_radial(
                assets.flash.clone(),
                impact_x,
                impact_y,
                flash_size,
                flash_alpha,
            ))
        });

    el.opacity(exit_alpha).child(
        div()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(18.0 * scale))
            .pb(px(16.0 * scale))
            .child(emblem_stage)
            .child(
                div()
                    .relative()
                    .top(px(word_y))
                    .opacity(word_u)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.0 * scale))
                    .child(lcd_wordmark(wordmark_rems, assets))
                    .child(
                        div()
                            .w(px(accent_w))
                            .h(px((2.0 * scale).clamp(2.0, 3.5)))
                            .rounded_full()
                            .bg(Hsla::from(rgb(0xf5a623)).opacity(accent_alpha)),
                    ),
            ),
    )
}

#[cfg(test)]
mod tests {
    use gpui_kit::Keystroke;

    use super::*;

    fn key_event(spec: &str, is_held: bool) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke::parse(spec).expect("valid keystroke"),
            is_held,
            prefer_character_input: false,
        }
    }

    #[test]
    fn startup_intro_skips_when_off_or_game_running() {
        assert!(should_play_startup_intro(
            StartupIntroMode::VoiceAndChime,
            0
        ));
        assert!(should_play_startup_intro(StartupIntroMode::ChimeOnly, 0));
        assert!(should_play_startup_intro(StartupIntroMode::VisualOnly, 0));
        assert!(!should_play_startup_intro(StartupIntroMode::Off, 0));
        assert!(!should_play_startup_intro(
            StartupIntroMode::VoiceAndChime,
            1
        ));
    }

    #[test]
    fn guide_button_and_synthetic_or_system_keys_never_skip_intro() {
        assert!(!is_skip_gamepad_input(GamepadInput::Guide));
        assert!(!is_skip_gamepad_input(GamepadInput::Up));
        assert!(!is_skip_gamepad_input(GamepadInput::NextPage));
        assert!(is_skip_gamepad_input(GamepadInput::Confirm));
        assert!(is_skip_gamepad_input(GamepadInput::Back));

        assert!(!is_skip_key(&key_event("f24", false)));
        assert!(!is_skip_key(&key_event("home", false)));
        assert!(!is_skip_key(&key_event("enter", true)));
        assert!(!is_skip_key(&key_event("ctrl-enter", false)));
        assert!(is_skip_key(&key_event("escape", false)));
        assert!(is_skip_key(&key_event("enter", false)));
        assert!(is_skip_key(&key_event("space", false)));
    }

    #[test]
    fn pixel_bonfire_png_frames_and_glows_decode_to_render_images() {
        let assets = IntroAssets::decode().expect("all intro PNGs should decode");
        assert_eq!(assets.all().len(), 14);
        let svg = assets::build_lcd_wordmark_svg();
        assert!(svg.contains(r#"width="488" height="221""#));
        assert!(svg.contains(r#"id="lcd_mask""#));
        assert!(svg.contains(r#"width="6.0" height="6.0""#));
        assert!(svg.contains(r##"stroke="#efefef""##));
        assert!(svg.contains(r#"<g mask="url(#lcd_mask)">"#));
        assert!(!svg.contains("currentColor"));
        assert_eq!(assets.logs.size(0).width.0, 576);
        assert_eq!(assets.logs.size(0).height.0, 576);
        assert!(Arc::ptr_eq(
            &assets.active_bonfire_frame(IMPACT_T),
            &assets.ignite_0
        ));
        assert!(Arc::ptr_eq(
            &assets.active_bonfire_frame(IMPACT_T + 0.03),
            &assets.ignite_1
        ));
        assert!(Arc::ptr_eq(
            &assets.active_bonfire_frame(IMPACT_T + 0.06),
            &assets.fire[0]
        ));
    }
}

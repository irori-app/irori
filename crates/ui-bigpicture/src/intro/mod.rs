//! Pure GPUI frame rendering and pre-decoded assets for Big Picture's bonfire
//! startup splash animation.

pub mod assets;

use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Div, Hsla, ParentElement as _, RenderImage, Stateful, Styled as _, div, img, px, rems, rgb,
};

use self::assets::WORDMARK_ASPECT;
pub use self::assets::{IntroAssets, build_lcd_wordmark_svg};

/// Full startup splash animation duration (`<= 3s`).
pub const FULL_DURATION: Duration = Duration::from_millis(2800);
/// Fraction of [`FULL_DURATION`] when the sword locks into the logs (`0.465s / 2.80s`,
/// compensating ~35 ms PipeWire stream open latency so visual strike and steel lock align).
pub const IMPACT_T: f32 = 0.166;
/// Pixel-art bonfire loop cadence in frames per second after ignition (8-frame upward wave).
pub const FIRE_FPS: f32 = 12.0;

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn seg(t: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        f32::from(t >= end)
    } else {
        clamp01((t - start) / (end - start))
    }
}

fn ease_out_quint(u: f32) -> f32 {
    1.0 - (1.0 - clamp01(u)).powi(5)
}

fn ease_in_cubic(u: f32) -> f32 {
    clamp01(u).powi(3)
}

fn ease_in_out_cubic(u: f32) -> f32 {
    let x = clamp01(u);
    if x < 0.5 {
        4.0 * x.powi(3)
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

fn lcd_wordmark(wordmark_rems: gpui_kit::Rems, assets: &IntroAssets) -> gpui_kit::Img {
    img(assets.wordmark.clone())
        .h(wordmark_rems)
        .w(wordmark_rems * WORDMARK_ASPECT)
        .flex_shrink_0()
}

pub fn render_reduced_frame(
    el: Stateful<Div>,
    assets: &IntroAssets,
    mark_size: f32,
    rem_px: f32,
    t: f32,
) -> Stateful<Div> {
    let fade_in = ease_out_quint(seg(t, 0.0, 0.28));
    let fade_out = 1.0 - ease_in_out_cubic(seg(t, 0.72, 1.0));
    let alpha = clamp01(fade_in * fade_out);
    let wordmark_rems = rems((mark_size * 0.285) / rem_px);

    el.opacity(fade_out).child(
        v_flex()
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
fn clipped_radial(image: Arc<RenderImage>, cx: f32, cy: f32, size: f32, alpha: f32) -> Div {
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

pub fn render_full_frame(
    el: Stateful<Div>,
    assets: &IntroAssets,
    mark_size: f32,
    vh: f32,
    rem_px: f32,
    t: f32,
) -> Stateful<Div> {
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

    let word_u = ease_out_quint(seg(t, 0.26, 0.44));
    let word_y = 14.0 * scale * (1.0 - word_u);
    let accent_w = 124.0 * scale * ease_out_quint(seg(t, 0.29, 0.50));
    let accent_alpha = word_u * 0.55;
    let wordmark_rems = rems((mark_size * 0.285) / rem_px);

    let mut sparks_layer = div().absolute().inset_0();
    let dot = |left: f32, top: f32, w: f32, h: f32, color: Hsla| {
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(w))
            .h(px(h))
            .rounded_full()
            .bg(color)
    };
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
                .child(dot(
                    sx - (halo - sz) * 0.5,
                    sy - (halo - sz * 1.45) * 0.5,
                    halo,
                    halo,
                    base_color.opacity(fade * 0.24),
                ))
                .child(dot(sx, sy, sz, sz * 1.45, base_color.opacity(fade * 0.92)));
        }
    }

    let ring =
        |start: f32, end: f32, (base_k, vh_k): (f32, f32), (peak, stroke, hex): (f32, f32, u32)| {
            let u = seg(t, start, end);
            let alpha = if t >= start && u < 1.0 {
                (1.0 - u).powi(2) * peak
            } else {
                0.0
            };
            (alpha > 0.005).then(|| {
                let size = mark_size * base_k + (vh * vh_k) * ease_out_quint(u);
                div()
                    .absolute()
                    .left(px(impact_x - size * 0.5))
                    .top(px(impact_y - size * 0.5))
                    .w(px(size))
                    .h(px(size))
                    .rounded_full()
                    .border(px(stroke))
                    .border_color(Hsla::from(rgb(hex)).opacity(alpha))
            })
        };

    let emblem_layer = |frame: Arc<RenderImage>, top: f32, alpha: f32| {
        img(frame)
            .absolute()
            .left_0()
            .top(px(top))
            .size(px(mark_size))
            .opacity(alpha)
    };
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
        .when_some(
            ring(IMPACT_T, 0.54, (0.42, 1.08), (0.56, 2.0, 0xf5a623)),
            |d, r| d.child(r),
        )
        .when_some(
            ring(IMPACT_T + 0.045, 0.62, (0.34, 1.32), (0.36, 1.5, 0xf06430)),
            |d, r| d.child(r),
        )
        .when(t < IMPACT_T, |d| {
            d.child(emblem_layer(assets.sword.clone(), sword_y, sword_alpha))
                .child(emblem_layer(assets.logs.clone(), 0.0, logs_alpha))
        })
        .when(t >= IMPACT_T, |d| {
            d.child(emblem_layer(
                assets.active_bonfire_frame(t),
                impact_recoil,
                1.0,
            ))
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
        v_flex()
            .relative()
            .items_center()
            .gap(px(18.0 * scale))
            .pb(px(16.0 * scale))
            .child(emblem_stage)
            .child(
                v_flex()
                    .relative()
                    .top(px(word_y))
                    .opacity(word_u)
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

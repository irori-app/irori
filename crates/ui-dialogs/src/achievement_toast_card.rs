//! Pixel-accurate GPUI renderer for Irori V2 achievement unlock notifications
//! (`Detailed` and `Compact` modes, `Common`, `Rare`/`VeryRare`, and `UltraRare`).
//!
//! Reproduces every layer of `V2.html` / `v2.css` / `medidas.json`:
//! - Base `linear-gradient(110deg, var(--tint), #0b0e15ed)`, elliptical radial
//!   halo (`ellipse 46% 145% at 12% 52%`), and `4.5%` fractal noise grain.
//! - Top `1 px` specular accent bar (`left: 3%, right: 45%`, peak at `17%`).
//! - Card outer shadow (`0 16px 36px #02040b66`) and inset rim highlights
//!   (`inset 0 1px #ffffff28`, `inset 0 0 0 1px #ffffff12`).
//! - Square art (`74 px` Detailed / `52 px` Compact, radius `13 px`) with
//!   accent ring, halo glow, drop shadow, pop scale + brightness flash, and
//!   tinted V2 `trofeu.svg` fallback.
//! - Header `.meta` with tinted `trofeu.svg` / `diamante.svg` (`15 px`),
//!   weight `660` label, and weight `550` right-aligned counter (`12 / 40`).
//! - Weight `680` title (`21 px` / `18 px`), `13.5 px` wrapping description
//!   (`line-height: 1.39`), `.stat` row with `14 px` `diamante.svg` + bold
//!   accented percentage, and `2 px` glowing bottom progress track.
//! - Rare-only `-26deg` skewed glint pass and 19 golden ember particles.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, BoxShadow, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window, div, img, linear_color_stop, linear_gradient, point, px,
    relative, rgba, transparent_black,
};
use irori_core::AchievementKind;
use irori_settings_schema::{AchievementToastMode, AchievementToastPlace};
use irori_ui::components::art_img;
use irori_ui::i18n::{t, t_args};

use crate::achievement_toast::{RarityTier, Toast, ToastExtra, card_width_px};
use crate::achievement_toast_assets::{
    V2Colors, card_surface_texture, diamond_svg, glint_texture, trophy_svg, v2_colors,
};
use crate::achievement_toast_pose::{Pose, SPARK_COUNT, Spark, spark_at};

/// Presentation inputs for [`render_achievement_toast_card`].
#[derive(Debug, Clone, Copy)]
pub struct ToastRenderOpts {
    pub id: &'static str,
    pub waiting: usize,
    pub pose: Pose,
    pub place: AchievementToastPlace,
    pub reduce_transparency: bool,
    /// When `true` (Settings live preview), omits outer slide offsets so the
    /// card sits centered inside the Settings panel.
    pub preview_frame: bool,
    /// Optional host viewport logical width for V2 responsive media breakpoints
    /// (`<= 470 px` and `<= 365 px`).
    pub viewport_width_px: Option<f32>,
}

impl Default for ToastRenderOpts {
    fn default() -> Self {
        Self {
            id: "irori-unlock-notice",
            waiting: 0,
            pose: Pose::RESTING,
            place: AchievementToastPlace::BottomRight,
            reduce_transparency: false,
            preview_frame: false,
            viewport_width_px: None,
        }
    }
}

#[derive(Clone, Copy)]
#[cfg_attr(
    test,
    allow(dead_code, reason = "used by unit tests in achievement_toast")
)]
pub(crate) struct Metrics {
    pub(crate) card_w: f32,
    pad_y: f32,
    pad_x: f32,
    gap: f32,
    pub(crate) art: f32,
    pub(crate) title_px: f32,
    title_lh: f32,
    desc_px: f32,
    desc_lh: f32,
    meta_px: f32,
    spark_left: f32,
    pub(crate) hide_tag_icon: bool,
    pub(crate) meta_wrap: bool,
}

pub(crate) fn layout_metrics(
    mode: AchievementToastMode,
    viewport_width_px: Option<f32>,
) -> Metrics {
    let vw = viewport_width_px.unwrap_or(1360.0);
    let (narrow, tiny) = (vw <= 470.0, vw <= 365.0);
    let card_w = card_width_px(mode, viewport_width_px);
    let (pad_y, pad_x, gap, art, title_px, title_lh, desc_px, desc_lh, meta_px, spark_left) =
        if mode == AchievementToastMode::Compact {
            (
                14.0,
                14.0,
                13.0,
                if tiny { 47.0 } else { 52.0 },
                18.0,
                20.52,
                13.0,
                18.0,
                if narrow { 11.0 } else { 11.5 },
                if narrow { 40.0 } else { 44.0 },
            )
        } else if narrow {
            (
                15.0,
                14.0,
                13.0,
                if tiny { 47.0 } else { 59.0 },
                19.0,
                21.66,
                13.0,
                18.07,
                11.0,
                44.0,
            )
        } else {
            (16.0, 19.0, 17.0, 74.0, 21.0, 23.94, 13.5, 18.75, 11.5, 56.0)
        };
    Metrics {
        card_w,
        pad_y,
        pad_x,
        gap,
        art,
        title_px,
        title_lh,
        desc_px,
        desc_lh,
        meta_px,
        spark_left,
        hide_tag_icon: tiny,
        meta_wrap: tiny,
    }
}

fn rgb_hsla(rgb: [u8; 3], alpha: f32) -> Hsla {
    let hex = ((u32::from(rgb[0])) << 24)
        | ((u32::from(rgb[1])) << 16)
        | ((u32::from(rgb[2])) << 8)
        | ((alpha.clamp(0.0, 1.0) * 255.0).round() as u32);
    rgba(hex).into()
}

fn shadow(color: Hsla, y: f32, blur: f32, spread: f32, inset: bool) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.0), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset,
    }
}

/// Public entry point rendering the V2 achievement unlock card.
pub fn render_achievement_toast_card<V: 'static>(
    toast: &Toast,
    opts: ToastRenderOpts,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Stateful<gpui_kit::Div> {
    let colors = v2_colors(toast.rarity_tier);
    let m = layout_metrics(toast.mode, opts.viewport_width_px);
    let accent = rgb_hsla(colors.accent_rgb, 1.0);
    let kicker_label = kicker_text(toast);
    let title_label = title_text(toast);
    let aria_label = SharedString::from(format!("{kicker_label}: {title_label}"));

    let px_wide = (m.art * window.scale_factor()).ceil().max(1.0) as u32;
    let art_image = (!toast.image.is_empty())
        .then(|| art_img(&toast.image, px_wide, true, cx))
        .flatten();

    let card_shadows = vec![shadow(rgba(0x02040B66).into(), 16.0, 36.0, 0.0, false)];

    let track_el = render_track(toast, colors, opts.pose);
    let surface_layer = render_surface_layers(toast, colors, opts, track_el);
    let art_el = render_art_box(art_image, toast.rarity_tier, colors, m.art, opts.pose);
    let header_el = render_header(toast, kicker_label, accent, m, opts.waiting);
    let stat_el = render_stat_row(toast, accent, m);
    let sparks_el = render_sparks(toast.is_rare, m.spark_left, opts.pose);

    let card = div()
        .relative()
        .w(px(m.card_w * opts.pose.card_scale))
        .max_w_full()
        .rounded(px(16.0))
        .shadow(card_shadows)
        .text_color(rgba(0xFFFFFFFF))
        .child(surface_layer)
        .child(
            h_flex()
                .relative()
                .w_full()
                .px(px(m.pad_x))
                .py(px(m.pad_y))
                .gap(px(m.gap))
                .items_center()
                .child(art_el)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .opacity(opts.pose.text_opacity.clamp(0.0, 1.0))
                        .when(opts.pose.text_shift_y_px.abs() > 0.01, |col| {
                            col.mt(px(opts.pose.text_shift_y_px))
                        })
                        .child(header_el)
                        .child(
                            div()
                                .min_w_0()
                                .mt(px(5.0))
                                .mb(px(2.0))
                                .text_size(px(m.title_px))
                                .line_height(px(m.title_lh))
                                .font_weight(FontWeight(680.0))
                                .text_color(rgba(0xFFFFFFFF))
                                .line_clamp(2)
                                .child(title_label),
                        )
                        .when(
                            toast.mode == AchievementToastMode::Detailed
                                && !toast.description.is_empty(),
                            |col| {
                                col.child(
                                    div()
                                        .min_w_0()
                                        .text_size(px(m.desc_px))
                                        .line_height(px(m.desc_lh))
                                        .font_weight(FontWeight(400.0))
                                        .text_color(rgba(0xE1E2E8FF))
                                        .line_clamp(3)
                                        .child(toast.description.clone()),
                                )
                            },
                        )
                        .children(stat_el),
                ),
        )
        .children(sparks_el);

    wrap_with_pose(card, opts, aria_label)
}

fn render_surface_layers(
    toast: &Toast,
    _colors: V2Colors,
    opts: ToastRenderOpts,
    track_el: Option<AnyElement>,
) -> AnyElement {
    let surface_tex = card_surface_texture(
        toast.rarity_tier,
        opts.reduce_transparency,
        toast.mode == AchievementToastMode::Compact,
    );

    div()
        .absolute()
        .inset_0()
        .rounded(px(16.0))
        .overflow_hidden()
        .child(
            img(surface_tex)
                .absolute()
                .inset_0()
                .size_full()
                .rounded(px(16.0))
                .object_fit(ObjectFit::Fill),
        )
        // Rare `.glint:after`: single pass of -26deg skewed sheen (-120% -> +120%)
        .when_some(opts.pose.glint_t, |layer, glint_t| {
            let left_pct = -1.20 + glint_t * 2.40;
            let glint_tex = glint_texture(toast.rarity_tier);
            layer.child(
                div()
                    .absolute()
                    .inset_0()
                    .left(relative(left_pct))
                    .size_full()
                    .child(
                        img(glint_tex)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .rounded(px(16.0))
                            .object_fit(ObjectFit::Fill),
                    ),
            )
        })
        // Bottom glowing `.track` clipped cleanly to the card's bottom edge
        .children(track_el)
        // Uniform `1 px` perimeter rim (no top accent line that could read as a second progress bar)
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(16.0))
                .border_1()
                .border_color(rgba(0xFFFFFF16)),
        )
        .into_any_element()
}

fn render_art_box(
    art_image: Option<gpui_kit::Img>,
    tier: RarityTier,
    colors: V2Colors,
    art_px: f32,
    pose: Pose,
) -> AnyElement {
    let scaled = (art_px * pose.art_scale).max(1.0);
    let art_shadows = vec![
        shadow(rgb_hsla(colors.halo_rgb, 0.21), 0.0, 25.0, 0.0, false),
        shadow(rgba(0x00000066).into(), 5.0, 10.0, 0.0, false),
    ];

    let inner = div()
        .relative()
        .size(px(scaled))
        .rounded(px(13.0))
        .shadow(art_shadows)
        .bg(rgba(0x0E131CFF))
        .opacity(pose.art_opacity.clamp(0.0, 1.0))
        .child(
            div()
                .size_full()
                .rounded(px(13.0))
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .map(|well| match art_image {
                    Some(img_el) => well.child(
                        img_el
                            .size_full()
                            .rounded(px(13.0))
                            .object_fit(ObjectFit::Cover),
                    ),
                    None => well.child(
                        img(trophy_svg(tier))
                            .size(px(scaled * 0.46))
                            .object_fit(ObjectFit::Contain),
                    ),
                })
                .when(pose.art_flash > 0.01, |well| {
                    well.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(13.0))
                            .bg(rgb_hsla([255, 255, 255], pose.art_flash.clamp(0.0, 0.35))),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(13.0))
                        .border_1()
                        .border_color(rgb_hsla(colors.accent_rgb, 0.48)),
                ),
        );

    div()
        .flex()
        .flex_shrink_0()
        .size(px(art_px))
        .items_center()
        .justify_center()
        .child(inner)
        .into_any_element()
}

fn render_header(
    toast: &Toast,
    kicker_label: SharedString,
    accent: Hsla,
    m: Metrics,
    waiting: usize,
) -> AnyElement {
    let tag_icon = if toast.is_rare {
        diamond_svg(toast.rarity_tier)
    } else {
        trophy_svg(toast.rarity_tier)
    };
    let meta_muted: Hsla = rgba(0xC2C5CEFF).into();

    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(4.0))
        .when(m.meta_wrap, |row| row.flex_wrap())
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(6.0))
                .when(!m.hide_tag_icon, |row| {
                    row.child(
                        img(tag_icon)
                            .flex_shrink_0()
                            .size(px(15.0))
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .child(
                    div()
                        .text_size(px(m.meta_px))
                        .line_height(px(15.0))
                        .font_weight(FontWeight(660.0))
                        .text_color(accent)
                        .truncate()
                        .child(kicker_label),
                )
                .when(!toast.game.is_empty(), |row| {
                    row.child(
                        div()
                            .text_size(px(m.meta_px))
                            .text_color(meta_muted)
                            .child("·"),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(m.meta_px))
                            .line_height(px(15.0))
                            .font_weight(FontWeight(550.0))
                            .text_color(meta_muted)
                            .truncate()
                            .child(toast.game.clone()),
                    )
                }),
        )
        .when(toast.progress.is_some() || waiting > 0, |row| {
            row.child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(6.0))
                    .when_some(toast.progress, |r, (unlocked, total)| {
                        r.child(
                            div()
                                .text_size(px(m.meta_px))
                                .line_height(px(15.0))
                                .font_weight(FontWeight(550.0))
                                .text_color(meta_muted)
                                .child(t_args(
                                    "ui.achievement_toast.progress",
                                    &[
                                        ("unlocked", &unlocked.to_string()),
                                        ("total", &total.to_string()),
                                    ],
                                )),
                        )
                    })
                    .when(waiting > 0, |r| {
                        r.child(
                            div()
                                .text_size(px(m.meta_px - 0.5))
                                .font_weight(FontWeight(660.0))
                                .text_color(accent)
                                .child(t_args(
                                    "ui.achievement_toast.queue_more",
                                    &[("count", &waiting.to_string())],
                                )),
                        )
                    }),
            )
        })
        .into_any_element()
}

fn render_stat_row(toast: &Toast, accent: Hsla, m: Metrics) -> Option<AnyElement> {
    if !toast.has_stat_row() {
        return None;
    }
    let stat_muted: Hsla = rgba(0xC1C4CDFF).into();
    let mut parts: Vec<AnyElement> = Vec::new();

    if let Some(pct) = toast.rarity_percent {
        parts.push(
            img(diamond_svg(toast.rarity_tier))
                .flex_shrink_0()
                .size(px(14.0))
                .mr(px(3.0))
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
        );
        let template_key = if toast.is_rare {
            "ui.achievement_toast.stat_rare"
        } else {
            "ui.achievement_toast.stat_common"
        };
        let template = t(template_key);
        let pct_str = if template.contains("%{percent}") {
            format!("%{pct:.1}")
        } else {
            format!("{pct:.1}%")
        };
        let (prefix, suffix) = split_percent_template(&template);
        let span = |text: SharedString, color: Hsla, weight: f32| {
            div()
                .flex_shrink_0()
                .text_size(px(m.meta_px))
                .line_height(px(14.0))
                .font_weight(FontWeight(weight))
                .text_color(color)
                .child(text)
                .into_any_element()
        };
        if !prefix.is_empty() {
            parts.push(span(prefix.to_string().into(), stat_muted, 400.0));
        }
        parts.push(span(pct_str.into(), accent, 700.0));
        if !suffix.is_empty() {
            parts.push(span(suffix.to_string().into(), stat_muted, 400.0));
        }
    } else if !toast.rarity_label.is_empty() {
        parts.push(
            img(diamond_svg(toast.rarity_tier))
                .flex_shrink_0()
                .size(px(14.0))
                .mr(px(2.0))
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
        );
        parts.push(
            div()
                .flex_shrink_0()
                .text_size(px(m.meta_px))
                .line_height(px(14.0))
                .font_weight(FontWeight(660.0))
                .text_color(accent)
                .child(toast.rarity_label.clone())
                .into_any_element(),
        );
    }

    for extra in &toast.extras {
        if !parts.is_empty() {
            parts.push(
                div()
                    .flex_shrink_0()
                    .text_size(px(m.meta_px))
                    .text_color(stat_muted.opacity(0.5))
                    .child("·")
                    .into_any_element(),
            );
        }
        parts.push(render_extra_item(extra, stat_muted, m.meta_px));
    }

    Some(
        h_flex()
            .mt(px(8.0))
            .min_w_0()
            .items_center()
            .gap(px(4.0))
            .overflow_hidden()
            .children(parts)
            .into_any_element(),
    )
}

pub(crate) fn split_percent_template(template: &str) -> (&str, &str) {
    if let Some((before, after)) = template.split_once("{percent}%") {
        return (before.trim_end(), after.trim_start());
    }
    if let Some((before, after)) = template.split_once("%{percent}") {
        return (before.trim_end(), after.trim_start());
    }
    if let Some((before, after)) = template.split_once("{percent}") {
        return (before.trim_end(), after.trim_start());
    }
    ("", template)
}

fn render_extra_item(extra: &ToastExtra, stat_muted: Hsla, font_px: f32) -> AnyElement {
    let (color, weight, label, truncatable) = match extra {
        ToastExtra::Points { value, is_xp } => {
            let key = if *is_xp {
                "ui.achievement_toast.points_xp"
            } else {
                "ui.achievement_toast.points_pts"
            };
            (
                rgba(0xFFD07BFF).into(),
                FontWeight(600.0),
                t_args(key, &[("points", &value.to_string())]),
                false,
            )
        }
        ToastExtra::Kind(kind) => {
            let key = match kind {
                AchievementKind::Progression => "ui.achievement_toast.kind_progression",
                AchievementKind::WinCondition => "ui.achievement_toast.kind_win",
                AchievementKind::Missable => "ui.achievement_toast.kind_missable",
            };
            (stat_muted, FontWeight(500.0), t(key), false)
        }
        ToastExtra::Hardcore => (
            rgba(0xFF7B89FF).into(),
            FontWeight(660.0),
            t("ui.achievement_toast.hardcore"),
            false,
        ),
        ToastExtra::Group(name) => (
            stat_muted,
            FontWeight(500.0),
            SharedString::from(name.clone()),
            true,
        ),
    };
    div()
        .when(truncatable, |d| d.min_w_0().truncate())
        .when(!truncatable, |d| d.flex_shrink_0())
        .text_size(px(font_px))
        .line_height(px(14.0))
        .font_weight(weight)
        .text_color(color)
        .child(label)
        .into_any_element()
}

fn render_track(toast: &Toast, colors: V2Colors, pose: Pose) -> Option<AnyElement> {
    let cur = toast.progress_fraction()?;
    let prev = toast.prev_progress_fraction().unwrap_or(cur);
    let frac = (prev + (cur - prev) * pose.track_t).clamp(0.0, 1.0);
    let fill_shadow = vec![shadow(
        rgb_hsla(colors.halo_rgb, 0.48),
        0.0,
        9.0,
        0.0,
        false,
    )];

    Some(
        div()
            .absolute()
            .bottom(px(0.0))
            .left(px(16.0))
            .right(px(16.0))
            .h(px(2.0))
            .bg(rgba(0xFFFFFF0B))
            .child(
                div()
                    .h_full()
                    .w(relative(frac))
                    .bg(linear_gradient(
                        90.0,
                        linear_color_stop(rgb_hsla(colors.accent_rgb, 0.16), 0.0),
                        linear_color_stop(rgb_hsla(colors.accent_rgb, 1.0), 1.0),
                    ))
                    .shadow(fill_shadow),
            )
            .into_any_element(),
    )
}

fn render_sparks(is_rare: bool, spark_left: f32, pose: Pose) -> Option<AnyElement> {
    let elapsed_ms = pose.spark_elapsed_ms.filter(|_| is_rare)?;
    let embers: Vec<AnyElement> = (0..SPARK_COUNT)
        .filter_map(|i| spark_at(i, elapsed_ms))
        .filter(|s| s.alpha > 0.01)
        .map(|s: Spark| {
            let w = (2.0 * s.scale).max(0.8);
            let h = (3.0 * s.scale).max(1.2);
            let glow = vec![shadow(
                rgb_hsla([255, 161, 42], s.alpha),
                0.0,
                6.0,
                1.0,
                false,
            )];
            div()
                .absolute()
                .left(px(spark_left + s.dx_px))
                .top(relative(0.5))
                .mt(px(s.dy_px))
                .w(px(w))
                .h(px(h))
                .rounded_full()
                .bg(rgb_hsla([255, 244, 200], s.alpha))
                .shadow(glow)
                .into_any_element()
        })
        .collect();
    if embers.is_empty() {
        return None;
    }
    Some(
        div()
            .absolute()
            .inset_0()
            .bg(transparent_black())
            .children(embers)
            .into_any_element(),
    )
}

fn wrap_with_pose(
    card: gpui_kit::Div,
    opts: ToastRenderOpts,
    aria_label: SharedString,
) -> Stateful<gpui_kit::Div> {
    let shift = if opts.preview_frame {
        0.0
    } else {
        opts.pose.shift_x_px
    };
    let mut wrap = div()
        .id(opts.id)
        .role(Role::Status)
        .aria_label(aria_label)
        .opacity(opts.pose.opacity.clamp(0.0, 1.0));

    if !opts.preview_frame && shift.abs() > 0.05 {
        if opts.place.is_centered() {
            wrap = if opts.place.is_top() {
                wrap.mt(px(-shift))
            } else {
                wrap.mt(px(shift))
            };
        } else if opts.place.is_left() {
            wrap = wrap.ml(px(-shift));
        } else {
            wrap = wrap.ml(px(shift));
        }
    }

    wrap.child(card)
}

fn kicker_text(toast: &Toast) -> SharedString {
    if toast.summary_count.is_some() {
        return t("ui.achievement_toast.unlocked");
    }
    match toast.rarity_tier {
        RarityTier::UltraRare => t("ui.achievement_toast.ultra_rare_unlocked"),
        RarityTier::VeryRare | RarityTier::Rare => t("ui.achievement_toast.rare_unlocked"),
        RarityTier::Common => t("ui.achievement_toast.unlocked"),
    }
}

fn title_text(toast: &Toast) -> SharedString {
    if let Some(extra) = toast.summary_count {
        if extra == 1 {
            t("ui.achievement_toast.more_one")
        } else {
            t_args(
                "ui.achievement_toast.more_other",
                &[("count", &extra.to_string())],
            )
        }
    } else {
        SharedString::from(toast.name.clone())
    }
}

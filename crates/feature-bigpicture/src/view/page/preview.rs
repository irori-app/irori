//! Shared layout helpers and unified read-only Details & Compatibility block
//! for the Big Picture Game Page.

pub(crate) mod tabs;

pub(crate) use tabs::raw_install_size;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Entity, Hsla, Img, IntoElement, ObjectFit, ParentElement as _,
    SharedString, Styled as _, StyledImage as _, div, px, rems,
};
use irori_core::GameInfo;
use irori_ui::art::LruImageCache;
use irori_ui::components::{GameCover, StoreLogo};
use irori_ui::i18n::t;

use super::PageLayout;
use crate::layout::Metrics;
use crate::text::store_name;
use crate::view::Colors;
use crate::view::row_helpers::{bp_h_box, bp_tint, bp_v_box};

/// Best landscape artwork for a game: screenshot first, then hero art, falling
/// back to wide cover art.
#[cfg(test)]
pub(crate) fn preview_art(game: &GameInfo) -> Option<&str> {
    game.extra
        .as_ref()
        .and_then(|e| e.screenshots.first().map(String::as_str))
        .filter(|s| !s.is_empty())
        .or_else(|| game.hero_art())
        .or_else(|| game.wide_cover_art())
}

/// Shorten a long install path to its last two segments (`.../common/Crisol`).
pub(crate) fn shorten_path(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    let sep = if trimmed.contains('\\') && !trimmed.contains('/') {
        '\\'
    } else {
        '/'
    };
    let parts: Vec<&str> = trimmed
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    match parts.as_slice() {
        [.., parent, leaf] if parts.len() > 2 => format!("...{sep}{parent}{sep}{leaf}"),
        _ => trimmed.to_string(),
    }
}

pub(crate) fn col() -> Div {
    v_flex().w_full().min_w_0()
}

pub(crate) fn trunc(text: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(text.into())
}

pub(crate) fn card_box(c: Colors) -> Div {
    let fill = if c.background.l < 0.5 {
        c.popover.opacity(0.64)
    } else {
        c.muted.opacity(0.88)
    };
    bp_v_box(0.95, fill, bp_tint(c.foreground, c, 0.11, 0.10)).min_w_0()
}

/// Frosted left-rail background honoring `reduce_transparency`.
pub(crate) fn rail_bg(c: Colors, dark_alpha: f32, light_alpha: f32, cx: &App) -> Hsla {
    if irori_ui::theme::reduce_transparency(cx) {
        c.popover
    } else {
        bp_tint(c.background, c, dark_alpha, light_alpha)
    }
}

/// Shared left-rail game identity card used by Options, News, and Achievements.
pub(crate) fn rail_game_card(
    game: &Arc<GameInfo>,
    subtitle_key: &str,
    cover_w: f32,
    extra: Option<AnyElement>,
    c: Colors,
) -> Div {
    bp_h_box(0.8, c.foreground.opacity(0.05), c.foreground.opacity(0.10))
        .min_w_0()
        .p_2p5()
        .gap_3()
        .child(
            div()
                .flex_shrink_0()
                .rounded(rems(0.55))
                .overflow_hidden()
                .border_2()
                .border_color(c.primary.opacity(0.75))
                .child(
                    GameCover::new(game.clone())
                        .width(rems(cover_w))
                        .radius(px(6.0)),
                ),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    trunc(game.title.clone())
                        .text_sm()
                        .font_bold()
                        .text_color(c.foreground),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .when_some(StoreLogo::of_runner(game.runner()), |d, logo| {
                            d.child(logo.icon().xsmall().text_color(c.muted_foreground))
                        })
                        .child(trunc(format!(
                            "{} · {}",
                            store_name(game.runner()),
                            t(subtitle_key)
                        ))),
                )
                .when_some(extra, |v, el| v.child(el)),
        )
}

/// Shared responsive split-pane wrapper for Options, News, and Achievements sub-views.
pub(crate) fn split_subview(
    m: Metrics,
    max_w: f32,
    left_rail: AnyElement,
    narrow_top: Option<AnyElement>,
    content: AnyElement,
) -> AnyElement {
    match PageLayout::of(m.width) {
        PageLayout::Wide => v_flex()
            .flex_1()
            .min_h_0()
            .size_full()
            .px(rems(m.gutter))
            .py_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .max_w(rems(max_w))
                    .mx_auto()
                    .gap_6()
                    .items_stretch()
                    .child(left_rail)
                    .child(content),
            )
            .into_any_element(),
        PageLayout::Narrow => v_flex()
            .flex_1()
            .min_h_0()
            .size_full()
            .px(rems(m.gutter))
            .py_2()
            .gap_3()
            .when_some(narrow_top, |d, top| d.child(top))
            .child(content)
            .into_any_element(),
    }
}

/// Visual styling for [`ach_icon_box`].
pub(crate) struct AchIconStyle {
    pub(crate) size_rem: f32,
    pub(crate) fallback: IconName,
    pub(crate) fallback_color: Hsla,
    pub(crate) bg: Hsla,
    pub(crate) border: Option<Hsla>,
    pub(crate) dim_image: bool,
}

impl AchIconStyle {
    pub(crate) fn trophy(size_rem: f32, border: Option<f32>, c: Colors) -> Self {
        Self {
            size_rem,
            fallback: IconName::Trophy,
            fallback_color: c.primary,
            bg: c.primary.opacity(0.15),
            border: border.map(|a| c.primary.opacity(a)),
            dim_image: false,
        }
    }
}

/// Achievement icon square with `LruImageCache` or fallback icon.
pub(crate) fn ach_icon_box(
    image: Option<Img>,
    cache: &Entity<LruImageCache>,
    style: AchIconStyle,
) -> Div {
    div()
        .size(rems(style.size_rem))
        .flex_shrink_0()
        .relative()
        .rounded(rems(0.5))
        .overflow_hidden()
        .bg(style.bg)
        .when_some(style.border, |d, b| d.border_1().border_color(b))
        .map(|d| match image {
            Some(img) => d.child(
                img.image_cache(cache)
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .when(style.dim_image, |el| el.opacity(0.45)),
            ),
            None => d.flex().items_center().justify_center().child(
                Icon::new(style.fallback)
                    .small()
                    .text_color(style.fallback_color),
            ),
        })
}

#[cfg(test)]
mod tests;

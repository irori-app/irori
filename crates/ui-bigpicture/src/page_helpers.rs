//! Shared stateless Game Page layout helpers for Big Picture (`card_box`,
//! `rail_game_card`, `split_subview`, `ach_icon_box`, `shorten_path`).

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

use crate::Colors;
use crate::layout::Metrics;
use crate::row_helpers::{bp_h_box, bp_tint, bp_v_box};
use crate::text::store_name;
pub use crate::types::PageLayout;

/// Best landscape artwork for a game: screenshot first, then hero art, falling
/// back to wide cover art.
pub fn preview_art(game: &GameInfo) -> Option<&str> {
    game.extra
        .as_ref()
        .and_then(|e| e.screenshots.first().map(String::as_str))
        .filter(|s| !s.is_empty())
        .or_else(|| game.hero_art())
        .or_else(|| game.wide_cover_art())
}

/// Shorten a long install path to its last two segments (`.../common/Crisol`).
pub fn shorten_path(path: &str) -> String {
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

pub fn col() -> Div {
    v_flex().w_full().min_w_0()
}

pub fn trunc(text: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(text.into())
}

pub fn card_box(c: Colors) -> Div {
    let fill = if c.background.l < 0.5 {
        c.popover.opacity(0.64)
    } else {
        c.muted.opacity(0.88)
    };
    bp_v_box(0.95, fill, bp_tint(c.foreground, c, 0.11, 0.10)).min_w_0()
}

/// Frosted left-rail background honoring `reduce_transparency`.
pub fn rail_bg(c: Colors, dark_alpha: f32, light_alpha: f32, cx: &App) -> Hsla {
    if irori_ui::theme::reduce_transparency(cx) {
        c.popover
    } else {
        bp_tint(c.background, c, dark_alpha, light_alpha)
    }
}

/// Shared left-rail game identity card used by Options, News, and Achievements.
pub fn rail_game_card(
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
                        .when_some(StoreLogo::of_runner(&game.runner()), |d, logo| {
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
pub fn split_subview(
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
pub struct AchIconStyle {
    pub size_rem: f32,
    pub fallback: IconName,
    pub fallback_color: Hsla,
    pub bg: Hsla,
    pub border: Option<Hsla>,
    pub dim_image: bool,
}

impl AchIconStyle {
    pub fn trophy(size_rem: f32, border: Option<f32>, c: Colors) -> Self {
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
pub fn ach_icon_box(image: Option<Img>, cache: &Entity<LruImageCache>, style: AchIconStyle) -> Div {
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

/// Breakpoint below which the Hero lower columns and left-rail sub-views stack.
pub const NARROW_BELOW: f32 = 64.0;

/// Buttons on the Hero page's horizontal action bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeroBarButton {
    Primary(crate::model::GameAction),
    Stop,
    Status,
    Options,
    Favourite,
}

pub fn hero_bar_buttons(state: crate::model::GameState) -> Vec<HeroBarButton> {
    if state.read_only {
        return vec![HeroBarButton::Status, HeroBarButton::Favourite];
    }
    if state.playing {
        return vec![
            HeroBarButton::Primary(crate::model::GameAction::BackToGame),
            HeroBarButton::Stop,
            HeroBarButton::Status,
            HeroBarButton::Options,
            HeroBarButton::Favourite,
        ];
    }
    vec![
        HeroBarButton::Primary(crate::model::main_action(state)),
        HeroBarButton::Status,
        HeroBarButton::Options,
        HeroBarButton::Favourite,
    ]
}

/// Cached ProtonDB and Steam Deck ratings read off disk / wiki off the UI thread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CachedCompat {
    pub protondb: Option<&'static str>,
    pub steam_deck: Option<&'static str>,
}

/// Cached HowLongToBeat milestones in hours (Main, Main + Extras, Completionist).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HltbSummary {
    pub main: Option<f32>,
    pub main_extra: Option<f32>,
    pub completionist: Option<f32>,
}

impl HltbSummary {
    pub fn from_hours(main: u32, main_extra: u32, completionist: u32) -> Option<Self> {
        Self::from_durations([main, main_extra, completionist].map(|v| v as f32))
    }
    pub fn from_durations([main, main_extra, completionist]: [f32; 3]) -> Option<Self> {
        let to_opt = |h: f32| (h > 0.).then_some(h);
        let out = Self {
            main: to_opt(main),
            main_extra: to_opt(main_extra),
            completionist: to_opt(completionist),
        };
        (out.main.is_some() || out.main_extra.is_some() || out.completionist.is_some())
            .then_some(out)
    }
}

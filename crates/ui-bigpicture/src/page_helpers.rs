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
use crate::types::PageLayout;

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

fn stat_text(label: SharedString, value: impl Into<SharedString>, c: Colors) -> AnyElement {
    stat_item(label, div().child(value.into()).into_any_element(), c)
}

fn stat_item(label: SharedString, value: AnyElement, c: Colors) -> AnyElement {
    v_flex()
        .flex_shrink_0()
        .gap_0p5()
        .child(crate::tab_rail::bp_section_cap(label, c.muted_foreground))
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .text_base()
                .font_semibold()
                .text_color(c.foreground)
                .child(value),
        )
        .into_any_element()
}

/// Collapse absent activity without losing a known session or play time.
pub fn game_facts(
    game: &GameInfo,
    installed: bool,
    released: Option<&str>,
    c: Colors,
    cx: &App,
) -> Vec<AnyElement> {
    let library = irori_ui::models(cx).library.read(cx);
    let id = game.id();
    let minutes = library.playtime_minutes(&id);
    let playtime = if minutes > 0 {
        crate::text::playtime(minutes)
    } else {
        t("bigpicture.info.never_played")
    };
    let last_played = library.last_played(&id).and_then(crate::text::last_played);
    let store_el = edition_label(game, c);
    let mut stats = Vec::with_capacity(5);
    if !c.hearth || minutes > 0 || last_played.is_none() {
        stats.push(stat_text(t("bigpicture.details.playtime"), playtime, c));
    }
    if let Some(when) = last_played {
        stats.push(stat_text(t("bigpicture.details.last_played"), when, c));
    } else if c.hearth {
        let install = if installed {
            t("bigpicture.state.installed")
        } else {
            t("bigpicture.state.not_installed")
        };
        stats.push(stat_text(t("bigpicture.tab.library"), install, c));
    } else {
        stats.push(stat_text(
            t("bigpicture.details.last_played"),
            t("bigpicture.info.never_played"),
            c,
        ));
    }
    stats.push(stat_item(t("bigpicture.details.store"), store_el, c));
    if let Some(year) = released
        .filter(|d| d.len() >= 4)
        .map(|d| d.chars().take(4).collect::<String>())
    {
        stats.push(stat_text(t("bigpicture.details.released"), year, c));
    }
    if let Some(rating) = game.rating {
        stats.push(stat_text(
            t("bigpicture.page.compat_rating"),
            format!("{rating} / 100"),
            c,
        ));
    }

    stats
}

/// Compact related facts under the same control bar on narrow displays.
pub fn stats_panel(stats: Vec<AnyElement>, c: Colors, compact: bool) -> gpui_kit::Div {
    h_flex()
        .flex_wrap()
        .gap_x_7()
        .gap_y_3()
        .pt_0p5()
        .when(c.hearth, |d| {
            d.gap_x_5()
                .gap_y_1()
                .px_3()
                .py_2()
                .rounded(c.radius)
                .bg(gpui_kit::linear_gradient(
                    112.,
                    gpui_kit::linear_color_stop(c.popover.blend(c.primary.opacity(0.065)), 0.),
                    gpui_kit::linear_color_stop(c.popover, 1.),
                ))
                .border_1()
                .border_color(c.border)
                .when(compact, |d| d.px_2().py_1())
        })
        .children(stats)
}

pub fn card_box(c: Colors) -> Div {
    if c.hearth {
        return bp_v_box(0.55, c.popover, c.border).min_w_0();
    }
    let fill = if c.background.l < 0.5 {
        c.popover.opacity(0.64)
    } else {
        c.muted.opacity(0.88)
    };
    bp_v_box(0.95, fill, bp_tint(c.foreground, c, 0.11, 0.10)).min_w_0()
}

/// Frosted left-rail background honoring `reduce_transparency`.
pub fn rail_bg(c: Colors, dark_alpha: f32, light_alpha: f32, cx: &App) -> Hsla {
    if c.hearth || irori_ui::theme::reduce_transparency(cx) {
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
                        .when(c.hearth, |el| {
                            el.jacket(crate::hearth::edition(c, &game.title))
                        })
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

/// Store metadata shares the page lettering, with a bound label in Hearth.
pub fn edition_label(game: &GameInfo, c: Colors) -> AnyElement {
    h_flex()
        .when(c.hearth, |d| {
            d.bg(c.popover)
                .rounded(rems(0.32))
                .px_2()
                .py_1()
                .border_l_2()
                .border_color(c.ring)
        })
        .items_center()
        .gap_1p5()
        .when_some(StoreLogo::of_runner(game.runner_ref()), |d, logo| {
            d.child(logo.icon().small().text_color(c.foreground.opacity(0.9)))
        })
        .child(store_name(game.runner()))
        .into_any_element()
}

/// Read the already cached progress of the focused game, ignoring incomplete data.
pub fn library_achievement_badge(
    game: &GameInfo,
    c: Colors,
    cx: &App,
) -> Option<(SharedString, Option<Hsla>)> {
    irori_ui::backend(cx)
        .cached_achievement_index()
        .games
        .get(&game.id().key())
        .filter(|s| !s.partial && s.total > 0)
        .map(|s| {
            let pct = ((s.unlocked as f32 / s.total as f32) * 100.0).round() as u32;
            let accent = if s.unlocked >= s.total {
                Some(c.yellow)
            } else if s.unlocked > 0 {
                Some(c.primary)
            } else {
                None
            };
            (
                SharedString::from(format!("{}/{} · {pct}%", s.unlocked, s.total)),
                accent,
            )
        })
}

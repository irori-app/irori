//! Sticky editorial sidebar cards shared by `Updates` and `Press` readers:
//! - `In this post`: clickable Table of Contents jumping smoothly to any
//!   [`NewsHeading`] inside the reader's [`ScrollHandle`].
//! - `About`: compact game card showing wide cover art, developer, playtime,
//!   last played date, and an `Open game` shortcut into the library.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Pixels, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, div, point, px, rems,
};
use irori_core::{GameId, GameInfo};
use irori_ui::components::{ArtImage, art_image};
use irori_ui::dates::{localized_day, relative_time};
use irori_ui::i18n::{t, t_args};
use irori_ui::rich_text::NewsHeading;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, max_h_scroll};
use irori_ui::surface::{hairline_color, hover_wash};
use irori_ui::{Route, navigate};

/// Width of the right editorial sidebar column in `rem`.
pub(crate) const READER_RAIL_REM: f32 = 15.5;
/// Maximum height of the `In this post` list before scrolling internally.
const TOC_MAX_HEIGHT_REM: f32 = 14.5;

/// Render the `In this post` TOC card when a post has at least 2 headings.
pub(crate) fn render_toc_card(
    id_prefix: &str,
    headings: &[NewsHeading],
    active_block_idx: Option<usize>,
    scroll: ScrollHandle,
    offsets: Rc<RefCell<HashMap<usize, Pixels>>>,
    on_select: impl Fn(usize, &mut App) + Clone + 'static,
    cx: &App,
) -> Option<AnyElement> {
    if headings.len() < 2 {
        return None;
    }
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let primary = theme.primary;
    let active_ink = legible(
        primary,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    let hover_bg = hover_wash(cx);
    let border = hairline_color(cx);
    let card_bg = if theme.mode.is_dark() {
        theme.secondary.opacity(0.68)
    } else {
        theme.background
    };

    let mut list = v_flex().w_full().gap_0p5();
    for (pos, heading) in headings.iter().enumerate() {
        let block_idx = heading.block_idx;
        let is_active = active_block_idx.map_or(pos == 0, |active| active == block_idx);
        let indent = if heading.level >= 3 { px(10.) } else { px(0.) };
        let scroll_ref = scroll.clone();
        let offsets_ref = Rc::clone(&offsets);
        let select_cb = on_select.clone();

        list = list.child(
            div()
                .id(ElementId::Name(
                    format!("{id_prefix}-toc-{block_idx}").into(),
                ))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .w_full()
                .pl(px(8.) + indent)
                .pr_2()
                .py_1()
                .rounded(theme.radius)
                .text_xs()
                .truncate()
                .when(is_active, |el| {
                    el.bg(primary.opacity(0.14))
                        .font_semibold()
                        .text_color(active_ink)
                })
                .when(!is_active, |el| {
                    el.text_color(theme.foreground.opacity(0.84))
                        .hover(move |s| s.bg(hover_bg))
                })
                .on_click(move |_, _, cx| {
                    if let Some(&top) = offsets_ref.borrow().get(&block_idx) {
                        let target_y = (top - px(16.)).max(px(0.));
                        scroll_ref.set_offset(point(px(0.), -target_y));
                    }
                    select_cb(block_idx, cx);
                })
                .child(heading.text.clone()),
        );
    }

    Some(
        v_flex()
            .w_full()
            .p_3()
            .gap_2()
            .rounded(theme.radius_lg)
            .bg(card_bg)
            .border_1()
            .border_color(border)
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted)
                    .child(t("manage.news.toc.title")),
            )
            .child(max_h_scroll(
                ElementId::Name(format!("{id_prefix}-toc-scroll").into()),
                rems(TOC_MAX_HEIGHT_REM),
                list,
            ))
            .into_any_element(),
    )
}

/// Format an RFC 3339 `last_played` string as a compact relative timestamp
/// when within 30 days, falling back to a localized calendar date.
fn format_last_played(rfc3339: &str, now_ts: u64) -> String {
    let trimmed = rfc3339.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        let ts = u64::try_from(dt.timestamp()).unwrap_or(0);
        if ts > 0 && now_ts.saturating_sub(ts) <= 30 * 86_400 {
            return relative_time(ts, now_ts).to_string();
        }
    }
    localized_day(trimmed)
}

/// Render the compact `About` card for the selected game inside the Updates rail.
pub(crate) fn render_about_game_card(
    game_id: GameId,
    fallback_title: &str,
    game: Option<&GameInfo>,
    playtime_minutes: u64,
    last_played: Option<&str>,
    now_ts: u64,
    cx: &mut App,
) -> AnyElement {
    let wide_img = game
        .and_then(|g| g.wide_cover_art())
        .map(|url| art_image(url, 480, false, cx));

    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let radius = theme.radius;
    let border = hairline_color(cx);
    let placeholder_bg = theme.muted.opacity(0.35);
    let card_bg = if theme.mode.is_dark() {
        theme.secondary.opacity(0.68)
    } else {
        theme.background
    };

    let title: SharedString = game
        .map(|g| SharedString::from(g.title.clone()))
        .unwrap_or_else(|| SharedString::from(fallback_title.to_owned()));
    let developer = game
        .and_then(|g| g.developer.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let wide_art: AnyElement = match wide_img {
        Some(ArtImage::Ready(img)) => img
            .w_full()
            .h(rems(6.))
            .rounded(radius)
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        _ => h_flex()
            .w_full()
            .h(rems(6.))
            .rounded(radius)
            .items_center()
            .justify_center()
            .bg(placeholder_bg)
            .child(
                Icon::new(IconName::Gamepad2)
                    .size(rems(1.5))
                    .text_color(muted.opacity(0.45)),
            )
            .into_any_element(),
    };

    let playtime_label = (playtime_minutes > 0).then(|| format_about_playtime(playtime_minutes));
    let last_played_label = last_played
        .map(|raw| format_last_played(raw, now_ts))
        .filter(|s| !s.is_empty());
    let show_stats = playtime_label.is_some() || last_played_label.is_some();

    let nav_id = game_id;
    v_flex()
        .w_full()
        .p_3()
        .gap_2p5()
        .rounded(theme.radius_lg)
        .bg(card_bg)
        .border_1()
        .border_color(border)
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(muted)
                .child(t("manage.news.about.title")),
        )
        .child(wide_art)
        .child(
            v_flex()
                .gap_0p5()
                .child(div().text_sm().font_semibold().truncate().child(title))
                .when_some(developer, |v, dev| {
                    v.child(div().text_xs().text_color(muted).truncate().child(dev))
                }),
        )
        .when(show_stats, |v| {
            let mut stats = h_flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .text_xs()
                .text_color(muted);
            if let Some(pt) = playtime_label {
                stats = stats
                    .child(Icon::new(IconName::Clock).xsmall().text_color(muted))
                    .child(pt);
                if last_played_label.is_some() {
                    stats = stats.child("·");
                }
            }
            if let Some(lp) = last_played_label {
                stats = stats.child(lp);
            }
            v.child(stats)
        })
        .child(
            Button::new("news-about-open-game")
                .small()
                .outline()
                .rounded_full()
                .w_full()
                .label(t("manage.news.about.open_game"))
                .on_click(move |_, _, cx| {
                    navigate(Route::Game(nav_id.clone()), cx);
                }),
        )
        .into_any_element()
}

fn format_about_playtime(minutes: u64) -> SharedString {
    let hours = minutes / 60;
    let rem = minutes % 60;
    if hours == 0 {
        t_args(
            "manage.news.about.minutes",
            &[("minutes", &minutes.to_string())],
        )
    } else if rem == 0 {
        t_args("manage.news.about.hours", &[("hours", &hours.to_string())])
    } else {
        t_args(
            "manage.news.about.hours_minutes",
            &[("hours", &hours.to_string()), ("minutes", &rem.to_string())],
        )
    }
}

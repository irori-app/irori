//! Full-screen 10-foot News & Patch Notes reader (`PageView::News`) with a
//! frosted left rail (game card, `LB/RB` filter, scrollable post list) and
//! full native article reader powered by `irori_ui::rich_text`.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::GameInfo;
use irori_services::{GameNewsResult, NewsKind, SteamNewsItem};
use irori_ui::components::{GameCover, StoreLogo};
use irori_ui::i18n::t;
use irori_ui::rich_text::{prepare_steam_news_cached, render_news_blocks};

use super::overview::format_news_timestamp;
use super::preview::{card_box, trunc};
use super::{PageLayout, SUBVIEW_MAX_W};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::text::store_name;
use crate::view::chrome::{active_kind, glyph};
use crate::view::{BigPictureView, Colors, NewsFilter, NewsFocus, PageView};

/// Vertical scroll step in pixels when scrolling an article with D-pad Up/Down.
const READER_SCROLL_STEP_PX: f32 = 160.0;

pub(crate) fn filtered_news(
    res: Option<&GameNewsResult>,
    filter: NewsFilter,
) -> Vec<&SteamNewsItem> {
    let Some(res) = res else {
        return Vec::new();
    };
    res.items
        .iter()
        .filter(|item| match filter {
            NewsFilter::All => true,
            NewsFilter::PatchNotes => item.kind == NewsKind::PatchNotes,
            NewsFilter::News => item.kind != NewsKind::PatchNotes,
        })
        .collect()
}

fn kind_badge(kind: NewsKind, c: Colors) -> (SharedString, gpui_kit::Hsla) {
    match kind {
        NewsKind::PatchNotes => (t("bigpicture.news.patch_notes"), c.green),
        NewsKind::News => (t("bigpicture.news.announcement"), c.blue),
        NewsKind::Promo => (t("bigpicture.news.promo"), c.muted_foreground),
    }
}

impl BigPictureView {
    pub(crate) fn news_input(&mut self, input: GamepadInput, cx: &mut Context<Self>) {
        let Some(page) = self.page.as_mut() else {
            return;
        };
        if input == GamepadInput::Back {
            page.view = PageView::Hero;
            cx.notify();
            return;
        }
        if matches!(input, GamepadInput::PrevPage | GamepadInput::NextPage) {
            let delta = if input == GamepadInput::NextPage {
                1
            } else {
                -1
            };
            page.news_filter = page.news_filter.step(delta);
            page.news_ix = 0;
            page.news_list_scroll.scroll_to_item(0);
            page.news_reader_scroll
                .set_offset(gpui_kit::point(px(0.0), px(0.0)));
            cx.notify();
            return;
        }
        let len = filtered_news(page.extras.news.as_ref(), page.news_filter).len();
        match page.news_focus {
            NewsFocus::List => match input {
                GamepadInput::Up if len > 0 => {
                    page.news_ix = page.news_ix.saturating_sub(1);
                    page.news_list_scroll.scroll_to_item(page.news_ix);
                    page.news_reader_scroll
                        .set_offset(gpui_kit::point(px(0.0), px(0.0)));
                }
                GamepadInput::Down if len > 0 => {
                    page.news_ix = (page.news_ix + 1).min(len - 1);
                    page.news_list_scroll.scroll_to_item(page.news_ix);
                    page.news_reader_scroll
                        .set_offset(gpui_kit::point(px(0.0), px(0.0)));
                }
                GamepadInput::Right | GamepadInput::Confirm => {
                    page.news_focus = NewsFocus::Reader;
                }
                _ => {}
            },
            NewsFocus::Reader => match input {
                GamepadInput::Left => {
                    page.news_focus = NewsFocus::List;
                }
                GamepadInput::Up => {
                    let cur = page.news_reader_scroll.offset();
                    let next_y = (f32::from(cur.y) + READER_SCROLL_STEP_PX).min(0.0);
                    page.news_reader_scroll
                        .set_offset(gpui_kit::point(cur.x, px(next_y)));
                }
                GamepadInput::Down => {
                    let cur = page.news_reader_scroll.offset();
                    let max_y = f32::from(page.news_reader_scroll.max_offset().y);
                    let next_y = (f32::from(cur.y) - READER_SCROLL_STEP_PX).max(-max_y);
                    page.news_reader_scroll
                        .set_offset(gpui_kit::point(cur.x, px(next_y)));
                }
                _ => {}
            },
        }
        cx.notify();
    }

    pub(super) fn render_news_view(
        &self,
        game: &Arc<GameInfo>,
        c: Colors,
        m: Metrics,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(page) = self.page.as_ref() else {
            return div().into_any_element();
        };
        let is_dark = c.background.l < 0.5;
        let reduce_t = irori_ui::theme::reduce_transparency(cx);
        let rail_bg = if reduce_t {
            c.popover
        } else {
            c.background.opacity(if is_dark { 0.74 } else { 0.90 })
        };
        let reader_bg = if reduce_t {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.72 } else { 0.92 })
        };
        let active_overlay = self.overlay.is_some();
        let items = filtered_news(page.extras.news.as_ref(), page.news_filter);
        let active_ix = page.news_ix.min(items.len().saturating_sub(1));
        let selected_item = items.get(active_ix).copied();

        let kind = active_kind(cx);
        let filter_pill = |target: NewsFilter, label: SharedString, cx: &mut Context<Self>| {
            let active = page.news_filter == target;
            div()
                .id(match target {
                    NewsFilter::All => "bp-news-filter-all",
                    NewsFilter::PatchNotes => "bp-news-filter-patch",
                    NewsFilter::News => "bp-news-filter-news",
                })
                .px_2p5()
                .py_1()
                .rounded_full()
                .cursor_pointer()
                .text_xs()
                .font_bold()
                .map(|d| {
                    if active {
                        d.bg(c.primary).text_color(c.primary_foreground)
                    } else {
                        d.text_color(c.muted_foreground)
                            .hover(|s| s.bg(c.foreground.opacity(0.08)).text_color(c.foreground))
                    }
                })
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(p) = this.page.as_mut() {
                        p.news_filter = target;
                        p.news_ix = 0;
                        p.news_list_scroll.scroll_to_item(0);
                        p.news_reader_scroll
                            .set_offset(gpui_kit::point(px(0.0), px(0.0)));
                    }
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
        };

        let filter_bar = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_1()
            .p_1()
            .rounded_full()
            .bg(c.foreground.opacity(0.05))
            .border_1()
            .border_color(c.foreground.opacity(0.10))
            .child(
                div()
                    .px_0p5()
                    .child(glyph(GamepadInput::PrevPage, kind, c, cx)),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_0p5()
                    .child(filter_pill(
                        NewsFilter::All,
                        t("bigpicture.news.filter_all"),
                        cx,
                    ))
                    .child(filter_pill(
                        NewsFilter::PatchNotes,
                        t("bigpicture.news.patch_notes"),
                        cx,
                    ))
                    .child(filter_pill(
                        NewsFilter::News,
                        t("bigpicture.news.announcement"),
                        cx,
                    )),
            )
            .child(
                div()
                    .px_0p5()
                    .child(glyph(GamepadInput::NextPage, kind, c, cx)),
            );

        let rail_game_card = h_flex()
            .w_full()
            .min_w_0()
            .p_2p5()
            .gap_3()
            .items_center()
            .rounded(rems(0.8))
            .bg(c.foreground.opacity(0.05))
            .border_1()
            .border_color(c.foreground.opacity(0.10))
            .child(
                div()
                    .flex_shrink_0()
                    .rounded(rems(0.55))
                    .overflow_hidden()
                    .border_2()
                    .border_color(c.primary.opacity(0.75))
                    .child(
                        GameCover::new(game.clone())
                            .width(rems(2.9))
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
                                t("bigpicture.news.title")
                            ))),
                    ),
            );

        let list_focused = !active_overlay && page.news_focus == NewsFocus::List;
        let post_rows: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let selected = ix == active_ix;
                let focused = list_focused && selected;
                let (badge_label, badge_color) = kind_badge(item.kind, c);
                let date = format_news_timestamp(item.date);
                v_flex()
                    .id(("bp-news-item", ix))
                    .role(Role::MenuItem)
                    .aria_selected(selected)
                    .w_full()
                    .min_w_0()
                    .p_3()
                    .gap_1p5()
                    .rounded(rems(0.75))
                    .border_2()
                    .cursor_pointer()
                    .map(|d| {
                        if focused {
                            d.bg(c.primary.opacity(0.22)).border_color(c.primary)
                        } else if selected {
                            d.bg(c.primary.opacity(0.14))
                                .border_color(c.primary.opacity(0.55))
                        } else {
                            d.bg(c.foreground.opacity(0.04))
                                .border_color(gpui_kit::transparent_black())
                                .hover(|s| s.bg(c.foreground.opacity(0.08)))
                        }
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(badge_color.opacity(0.16))
                                    .text_xs()
                                    .font_bold()
                                    .text_color(badge_color)
                                    .child(badge_label),
                            )
                            .when(!date.is_empty(), |r| {
                                r.child(div().text_xs().text_color(c.muted_foreground).child(date))
                            }),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_bold()
                            .text_color(c.foreground)
                            .line_clamp(2)
                            .child(item.title.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(p) = this.page.as_mut() {
                            p.news_ix = ix;
                            p.news_focus = NewsFocus::Reader;
                            p.news_reader_scroll
                                .set_offset(gpui_kit::point(px(0.0), px(0.0)));
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();

        let left_rail = v_flex()
            .w(rems(23.5))
            .flex_shrink_0()
            .h_full()
            .p_3p5()
            .gap_3()
            .rounded(rems(1.1))
            .bg(rail_bg)
            .border_1()
            .border_color(c.foreground.opacity(0.11))
            .child(rail_game_card)
            .child(filter_bar)
            .child(
                v_flex()
                    .id("bp-news-list-scroll")
                    .track_scroll(&page.news_list_scroll)
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .gap_1p5()
                    .children(post_rows),
            );

        let reader_focused = !active_overlay && page.news_focus == NewsFocus::Reader;
        let reader_pane: AnyElement = match selected_item {
            Some(item) => {
                let (badge_label, badge_color) = kind_badge(item.kind, c);
                let date = format_news_timestamp(item.date);
                let author = item.author.trim();
                let meta = match (!date.is_empty(), !author.is_empty()) {
                    (true, true) => SharedString::from(format!("{date} · {author}")),
                    (true, false) => date,
                    (false, true) => SharedString::from(author.to_string()),
                    (false, false) => SharedString::new_static(""),
                };
                let prep = prepare_steam_news_cached(&item.contents);
                let body_blocks = render_news_blocks(
                    &format!("bp-news:{}:{}", game.id().key(), item.gid),
                    &prep.blocks,
                    rems(20.0),
                    Some(&self.image_cache),
                    None,
                    cx,
                );
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .min_h_0()
                    .rounded(rems(1.1))
                    .bg(reader_bg)
                    .border_2()
                    .border_color(if reader_focused {
                        c.primary.opacity(0.55)
                    } else {
                        c.foreground.opacity(0.11)
                    })
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .id("bp-news-reader-scroll")
                            .track_scroll(&page.news_reader_scroll)
                            .size_full()
                            .overflow_y_scroll()
                            .p_6()
                            .gap_4()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .px_2p5()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(badge_color.opacity(0.18))
                                            .text_xs()
                                            .font_bold()
                                            .text_color(badge_color)
                                            .child(badge_label),
                                    )
                                    .when(!meta.is_empty(), |r| {
                                        r.child(
                                            div()
                                                .text_xs()
                                                .text_color(c.muted_foreground)
                                                .child(meta),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_2xl()
                                    .font_extrabold()
                                    .text_color(c.foreground)
                                    .child(item.title.clone()),
                            )
                            .child(div().w_full().h(px(1.0)).bg(c.foreground.opacity(0.10)))
                            .child(body_blocks),
                    )
                    .into_any_element()
            }
            None => card_box(c)
                .flex_1()
                .p_8()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    Icon::new(IconName::Megaphone)
                        .size(rems(2.0))
                        .text_color(c.muted_foreground),
                )
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(c.muted_foreground)
                        .child(t("bigpicture.news.empty")),
                )
                .into_any_element(),
        };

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
                        .max_w(rems(SUBVIEW_MAX_W))
                        .mx_auto()
                        .gap_6()
                        .items_stretch()
                        .child(left_rail)
                        .child(reader_pane),
                )
                .into_any_element(),
            PageLayout::Narrow => v_flex()
                .flex_1()
                .min_h_0()
                .size_full()
                .px(rems(m.gutter))
                .py_2()
                .gap_3()
                .child(reader_pane)
                .into_any_element(),
        }
    }
}

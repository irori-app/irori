//! Full-screen 10-foot News & Patch Notes reader (`PageView::News`) with a
//! frosted left rail (game card, `LB/RB` filter, scrollable post list) and
//! full native article reader powered by `irori_ui::rich_text`.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::GameInfo;
use irori_services_discover::{GameNewsResult, NewsKind, SteamNewsItem};
use irori_ui::i18n::t;
use irori_ui::rich_text::{prepare_steam_news_cached, render_news_blocks};

use super::SUBVIEW_MAX_W;
use super::overview::format_news_timestamp;
use super::preview::{card_box, rail_bg as page_rail_bg, rail_game_card, split_subview};
use crate::layout::Metrics;
use crate::view::chrome::{active_kind, glyph};
use crate::view::row_helpers::{bp_divider, bp_empty_state, bp_h_box, bp_muted_xs, bp_v_box};
use crate::view::tab_rail::{bp_filter_pill, bp_modal_surface, bp_pill};
use crate::view::{BigPictureView, Colors, NewsFilter, NewsFocus, PageView};
use irori_ui::gamepad::GamepadInput;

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

pub(super) fn kind_badge(kind: NewsKind, c: Colors) -> (SharedString, gpui_kit::Hsla) {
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
                GamepadInput::Up | GamepadInput::Down if len > 0 => {
                    page.news_ix = if input == GamepadInput::Up {
                        page.news_ix.saturating_sub(1)
                    } else {
                        (page.news_ix + 1).min(len - 1)
                    };
                    page.news_list_scroll.scroll_to_item(page.news_ix);
                    page.news_reader_scroll
                        .set_offset(gpui_kit::point(px(0.0), px(0.0)));
                }
                GamepadInput::Right | GamepadInput::Confirm => page.news_focus = NewsFocus::Reader,
                _ => {}
            },
            NewsFocus::Reader => match input {
                GamepadInput::Left => page.news_focus = NewsFocus::List,
                GamepadInput::Up | GamepadInput::Down => {
                    let cur = page.news_reader_scroll.offset();
                    let next_y = if input == GamepadInput::Up {
                        (f32::from(cur.y) + READER_SCROLL_STEP_PX).min(0.0)
                    } else {
                        let max_y = f32::from(page.news_reader_scroll.max_offset().y);
                        (f32::from(cur.y) - READER_SCROLL_STEP_PX).max(-max_y)
                    };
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
        let rail_bg = page_rail_bg(c, 0.74, 0.90, cx);
        let reader_bg = bp_modal_surface(c, 0.72, 0.92, cx);
        let active_overlay = self.overlay.is_some();
        let items = filtered_news(page.extras.news.as_ref(), page.news_filter);
        let active_ix = page.news_ix.min(items.len().saturating_sub(1));
        let selected_item = items.get(active_ix).copied();
        let kind = active_kind(cx);

        let filter_pill =
            |target: NewsFilter, id: &'static str, key: &str, cx: &mut Context<Self>| {
                bp_filter_pill(
                    id,
                    t(key),
                    page.news_filter == target,
                    c,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        if let Some(p) = this.page.as_mut() {
                            p.news_filter = target;
                            p.news_ix = 0;
                            p.news_list_scroll.scroll_to_item(0);
                            p.news_reader_scroll
                                .set_offset(gpui_kit::point(px(0.0), px(0.0)));
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    })),
                )
            };

        let filter_bar = bp_h_box(
            999.0,
            c.foreground.opacity(0.05),
            c.foreground.opacity(0.10),
        )
        .justify_between()
        .gap_1()
        .p_1()
        .child(
            div()
                .px_0p5()
                .child(glyph(GamepadInput::PrevPage, kind, c, cx)),
        )
        .child(
            h_flex().items_center().gap_0p5().children(
                [
                    (
                        NewsFilter::All,
                        "bp-news-filter-all",
                        "bigpicture.news.filter_all",
                    ),
                    (
                        NewsFilter::PatchNotes,
                        "bp-news-filter-patch",
                        "bigpicture.news.patch_notes",
                    ),
                    (
                        NewsFilter::News,
                        "bp-news-filter-news",
                        "bigpicture.news.announcement",
                    ),
                ]
                .into_iter()
                .map(|(f, id, key)| filter_pill(f, id, key, cx)),
            ),
        )
        .child(
            div()
                .px_0p5()
                .child(glyph(GamepadInput::NextPage, kind, c, cx)),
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
                let (bg, bd) = if focused {
                    (c.primary.opacity(0.22), c.primary)
                } else if selected {
                    (c.primary.opacity(0.14), c.primary.opacity(0.55))
                } else {
                    (c.foreground.opacity(0.04), gpui_kit::transparent_black())
                };
                bp_v_box(0.75, bg, bd)
                    .id(("bp-news-item", ix))
                    .role(Role::MenuItem)
                    .aria_selected(selected)
                    .min_w_0()
                    .p_3()
                    .gap_1p5()
                    .border_2()
                    .cursor_pointer()
                    .when(!focused && !selected, |d| {
                        d.hover(|s| s.bg(c.foreground.opacity(0.08)))
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(bp_pill(badge_label, badge_color))
                            .when(!date.is_empty(), |r| r.child(bp_muted_xs(date, c))),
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

        let left_rail = bp_v_box(1.1, rail_bg, c.foreground.opacity(0.11))
            .w(rems(23.5))
            .flex_shrink_0()
            .h_full()
            .p_3p5()
            .gap_3()
            .child(rail_game_card(game, "bigpicture.news.title", 2.9, None, c))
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
            )
            .into_any_element();

        let reader_focused = !active_overlay && page.news_focus == NewsFocus::Reader;
        let reader_pane: AnyElement = match selected_item {
            Some(item) => {
                let (badge_label, badge_color) = kind_badge(item.kind, c);
                let date = format_news_timestamp(item.date);
                let author = item.author.trim();
                let meta: SharedString = match (!date.is_empty(), !author.is_empty()) {
                    (true, true) => format!("{date} · {author}").into(),
                    (true, false) => date,
                    (false, true) => author.to_string().into(),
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
                bp_v_box(
                    1.1,
                    reader_bg,
                    if reader_focused {
                        c.primary.opacity(0.55)
                    } else {
                        c.foreground.opacity(0.11)
                    },
                )
                .flex_1()
                .min_w_0()
                .h_full()
                .min_h_0()
                .border_2()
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
                                .child(bp_pill(badge_label, badge_color))
                                .when(!meta.is_empty(), |r| r.child(bp_muted_xs(meta, c))),
                        )
                        .child(
                            div()
                                .text_2xl()
                                .font_extrabold()
                                .text_color(c.foreground)
                                .child(item.title.clone()),
                        )
                        .child(bp_divider(c))
                        .child(body_blocks),
                )
                .into_any_element()
            }
            None => card_box(c)
                .flex_1()
                .p_8()
                .child(bp_empty_state(
                    IconName::Megaphone,
                    t("bigpicture.news.empty"),
                    c,
                ))
                .into_any_element(),
        };

        split_subview(m, SUBVIEW_MAX_W, left_rail, None, reader_pane)
    }
}

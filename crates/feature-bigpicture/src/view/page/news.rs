//! Full-height 10-foot News & Patch Notes tab (`HeroTab::News`) with a
//! scrollable post list and native article reader powered by
//! `irori_ui_dialogs::rich_text`.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::GameInfo;
use irori_services_discover::{NewsKind, SteamNewsItem};
use irori_ui::i18n::t;
use irori_ui_dialogs::rich_text::{prepare_steam_news_cached, render_news_blocks};

use super::PageLayout;
use super::overview::format_news_timestamp;
use super::preview::{card_box, rail_bg as page_rail_bg};
use crate::layout::Metrics;
use crate::view::row_helpers::{bp_divider, bp_empty_state, bp_muted_xs, bp_v_box};
use crate::view::tab_rail::{bp_modal_surface, bp_pill};
use crate::view::{BigPictureView, Colors, HeroZone, NewsFocus};
use irori_ui::gamepad::GamepadInput;

/// Vertical scroll step in pixels when scrolling an article with D-pad Up/Down.
const READER_SCROLL_STEP_PX: f32 = 160.0;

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
        let len = page.extras.news.as_ref().map_or(0, |r| r.items.len());
        match page.news_focus {
            NewsFocus::List => match input {
                GamepadInput::Up => {
                    if page.news_ix == 0 {
                        page.zone = HeroZone::TabBar;
                    } else if len > 0 {
                        page.news_ix = page.news_ix.saturating_sub(1);
                        page.news_list_scroll.scroll_to_item(page.news_ix);
                        page.news_reader_scroll
                            .set_offset(gpui_kit::point(px(0.0), px(0.0)));
                    }
                }
                GamepadInput::Down if len > 0 => {
                    page.news_ix = (page.news_ix + 1).min(len - 1);
                    page.news_list_scroll.scroll_to_item(page.news_ix);
                    page.news_reader_scroll
                        .set_offset(gpui_kit::point(px(0.0), px(0.0)));
                }
                GamepadInput::Right | GamepadInput::Confirm => page.news_focus = NewsFocus::Reader,
                _ => {}
            },
            NewsFocus::Reader => match input {
                GamepadInput::Left => page.news_focus = NewsFocus::List,
                GamepadInput::Up => {
                    let cur = page.news_reader_scroll.offset();
                    if f32::from(cur.y) >= -1.0 {
                        page.zone = HeroZone::TabBar;
                    } else {
                        let next_y = (f32::from(cur.y) + READER_SCROLL_STEP_PX).min(0.0);
                        page.news_reader_scroll
                            .set_offset(gpui_kit::point(cur.x, px(next_y)));
                    }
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

    fn render_news_post_rows(
        &self,
        items: &[SteamNewsItem],
        active_ix: usize,
        list_focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        items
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
                            p.zone = HeroZone::TabContent;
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
            .collect()
    }

    fn render_news_reader(
        &self,
        game: &GameInfo,
        selected_item: Option<&SteamNewsItem>,
        reader_focused: bool,
        scroll: &gpui_kit::ScrollHandle,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let reader_bg = bp_modal_surface(c, 0.72, 0.92, cx);
        match selected_item {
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
                        .track_scroll(scroll)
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
        }
    }

    pub(super) fn render_news_inline(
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
        let in_content = self.overlay.is_none() && page.zone == HeroZone::TabContent;
        let items: &[SteamNewsItem] = page
            .extras
            .news
            .as_ref()
            .map_or(&[], |r| r.items.as_slice());
        let active_ix = page.news_ix.min(items.len().saturating_sub(1));
        let selected_item = items.get(active_ix);

        let post_rows = self.render_news_post_rows(
            items,
            active_ix,
            in_content && page.news_focus == NewsFocus::List,
            c,
            cx,
        );
        let reader_pane = self.render_news_reader(
            game,
            selected_item,
            in_content && page.news_focus == NewsFocus::Reader,
            &page.news_reader_scroll,
            c,
            cx,
        );

        match PageLayout::of(m.width) {
            PageLayout::Wide => {
                let left_list = bp_v_box(1.1, rail_bg, c.foreground.opacity(0.11))
                    .w(rems(22.0))
                    .flex_shrink_0()
                    .h_full()
                    .p_3()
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
                h_flex()
                    .id("bp-hero-news-inline")
                    .flex_1()
                    .min_h_0()
                    .size_full()
                    .gap_4()
                    .items_stretch()
                    .child(left_list)
                    .child(reader_pane)
                    .into_any_element()
            }
            PageLayout::Narrow => {
                let compact_list = bp_v_box(1.0, rail_bg, c.foreground.opacity(0.11))
                    .w_full()
                    .max_h(rems(12.0))
                    .flex_shrink_0()
                    .p_2p5()
                    .child(
                        v_flex()
                            .id("bp-news-list-scroll")
                            .track_scroll(&page.news_list_scroll)
                            .w_full()
                            .overflow_y_scroll()
                            .gap_1p5()
                            .children(post_rows),
                    );
                v_flex()
                    .id("bp-hero-news-inline")
                    .flex_1()
                    .min_h_0()
                    .size_full()
                    .gap_3()
                    .child(compact_list)
                    .child(div().flex_1().min_h_0().w_full().child(reader_pane))
                    .into_any_element()
            }
        }
    }
}

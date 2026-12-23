//! Time-bucketed feed list, cover-anchored announcement cards with integrated
//! `+N earlier` sibling footers, and empty states for `Stores -> News -> Updates`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    Stateful, StatefulInteractiveElement as _, Styled as _, div, list, point, px, rems,
};
use irori_services_discover::GameNewsEntry;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::{hairline_strong, hover_wash};
use irori_ui::theme::UiColors;

use super::my_games::{FeedListItem, FeedRow, TimeBucket, format_date, store_chip_label};
use super::widgets::{art_box, clear_filters_card, eid, news_empty_card, pill_btn, status_dot};
use super::{NewsSection, badge_style, tonal_badge};
use crate::common::{backend_op, heading_xs, muted_xs, row_between};

const FEED_COVER_PX: u32 = 128;

fn bucket_header(bucket: TimeBucket, pad_bottom: bool, cx: &App) -> AnyElement {
    heading_xs(bucket.label(), cx)
        .w_full()
        .pt_1()
        .when(pad_bottom, |d| d.pb_2p5())
        .px_1()
        .into_any_element()
}

impl NewsSection {
    fn selectable_feed_row(
        &self,
        gid: String,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hover_bg = hover_wash(cx);
        h_flex()
            .id(eid(format!("news-row-{gid}")))
            .keyboard_focusable(cx)
            .cursor_pointer()
            .w_full()
            .when(!selected, |el| el.hover(move |s| s.bg(hover_bg)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_update_gid(&gid, window, cx);
            }))
    }

    pub(super) fn render_feed_virtual_list(
        &self,
        items: Rc<Vec<FeedListItem>>,
        rows: Rc<Vec<FeedRow>>,
        selected_idx: Option<usize>,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let weak = cx.entity().downgrade();
        list(self.my_games.list_state.0.clone(), move |ix, _, cx| {
            let (Some(view), Some(item)) = (weak.upgrade(), items.get(ix).copied()) else {
                return div().into_any_element();
            };
            match item {
                FeedListItem::BucketHeader(bucket) => bucket_header(bucket, true, cx),
                FeedListItem::Group(row_idx) => {
                    let Some(row) = rows.get(row_idx) else {
                        return div().into_any_element();
                    };
                    view.update(cx, |this, cx| {
                        let Some(entry) = this.my_games.snapshot.entries.get(row.entry_idx) else {
                            return div().into_any_element();
                        };
                        div()
                            .w_full()
                            .pb_2p5()
                            .child(this.render_feed_group(row, entry, selected_idx, now_ts, cx))
                            .into_any_element()
                    })
                }
            }
        })
        .size_full()
        .into_any_element()
    }

    pub(super) fn render_feed_list(
        &self,
        rows: &[FeedRow],
        selected_idx: Option<usize>,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut list = v_flex().w_full().gap_2p5();
        let mut last_bucket = None;
        for row in rows {
            if last_bucket != Some(row.bucket) {
                last_bucket = Some(row.bucket);
                list = list.child(bucket_header(row.bucket, false, cx));
            }
            if let Some(entry) = self.my_games.snapshot.entries.get(row.entry_idx) {
                list = list.child(self.render_feed_group(row, entry, selected_idx, now_ts, cx));
            }
        }
        list.into_any_element()
    }

    fn render_feed_group(
        &self,
        row: &FeedRow,
        entry: &GameNewsEntry,
        selected_idx: Option<usize>,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_primary = selected_idx == Some(row.entry_idx);
        let card_body = self.render_feed_card_body(entry, selected_primary, now_ts, cx);
        let c = UiColors::of(cx);
        let dark = cx.theme().mode.is_dark();
        let group_selected = selected_primary
            || row
                .collapsed_siblings
                .iter()
                .any(|&i| selected_idx == Some(i));
        let (bg, border) = if group_selected {
            (
                c.primary.opacity(if dark { 0.12 } else { 0.08 }),
                c.primary.opacity(0.55),
            )
        } else {
            (c.secondary.opacity(0.60), c.hairline)
        };
        let (hover_border, hover_bg) = (hairline_strong(cx), hover_wash(cx));

        let mut group = v_flex()
            .w_full()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(border)
            .bg(bg)
            .overflow_hidden()
            .when(!group_selected, |el| {
                el.hover(move |s| s.border_color(hover_border))
            })
            .child(card_body);

        if !row.collapsed_siblings.is_empty() {
            if row.expanded {
                for &sib_idx in &row.collapsed_siblings {
                    let Some(sib) = self.my_games.snapshot.entries.get(sib_idx) else {
                        continue;
                    };
                    let sib_selected = selected_idx == Some(sib_idx);
                    let sib_unread = self
                        .news_state
                        .is_update_unread(sib.item.date, &sib.item.gid);
                    let sib_title = h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .when(sib_unread, |r| r.child(status_dot(6., c.primary)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .font_medium()
                                .truncate()
                                .child(sib.item.title.clone()),
                        );
                    let sib_row = self
                        .selectable_feed_row(sib.item.gid.clone(), sib_selected, cx)
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .border_t_1()
                        .border_color(c.hairline)
                        .when(sib_selected, |el| el.bg(c.primary.opacity(0.14)))
                        .child(sib_title)
                        .child(muted_xs(format_date(sib.item.date, now_ts), cx).flex_shrink_0());
                    group = group.child(sib_row);
                }
            }

            let group_key = row.group_key.clone();
            let (toggle_icon, toggle_label) = if row.expanded {
                (IconName::ChevronUp, t("manage.news.earlier_hide"))
            } else {
                (
                    IconName::ChevronDown,
                    t_args(
                        "manage.news.earlier_more",
                        &[("count", &row.collapsed_siblings.len().to_string())],
                    ),
                )
            };
            let toggle = h_flex()
                .id(eid(format!("news-grp-{group_key}")))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .w_full()
                .items_center()
                .justify_center()
                .gap_1()
                .py_1p5()
                .px_3()
                .border_t_1()
                .border_color(c.hairline)
                .bg(c.fg.opacity(if dark { 0.025 } else { 0.03 }))
                .hover(move |s| s.bg(hover_bg))
                .text_xs()
                .font_medium()
                .text_color(c.muted)
                .child(toggle_label)
                .child(Icon::new(toggle_icon).xsmall().text_color(c.muted))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.my_games.expanded_groups.remove(&group_key) {
                        this.my_games.expanded_groups.insert(group_key.clone());
                    }
                    cx.notify();
                }));
            group = group.child(toggle);
        }

        group.into_any_element()
    }

    fn render_feed_card_body(
        &self,
        entry: &GameNewsEntry,
        selected: bool,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cover_url = models(cx)
            .library
            .read(cx)
            .snapshot
            .get(&entry.game_id)
            .and_then(|g| g.cover_art().map(str::to_owned));
        let c = UiColors::of(cx);
        let unread = self
            .news_state
            .is_update_unread(entry.item.date, &entry.item.gid);
        let badge = irori_services_discover::classify_news_badge(
            entry.item.kind,
            &entry.item.title,
            &entry.item.tags,
        );
        let (kind_tone, kind_label) = badge_style(badge, cx);

        let cover_thumb = art_box(
            cover_url.as_deref(),
            FEED_COVER_PX,
            Some(&self.images),
            Some((IconName::Gamepad2, rems(0.875))),
            false,
            cx,
        )
        .w(px(44.))
        .h(px(58.))
        .flex_shrink_0()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(c.hairline);

        let game_head = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .when(unread, |r| r.child(status_dot(7., c.primary)))
            .child(
                heading_xs(entry.title.clone(), cx)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            );
        let top_row = row_between()
            .gap_2()
            .child(game_head)
            .child(muted_xs(format_date(entry.item.date, now_ts), cx).flex_shrink_0());
        let badges = h_flex()
            .items_center()
            .flex_wrap()
            .gap_1p5()
            .child(tonal_badge(kind_label, kind_tone, cx))
            .when(entry.via_steam, |r| {
                r.child(tonal_badge(
                    store_chip_label(entry.store, true),
                    c.muted,
                    cx,
                ))
            });
        let text_col = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(top_row)
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .line_clamp(2)
                    .child(entry.item.title.clone()),
            )
            .child(badges);

        self.selectable_feed_row(entry.item.gid.clone(), selected, cx)
            .items_start()
            .gap_2p5()
            .p_3()
            .child(cover_thumb)
            .child(text_col)
            .into_any_element()
    }

    fn select_update_gid(
        &mut self,
        gid: &str,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let changed = self.my_games.selected_gid.as_deref() != Some(gid);
        if changed {
            self.news_video
                .update(cx, |host, cx| host.stop(Some(window), cx));
            self.my_games.selected_gid = Some(gid.to_owned());
            self.my_games.heading_offsets.borrow_mut().clear();
            self.my_games.active_heading = None;
            self.my_games_reader_scroll
                .set_offset(point(px(0.), px(0.)));
        }
        self.set_update_read(gid, true, cx);
        if changed {
            cx.notify();
        }
    }

    pub(super) fn render_my_games_empty(
        &self,
        filtered_out: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if filtered_out {
            return clear_filters_card(
                "news-clear-filters",
                t("manage.news.no_match"),
                cx.listener(|this, _, window, cx| {
                    this.my_games.kind_filter = None;
                    this.my_games.hide_promos = false;
                    this.my_games.unread_only = false;
                    this.my_games.store_filter = None;
                    this.my_games.query.clear();
                    backend_op(cx, |b| {
                        b.settings.update_app(|s| s.news_hide_promos = false)
                    });
                    this.search
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    this.my_games.sync_selection(&this.news_state);
                    cx.notify();
                }),
                cx,
            );
        }
        let btn = pill_btn(
            "news-empty-refresh",
            IconName::RefreshCw,
            t("manage.news.refresh"),
            false,
        )
        .on_click(cx.listener(|this, _, window, cx| this.load_my_games(true, window, cx)));
        news_empty_card(
            IconName::Newspaper,
            UiColors::of(cx).primary,
            t("manage.news.empty"),
            Some(t("manage.news.empty_hint")),
            btn,
            cx,
        )
    }
}

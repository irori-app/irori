//! Time-bucketed feed list, cover-anchored announcement cards with integrated
//! `+N earlier` sibling footers, and empty states for `Stores -> News -> Updates`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    Stateful, StatefulInteractiveElement as _, Styled as _, div, list, point, px, rems,
};
use irori_services_discover::GameNewsEntry;
use irori_ui::components::status_dot;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::{hairline_strong, hover_wash};
use irori_ui::theme::UiColors;

use super::my_games::{FeedListItem, FeedRow, TimeBucket, format_date, store_chip_label};
use super::widgets::{art_box, clear_filters_card, eid, news_empty_card, pill_btn};
use super::{NewsSection, badge_style, tonal_badge};
use crate::common::{backend_op, heading_xs, muted_xs, row_between};

const FEED_COVER_PX: u32 = 384;

fn bucket_header(bucket: TimeBucket, pad_bottom: bool, cx: &App) -> AnyElement {
    heading_xs(bucket.label(), cx)
        .w_full()
        .pt_1()
        .when(pad_bottom, |d| d.pb_2())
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
        let selector = format!("news-row-{gid}");
        h_flex()
            .id(eid(selector.clone()))
            .debug_selector(move || selector.clone())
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
                            .pb_2()
                            .child(this.render_feed_group(row, entry, selected_idx, now_ts, cx))
                            .into_any_element()
                    })
                }
            }
        })
        .size_full()
        .into_any_element()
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
                c.primary.opacity(if dark { 0.14 } else { 0.10 }),
                c.primary.opacity(0.87),
            )
        } else {
            (c.secondary.opacity(0.32), c.hairline)
        };
        let hover_border = hairline_strong(cx);

        let mut group = v_flex()
            .relative()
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
                        .when(sib_unread, |r| r.child(status_dot(px(6.), c.primary)))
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
            let count = row.collapsed_siblings.len();
            let (icon, label) = if row.expanded {
                (IconName::ChevronUp, t("manage.news.earlier_hide"))
            } else if count == 1 {
                (IconName::ChevronDown, t("manage.news.earlier_one"))
            } else {
                (IconName::ChevronDown, t("manage.news.earlier_more"))
            };
            let toggle = super::widgets::active_control(
                pill_btn(
                    eid(format!("news-grp-{group_key}")),
                    icon,
                    label.clone(),
                    false,
                )
                .debug_selector(|| "news-earlier-toggle".into())
                .accessibility_label(format!("{label} ({count})"))
                .when(!row.expanded, |b| {
                    b.child(super::widgets::count_badge(count, group_selected, cx))
                }),
                row.expanded,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.my_games.expanded_groups.remove(&group_key) {
                    this.my_games.expanded_groups.insert(group_key.clone());
                }
                cx.notify();
            }));
            group = group.child(
                h_flex()
                    .w_full()
                    .justify_center()
                    .pb_2()
                    .px_2()
                    .child(toggle),
            );
        }

        group
            .when(group_selected, |v| {
                v.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_2()
                        .bottom_2()
                        .w(rems(0.18))
                        .rounded_full()
                        .bg(c.primary),
                )
            })
            .into_any_element()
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
            .and_then(|g| g.wide_cover_art().map(str::to_owned));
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
        .w(gpui_kit::relative(0.36))
        .max_w(rems(11.5))
        .h(rems(4.45))
        .flex_shrink_0()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(c.hairline);

        let game_head = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .when(unread, |r| r.child(status_dot(px(7.), c.primary)))
            .child(
                div()
                    .text_base()
                    .font_bold()
                    .child(entry.title.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            );
        let top_row = game_head.w_full();
        let badges = h_flex()
            .items_center()
            .flex_wrap()
            .gap_1p5()
            .child(tonal_badge(kind_label, kind_tone, cx))
            .when(entry.via_steam, |r| {
                r.child(tonal_badge(
                    store_chip_label(entry.store.clone(), true),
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
                    .text_color(c.fg.opacity(0.9))
                    .line_clamp(2)
                    .child(entry.item.title.clone()),
            )
            .child(
                row_between()
                    .gap_1()
                    .flex_wrap()
                    .child(badges)
                    .child(muted_xs(format_date(entry.item.date, now_ts), cx).flex_shrink_0()),
            );

        let tip = super::widgets::join_meta(&[&entry.title, &entry.item.title]);
        self.selectable_feed_row(entry.item.gid.clone(), selected, cx)
            .tooltip(move |window, cx| crate::common::plain_tooltip(tip.clone(), window, cx))
            .items_center()
            .gap_2p5()
            .p_2()
            .child(cover_thumb)
            .child(text_col)
            .into_any_element()
    }

    pub(super) fn select_update_gid(
        &mut self,
        gid: &str,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        self.my_games.compact_reader =
            !super::widgets::is_wide(&self.body_width, super::my_games::SPLIT_MIN_REM, window);
        if self.my_games.compact_reader {
            self.focus_handle.focus(window, cx);
        }
        self.my_games.reading_unread = self.my_games.unread_only.then(|| gid.to_owned());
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
        cx.notify();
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
                    this.my_games.reading_unread = None;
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

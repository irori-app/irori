//! Time-bucketed feed list, cover-anchored announcement cards with integrated
//! `+N earlier` sibling footers, and empty states for `Stores -> News -> Updates`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, list,
    point, px, rems,
};
use irori_services::GameNewsEntry;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, panel};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash, icon_halo};

use super::my_games::{FeedListItem, FeedRow, TimeBucket, format_date, store_chip_label};
use super::{NewsSection, badge_style, tonal_badge};
use crate::common::backend_op;

/// Small thumbnail decode bucket for feed list covers (~10x fewer bytes than 720px).
const FEED_COVER_PX: u32 = 128;

impl NewsSection {
    pub(super) fn render_feed_virtual_list(
        &self,
        items: Rc<Vec<FeedListItem>>,
        rows: Rc<Vec<FeedRow>>,
        selected_idx: Option<usize>,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let weak = cx.entity().downgrade();
        list(self.my_games.list_state.clone(), move |ix, _, cx| {
            let Some(view) = weak.upgrade() else {
                return div().into_any_element();
            };
            let Some(item) = items.get(ix).copied() else {
                return div().into_any_element();
            };
            match item {
                FeedListItem::BucketHeader(bucket) => {
                    let muted = cx.theme().muted_foreground;
                    div()
                        .w_full()
                        .pt_1()
                        .pb_2p5()
                        .px_1()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(bucket.label())
                        .into_any_element()
                }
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
        let muted = cx.theme().muted_foreground;
        let mut list = v_flex().w_full().gap_2p5();
        let mut last_bucket: Option<TimeBucket> = None;

        for row in rows {
            if last_bucket != Some(row.bucket) {
                last_bucket = Some(row.bucket);
                list = list.child(
                    div()
                        .pt_1()
                        .px_1()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(row.bucket.label()),
                );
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

        let theme = cx.theme();
        let primary = theme.primary;
        let muted = theme.muted_foreground;
        let group_selected = selected_primary
            || row
                .collapsed_siblings
                .iter()
                .any(|&idx| selected_idx == Some(idx));
        let bg = if group_selected {
            primary.opacity(if theme.mode.is_dark() { 0.12 } else { 0.08 })
        } else {
            theme.secondary.opacity(0.60)
        };
        let border = if group_selected {
            primary.opacity(0.55)
        } else {
            hairline_color(cx)
        };
        let hover_border = hairline_strong(cx);
        let divider = hairline_color(cx);
        let hover_bg = hover_wash(cx);

        let mut group = v_flex()
            .w_full()
            .rounded(theme.radius_lg)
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
                    if let Some(sib) = self.my_games.snapshot.entries.get(sib_idx) {
                        let sib_selected = selected_idx == Some(sib_idx);
                        let sib_gid = sib.item.gid.clone();
                        let sib_unread = self
                            .news_state
                            .is_update_unread(sib.item.date, &sib.item.gid);
                        let sib_date = format_date(sib.item.date, now_ts);
                        group = group.child(
                            h_flex()
                                .id(ElementId::Name(format!("news-row-{}", sib.item.gid).into()))
                                .keyboard_focusable(cx)
                                .cursor_pointer()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px_3()
                                .py_2()
                                .border_t_1()
                                .border_color(divider)
                                .when(sib_selected, |el| el.bg(primary.opacity(0.14)))
                                .when(!sib_selected, |el| el.hover(move |s| s.bg(hover_bg)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_update_gid(&sib_gid, window, cx);
                                }))
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap_1p5()
                                        .when(sib_unread, |r| {
                                            r.child(
                                                div()
                                                    .w(px(6.))
                                                    .h(px(6.))
                                                    .flex_shrink_0()
                                                    .rounded_full()
                                                    .bg(primary),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_xs()
                                                .font_medium()
                                                .truncate()
                                                .child(sib.item.title.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(sib_date),
                                ),
                        );
                    }
                }
            }

            let group_key = row.group_key.clone();
            let toggle_icon = if row.expanded {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            };
            let toggle_label = if row.expanded {
                t("manage.news.earlier_hide")
            } else {
                t_args(
                    "manage.news.earlier_more",
                    &[("count", &row.collapsed_siblings.len().to_string())],
                )
            };
            let footer_bg =
                theme
                    .foreground
                    .opacity(if theme.mode.is_dark() { 0.025 } else { 0.03 });
            group = group.child(
                h_flex()
                    .id(ElementId::Name(format!("news-grp-{group_key}").into()))
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .py_1p5()
                    .px_3()
                    .border_t_1()
                    .border_color(divider)
                    .bg(footer_bg)
                    .hover(move |s| s.bg(hover_bg))
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .child(toggle_label)
                    .child(Icon::new(toggle_icon).xsmall().text_color(muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.my_games.expanded_groups.remove(&group_key) {
                            this.my_games.expanded_groups.insert(group_key.clone());
                        }
                        cx.notify();
                    })),
            );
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
        let cover_art = cover_url
            .as_deref()
            .map(|url| art_image(url, FEED_COVER_PX, false, cx));

        let theme = cx.theme();
        let primary = theme.primary;
        let muted = theme.muted_foreground;
        let radius = theme.radius;
        let hover_bg = hover_wash(cx);
        let placeholder_bg = theme.muted.opacity(0.35);
        let border = hairline_color(cx);

        let unread = self
            .news_state
            .is_update_unread(entry.item.date, &entry.item.gid);
        let gid = entry.item.gid.clone();
        let date = format_date(entry.item.date, now_ts);
        let badge = irori_services::classify_news_badge(
            entry.item.kind,
            &entry.item.title,
            &entry.item.tags,
        );
        let (kind_tone, kind_label) = badge_style(badge, cx);

        let cover_thumb: AnyElement = match cover_art {
            Some(ArtImage::Ready(img)) => img
                .image_cache(&self.images)
                .w(px(44.))
                .h(px(58.))
                .flex_shrink_0()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            _ => h_flex()
                .w(px(44.))
                .h(px(58.))
                .flex_shrink_0()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .bg(placeholder_bg)
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Gamepad2)
                        .small()
                        .text_color(muted.opacity(0.45)),
                )
                .into_any_element(),
        };

        h_flex()
            .id(ElementId::Name(
                format!("news-row-{}", entry.item.gid).into(),
            ))
            .keyboard_focusable(cx)
            .cursor_pointer()
            .w_full()
            .items_start()
            .gap_2p5()
            .p_3()
            .when(!selected, |el| el.hover(move |s| s.bg(hover_bg)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_update_gid(&gid, window, cx);
            }))
            .child(cover_thumb)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .when(unread, |r| {
                                        r.child(
                                            div()
                                                .w(px(7.))
                                                .h(px(7.))
                                                .flex_shrink_0()
                                                .rounded_full()
                                                .bg(primary),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(muted)
                                            .truncate()
                                            .child(entry.title.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(date),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .line_clamp(2)
                            .child(entry.item.title.clone()),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .flex_wrap()
                            .gap_1p5()
                            .child(tonal_badge(kind_label, kind_tone, cx))
                            .when(entry.via_steam, |r| {
                                r.child(tonal_badge(store_chip_label(entry.store, true), muted, cx))
                            }),
                    ),
            )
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
        self.mark_update_read(gid, cx);
        if changed {
            cx.notify();
        }
    }

    pub(super) fn render_my_games_empty(
        &self,
        filtered_out: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        if filtered_out {
            return panel(cx)
                .w_full()
                .p_6()
                .gap_3()
                .items_start()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2p5()
                        .child(icon_halo(IconName::SearchX, theme.info, rems(2.), cx))
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child(t("manage.news.no_match")),
                        ),
                )
                .child(
                    Button::new("news-clear-filters")
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::RotateCcw)
                        .label(t("manage.news.clear_filters"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.my_games.kind_filter = None;
                            this.my_games.hide_promos = false;
                            this.my_games.unread_only = false;
                            this.my_games.store_filter = None;
                            this.my_games.query.clear();
                            backend_op(cx, |b| {
                                b.settings.update_app(|s| s.news_hide_promos = false);
                            });
                            this.search.update(cx, |input, cx| {
                                input.set_value("", window, cx);
                            });
                            this.my_games.sync_selection(&this.news_state);
                            cx.notify();
                        })),
                )
                .into_any_element();
        }
        panel(cx)
            .w_full()
            .p_6()
            .gap_3()
            .items_start()
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(icon_halo(IconName::Newspaper, theme.primary, rems(2.), cx))
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(div().text_sm().font_medium().child(t("manage.news.empty")))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.news.empty_hint")),
                            ),
                    ),
            )
            .child(
                Button::new("news-empty-refresh")
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .label(t("manage.news.refresh"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.load_my_games(true, window, cx);
                    })),
            )
            .into_any_element()
    }
}

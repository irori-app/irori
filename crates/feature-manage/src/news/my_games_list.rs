//! Time-bucketed feed list, announcement cards, and empty states for
//! `Stores -> News -> My games`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_services::{GameNewsEntry, NewsKind};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, panel};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash, icon_halo};

use super::my_games::{FeedRow, TimeBucket, format_date, store_chip_label};
use super::{NewsSection, tonal_badge};
use crate::common::backend_op;

impl NewsSection {
    pub(super) fn render_feed_list(
        &self,
        rows: &[FeedRow],
        selected_idx: Option<usize>,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut list = v_flex().w_full().gap_2();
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
                list = list.child(self.render_feed_card(
                    entry,
                    selected_idx == Some(row.entry_idx),
                    false,
                    now_ts,
                    cx,
                ));
            }
            if !row.collapsed_siblings.is_empty() {
                if row.expanded {
                    for &sib_idx in &row.collapsed_siblings {
                        if let Some(sib) = self.my_games.snapshot.entries.get(sib_idx) {
                            list = list.child(self.render_feed_card(
                                sib,
                                selected_idx == Some(sib_idx),
                                true,
                                now_ts,
                                cx,
                            ));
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
                list = list.child(
                    div().pl_2().child(
                        Button::new(ElementId::Name(format!("news-grp-{group_key}").into()))
                            .xsmall()
                            .ghost()
                            .rounded_full()
                            .icon(toggle_icon)
                            .label(toggle_label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.my_games.expanded_groups.remove(&group_key) {
                                    this.my_games.expanded_groups.insert(group_key.clone());
                                }
                                cx.notify();
                            })),
                    ),
                );
            }
        }

        list.into_any_element()
    }

    fn render_feed_card(
        &self,
        entry: &GameNewsEntry,
        selected: bool,
        indented: bool,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let primary = theme.primary;
        let muted = theme.muted_foreground;
        let bg = if selected {
            primary.opacity(0.12)
        } else {
            theme.secondary.opacity(0.60)
        };
        let border = if selected {
            primary.opacity(0.55)
        } else {
            hairline_color(cx)
        };
        let hover_bg = hover_wash(cx);
        let hover_border = hairline_strong(cx);
        let radius = theme.radius_lg;
        let unread = self.my_games.session_last_visited_at > 0
            && entry.item.date > self.my_games.session_last_visited_at;
        let gid = entry.item.gid.clone();
        let date = format_date(entry.item.date, now_ts);
        let (kind_tone, kind_label) = match entry.item.kind {
            NewsKind::PatchNotes => (theme.success, t("manage.news.filter.patches")),
            NewsKind::News => (theme.info, t("manage.news.filter.news")),
            NewsKind::Promo => (muted, t("manage.news.filter.promo")),
        };

        v_flex()
            .id(ElementId::Name(
                format!("news-row-{}", entry.item.gid).into(),
            ))
            .keyboard_focusable(cx)
            .cursor_pointer()
            .w_full()
            .when(indented, |el| el.ml_3())
            .p_3()
            .gap_1p5()
            .rounded(radius)
            .border_1()
            .border_color(border)
            .bg(bg)
            .when(!selected, |el| {
                el.hover(move |s| s.bg(hover_bg).border_color(hover_border))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.my_games.selected_gid.as_deref() != Some(gid.as_str()) {
                    this.news_video
                        .update(cx, |host, cx| host.stop(Some(window), cx));
                    this.my_games.selected_gid = Some(gid.clone());
                    cx.notify();
                }
            }))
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
                    .font_medium()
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
                        r.child(tonal_badge(
                            store_chip_label(entry.store, true),
                            theme.muted_foreground,
                            cx,
                        ))
                    }),
            )
            .into_any_element()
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
                            this.my_games.query.clear();
                            backend_op(cx, |b| {
                                b.settings.update_app(|s| s.news_hide_promos = false);
                            });
                            this.search.update(cx, |input, cx| {
                                input.set_value("", window, cx);
                            });
                            this.my_games.sync_selection();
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

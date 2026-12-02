//! Installed games list tab rendering for `StoragePanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div, rems, uniform_list,
};
use irori_core::util::format_bytes;
use irori_services::storage::StorageReport;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::caption;

use crate::widgets::muted;

use super::model::*;
use super::rows::game_row;
use super::{GAME_ROW_REM, GAME_ROWS, StoragePanel};

impl StoragePanel {
    pub(super) fn render_games(
        &self,
        report: &StorageReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::of(cx);
        let rows = self.cached_rows.clone();
        let count = rows.len();
        let filtered_bytes: u64 = rows.iter().map(|r| r.game.bytes).sum();
        let never_count = report
            .disks
            .iter()
            .enumerate()
            .filter(|(ix, _)| self.selected_drive.is_none_or(|sel| sel == *ix))
            .flat_map(|(_, d)| d.games.iter())
            .filter(|g| g.last_played.is_none())
            .count();
        let has_filters = self.selected_drive.is_some()
            || self.only_never_played
            || self.only_managed
            || !self.search_query.trim().is_empty();
        let sort_btn = |id: &'static str, sort: GameSort, label: &str| {
            Button::new(id)
                .small()
                .when(self.sort == sort, |b| b.primary())
                .when(self.sort != sort, |b| b.ghost())
                .label(t(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.sort = sort;
                    this.rebuild_game_rows(cx);
                    cx.notify();
                }))
        };
        let header = h_flex()
            .w_full()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(p.border)
            .justify_between()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(
                h_flex()
                    .gap_2p5()
                    .items_baseline()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.storage.game_list")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted_fg)
                            .child(format!("{count} · {}", format_bytes(filtered_bytes))),
                    ),
            )
            .child(
                seg_bar(p)
                    .child(sort_btn(
                        "storage-sort-size",
                        GameSort::Size,
                        "settings.storage.sort_size",
                    ))
                    .child(sort_btn(
                        "storage-sort-played",
                        GameSort::LastPlayed,
                        "settings.storage.sort_last_played",
                    ))
                    .child(sort_btn(
                        "storage-sort-name",
                        GameSort::Name,
                        "settings.storage.sort_name",
                    )),
            );
        let toolbar = h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(p.border)
            .bg(p.bg.opacity(0.45))
            .justify_between()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(14.))
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div().w(rems(16.)).max_w_full().child(
                            Input::new(&self.search)
                                .id("storage-games-search")
                                .small()
                                .aria_label(t("settings.storage.search_games"))
                                .prefix(Icon::new(IconName::Search).small())
                                .cleanable(true),
                        ),
                    )
                    .child(
                        Button::new("storage-filter-never")
                            .small()
                            .when(self.only_never_played, |b| b.primary())
                            .when(!self.only_never_played, |b| b.outline())
                            .label(t_args(
                                "settings.storage.filter_never_played",
                                &[("count", &never_count.to_string())],
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.only_never_played = !this.only_never_played;
                                this.rebuild_game_rows(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("storage-filter-managed")
                            .small()
                            .when(self.only_managed, |b| b.primary())
                            .when(!self.only_managed, |b| b.outline())
                            .label(t("settings.storage.filter_managed"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.only_managed = !this.only_managed;
                                this.rebuild_game_rows(cx);
                                cx.notify();
                            })),
                    ),
            )
            .when(has_filters, |h| {
                h.child(
                    Button::new("storage-clear-filters")
                        .ghost()
                        .small()
                        .label(t("settings.storage.clear_filters"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.clear_filters(window, cx)),
                        ),
                )
            });
        let table_head = h_flex()
            .w_full()
            .px_4()
            .py_2()
            .gap_3()
            .border_b_1()
            .border_color(p.border)
            .bg(p.bg.opacity(0.35))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(caption(t("settings.storage.col_game"), cx)),
            )
            .child(
                div()
                    .w(rems(8.))
                    .flex_shrink_0()
                    .child(caption(t("settings.storage.col_share"), cx)),
            )
            .child(
                div()
                    .w(rems(5.5))
                    .flex_shrink_0()
                    .text_right()
                    .child(caption(t("settings.storage.col_size"), cx)),
            )
            .child(
                div()
                    .w(rems(6.75))
                    .flex_shrink_0()
                    .text_right()
                    .child(caption(t("settings.storage.col_actions"), cx)),
            );
        let body: AnyElement = if count == 0 {
            div()
                .p_6()
                .text_center()
                .child(muted(t("settings.storage.no_games_match"), cx))
                .into_any_element()
        } else {
            let list = uniform_list("storage-games", count, move |range, _, cx| {
                range
                    .filter_map(|ix| rows.get(ix).map(|row| game_row(ix, row, cx)))
                    .collect()
            })
            .w_full()
            .h(rems(GAME_ROW_REM * count.clamp(1, GAME_ROWS) as f32));
            div()
                .image_cache(self.images.clone())
                .w_full()
                .child(list)
                .into_any_element()
        };
        card_box(p)
            .child(header)
            .child(toolbar)
            .child(table_head)
            .child(body)
            .into_any_element()
    }
}

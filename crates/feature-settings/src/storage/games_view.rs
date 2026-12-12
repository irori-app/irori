//! Installed games list tab rendering for `StoragePanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement, ParentElement as _, Styled as _, Window, div,
    rems, uniform_list,
};
use irori_core::util::format_bytes;
use irori_services::storage::StorageReport;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;

use crate::widgets::{CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, muted};

use super::model::*;
use super::rows::game_row;
use super::{COMPACT_VIEWPORT_REM, GAME_ROW_REM, GAME_ROWS, StoragePanel};

impl StoragePanel {
    pub(super) fn render_games(
        &self,
        report: &StorageReport,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::of(cx);
        let compact = visible_size(window).width < window.rem_size() * COMPACT_VIEWPORT_REM;
        let show_share_bar = !compact;
        let show_drive_pill = self.selected_drive.is_none() && report.disks.len() > 1;
        let rows = self.cached_rows.clone();
        let count = rows.len();
        let filtered_bytes: u64 = rows.iter().map(|r| r.game.bytes).sum();
        let mut never_count = 0usize;
        let mut has_managed = false;
        let mut has_unmanaged = false;
        for g in report
            .disks
            .iter()
            .enumerate()
            .filter(|(ix, _)| self.selected_drive.is_none_or(|sel| sel == *ix))
            .flat_map(|(_, d)| d.games.iter())
        {
            if g.last_played.is_none() {
                never_count += 1;
            }
            if g.id.runner.manages_installs() {
                has_managed = true;
            } else {
                has_unmanaged = true;
            }
        }
        let show_never_filter = never_count > 0 || self.only_never_played;
        let show_managed_filter = (has_managed && has_unmanaged) || self.only_managed;
        let has_filters = self.selected_drive.is_some()
            || self.only_never_played
            || self.only_managed
            || !self.search_query.trim().is_empty();
        let sort_items: Vec<SegmentedOption> = [
            (
                "storage-sort-size",
                GameSort::Size,
                "settings.storage.sort_size",
            ),
            (
                "storage-sort-played",
                GameSort::LastPlayed,
                "settings.storage.sort_last_played",
            ),
            (
                "storage-sort-name",
                GameSort::Name,
                "settings.storage.sort_name",
            ),
        ]
        .into_iter()
        .map(|(id, sort, label)| SegmentedOption {
            id: ElementId::Name(id.into()),
            debug_id: id.to_string(),
            label: t(label),
            tooltip: None,
            selected: self.sort == sort,
            on_click: Box::new(cx.listener(move |this, _, _, cx| {
                this.sort = sort;
                this.rebuild_game_rows(cx);
                cx.notify();
            })),
        })
        .collect();
        let toolbar = h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(p.border)
            .justify_between()
            .items_center()
            .flex_wrap()
            .gap_x_3()
            .gap_y_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(14.))
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_baseline()
                            .mr_1()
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
                        capsule_input_shell(cx)
                            .w(rems(if compact { 13. } else { 15. }))
                            .max_w_full()
                            .child(
                                Input::new(&self.search)
                                    .id("storage-games-search")
                                    .appearance(false)
                                    .small()
                                    .aria_label(t("settings.storage.search_games"))
                                    .prefix(Icon::new(IconName::Search).small())
                                    .cleanable(true),
                            ),
                    )
                    .when(show_never_filter, |h| {
                        h.child(
                            Button::new("storage-filter-never")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .selected(self.only_never_played)
                                .label(if never_count > 0 {
                                    t_args(
                                        "settings.storage.filter_never_played",
                                        &[("count", &never_count.to_string())],
                                    )
                                } else {
                                    t("settings.storage.played_never")
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.only_never_played = !this.only_never_played;
                                    this.rebuild_game_rows(cx);
                                    cx.notify();
                                })),
                        )
                    })
                    .when(show_managed_filter, |h| {
                        h.child(
                            Button::new("storage-filter-managed")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .selected(self.only_managed)
                                .label(t("settings.storage.filter_managed"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.only_managed = !this.only_managed;
                                    this.rebuild_game_rows(cx);
                                    cx.notify();
                                })),
                        )
                    })
                    .when(has_filters, |h| {
                        h.child(
                            Button::new("storage-clear-filters")
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.storage.clear_filters"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_filters(window, cx)
                                })),
                        )
                    }),
            )
            .child(capsule_choice(sort_items, false, cx));
        let body: AnyElement = if count == 0 {
            div()
                .p_6()
                .text_center()
                .child(muted(t("settings.storage.no_games_match"), cx))
                .into_any_element()
        } else {
            let list = uniform_list("storage-games", count, move |range, _, cx| {
                range
                    .filter_map(|ix| {
                        rows.get(ix)
                            .map(|row| game_row(ix, row, show_drive_pill, show_share_bar, cx))
                    })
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
        card_box(p).child(toolbar).child(body).into_any_element()
    }
}

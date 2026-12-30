//! Installed games list tab rendering for `StoragePanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div, rems,
};
use irori_core::util::format_bytes;
use irori_services_prefixes::storage::StorageReport;
use irori_ui::UiColors;
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;

use crate::widgets::{SegmentedOption, capsule_choice, capsule_input_shell, muted};

use super::model::*;
use super::rows::game_row;
use super::{COMPACT_VIEWPORT_REM, INITIAL_GAME_ROWS, StoragePanel};

impl StoragePanel {
    pub(super) fn render_games(
        &self,
        report: &StorageReport,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let compact = visible_size(window).width < window.rem_size() * COMPACT_VIEWPORT_REM;
        let show_share_bar = !compact;
        let show_drive_pill = self.selected_drive.is_none() && report.disks.len() > 1;
        let rows = self.cached_rows.clone();
        let count = rows.len();
        let filtered_bytes: u64 = rows.iter().map(|r| r.game.bytes).sum();
        let (mut never_count, mut has_managed, mut has_unmanaged) = (0usize, false, false);
        for g in report
            .disks
            .iter()
            .enumerate()
            .filter(|(ix, _)| self.selected_drive.is_none_or(|sel| sel == *ix))
            .flat_map(|(_, d)| d.games.iter())
        {
            never_count += usize::from(g.last_played.is_none());
            has_managed |= g.id.runner.manages_installs();
            has_unmanaged |= !g.id.runner.manages_installs();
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
                t("settings.storage.sort_size"),
            ),
            (
                "storage-sort-played",
                GameSort::LastPlayed,
                t("settings.storage.sort_last_played"),
            ),
            (
                "storage-sort-name",
                GameSort::Name,
                t("settings.storage.sort_name"),
            ),
        ]
        .into_iter()
        .map(|(id, sort, label)| SegmentedOption {
            id: ElementId::Name(id.into()),
            debug_id: id.to_string(),
            label,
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
            .border_color(c.hairline)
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
                                    .text_color(c.muted)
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
                        let mut btn = CapsuleBtn::outline(
                            "storage-filter-never",
                            if never_count > 0 {
                                t_args(
                                    "settings.storage.filter_never_played",
                                    &[("count", &never_count.to_string())],
                                )
                            } else {
                                t("settings.storage.played_never")
                            },
                        );
                        btn.toggled = Some(self.only_never_played);
                        btn.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.only_never_played = !this.only_never_played;
                            this.rebuild_game_rows(cx);
                            cx.notify();
                        })));
                        h.child(btn)
                    })
                    .when(show_managed_filter, |h| {
                        let mut btn = CapsuleBtn::outline(
                            "storage-filter-managed",
                            t("settings.storage.filter_managed"),
                        );
                        btn.toggled = Some(self.only_managed);
                        btn.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.only_managed = !this.only_managed;
                            this.rebuild_game_rows(cx);
                            cx.notify();
                        })));
                        h.child(btn)
                    })
                    .when(has_filters, |h| {
                        let mut btn = CapsuleBtn::ghost(
                            "storage-clear-filters",
                            t("settings.storage.clear_filters"),
                        );
                        btn.on_click = Some(Box::new(
                            cx.listener(|this, _, w, cx| this.clear_filters(w, cx)),
                        ));
                        h.child(btn)
                    }),
            )
            .child(capsule_choice(sort_items, false, cx));

        let body = self.render_games_body(&rows, show_drive_pill, show_share_bar, cx);
        card_box(cx).child(toolbar).child(body).into_any_element()
    }

    fn render_games_body(
        &self,
        rows: &[super::rows::GameRow],
        show_drive_pill: bool,
        show_share_bar: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = rows.len();
        if count == 0 {
            return div()
                .p_6()
                .text_center()
                .child(muted(t("settings.storage.no_games_match"), cx))
                .into_any_element();
        }
        let c = UiColors::of(cx);
        let visible = if self.show_all_games {
            count
        } else {
            count.min(INITIAL_GAME_ROWS)
        };
        let show_all = self.show_all_games;
        let toggle_row = (count > INITIAL_GAME_ROWS).then(|| {
            let mut btn = CapsuleBtn::ghost(
                "storage-games-toggle-all",
                if show_all {
                    t("settings.storage.show_fewer")
                } else {
                    t_args(
                        "settings.storage.show_all_items",
                        &[("count", &count.to_string())],
                    )
                },
            );
            btn.size = Size::XSmall;
            btn.icon = Some(if show_all {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            });
            btn.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
                this.show_all_games = !this.show_all_games;
                cx.notify();
            })));
            h_flex()
                .w_full()
                .px_4()
                .py_2()
                .border_t_1()
                .border_color(c.hairline)
                .justify_center()
                .child(btn)
        });
        v_flex()
            .image_cache(self.images.clone())
            .w_full()
            .children(rows.iter().take(visible).enumerate().map(|(ix, row)| {
                div()
                    .debug_selector(move || format!("storage-game-row-{ix}"))
                    .child(game_row(ix, row, show_drive_pill, show_share_bar, cx))
            }))
            .children(toggle_row)
            .into_any_element()
    }
}

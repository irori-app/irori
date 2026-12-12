//! Storage tabs bar, compact drive cards, and synced treemap rendering for `StoragePanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, relative, rems,
};
use irori_core::util::format_bytes;
use irori_services::storage::{DiskUsage, Holding, StorageReport};
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, caption, visible_size};
use irori_ui::{Route, models, navigate};

use crate::treemap;
use crate::widgets::{CAPSULE_RADIUS, plain_tooltip};

use super::model::*;
use super::rows::{tile_frame, tile_label, wrap_tile};
use super::{
    COMPACT_VIEWPORT_REM, DRIVE_WARN_PERCENT, LABEL_MIN, StoragePanel, StorageTab, TILE_ART_PX,
    TREEMAP_ASPECT, TREEMAP_COMPACT_REM, TREEMAP_REM,
};

impl StoragePanel {
    pub(super) fn render_tabs(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
        let game_count: usize = report.disks.iter().map(|d| d.games.len()).sum();
        let chosen_bytes = self.selected_cleanup_bytes();
        let games_badge: Option<SharedString> =
            (game_count > 0).then(|| game_count.to_string().into());
        let cleanup_badge: Option<SharedString> =
            (chosen_bytes > 0).then(|| SharedString::from(format_bytes(chosen_bytes)));
        div()
            .w_full()
            .child(
                CapsuleTabs::new("storage-tabs")
                    .selected_index(usize::from(self.active_tab == StorageTab::Cleanup))
                    .child(
                        CapsuleTab::new(t("settings.storage.tab.games"))
                            .icon(IconName::Gamepad2)
                            .opt_badge(games_badge),
                    )
                    .child(
                        CapsuleTab::new(t("settings.storage.tab.cleanup"))
                            .icon(IconName::BrushCleaning)
                            .opt_badge(cleanup_badge),
                    )
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.active_tab = if *ix == 1 {
                            StorageTab::Cleanup
                        } else {
                            StorageTab::Games
                        };
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_drives(
        &self,
        report: &StorageReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::of(cx);
        let mapped_ix = self.active_treemap_drive(report);
        let multi_drive = report.disks.len() > 1;
        let filter_info: Option<AnyElement> = self
            .selected_drive
            .and_then(|ix| report.disks.get(ix))
            .map(|disk| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_xs().text_color(p.muted_fg).child(t_args(
                        "settings.storage.filtering_drive",
                        &[("drive", &disk.drive.label())],
                    )))
                    .child(
                        Button::new("storage-show-all-drives")
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.storage.show_all_drives"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selected_drive = None;
                                this.rebuild_game_rows(cx);
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            });
        let cards: Vec<AnyElement> = report
            .disks
            .iter()
            .enumerate()
            .map(|(ix, disk)| {
                let show_mapped_cue =
                    multi_drive && self.selected_drive.is_none() && ix == mapped_ix;
                self.render_disk(ix, disk, show_mapped_cue, report, cx)
            })
            .collect();
        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(caption(t("settings.storage.drives"), cx))
                    .children(filter_info),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_3()
                    .children(cards),
            )
            .into_any_element()
    }

    fn render_disk(
        &self,
        ix: usize,
        disk: &DiskUsage,
        show_mapped_cue: bool,
        report: &StorageReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::of(cx);
        let drive = &disk.drive;
        let selected = self.selected_drive == Some(ix);
        let used_pct = if drive.total > 0 {
            ((drive.used() as f64 / drive.total as f64) * 100.0).round() as u64
        } else {
            0
        };
        let parts = [
            (t("settings.storage.games"), disk.games_bytes(), p.charts[0]),
            (
                t("settings.storage.support"),
                disk.support_bytes(),
                p.charts[1],
            ),
            (t("settings.storage.other"), disk.other_bytes(), p.charts[2]),
        ];
        let total = drive.total.max(1) as f32;
        let bar = h_flex()
            .w_full()
            .h(rems(0.45))
            .rounded_full()
            .overflow_hidden()
            .bg(p.track)
            .children(parts.iter().filter(|(_, b, _)| *b > 0).map(|(_, b, c)| {
                div()
                    .h_full()
                    .w(relative((*b as f32 / total).clamp(0., 1.)))
                    .bg(*c)
            }));
        let legend = h_flex()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1()
            .text_xs()
            .text_color(p.muted_fg)
            .children(parts.iter().filter(|(_, b, _)| *b > 0).map(|(l, b, c)| {
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(div().size_2().rounded_full().bg(*c))
                    .child(t_args(
                        "settings.storage.legend",
                        &[("what", l), ("size", &format_bytes(*b))],
                    ))
            }));
        let support: Vec<AnyElement> = Holding::SUPPORT
            .into_iter()
            .filter_map(|h| Some((h, *disk.support.get(&h)?)))
            .filter(|(_, bytes)| *bytes > 0)
            .map(|(holding, bytes)| {
                let target = holding_cleanup_target(holding).and_then(|kind| {
                    let clean_bytes = report.cleanup(kind).map(|c| c.bytes()).unwrap_or(0);
                    (clean_bytes > 0).then_some((kind, clean_bytes))
                });
                let base_entry = h_flex()
                    .gap_1()
                    .items_center()
                    .text_xs()
                    .text_color(p.muted_fg)
                    .child(holding_label(holding))
                    .child(
                        div()
                            .font_medium()
                            .text_color(p.fg)
                            .child(format_bytes(bytes)),
                    );
                match target {
                    Some((kind, clean_bytes)) => {
                        let tip = t_args(
                            "settings.storage.holding_clean_tip",
                            &[
                                ("category", &kind_title(kind)),
                                ("size", &format_bytes(clean_bytes)),
                            ],
                        );
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(base_entry)
                            .child(
                                h_flex()
                                    .id(ElementId::Name(
                                        format!("storage-holding-{ix}-{holding:?}").into(),
                                    ))
                                    .keyboard_focusable(cx)
                                    .cursor_pointer()
                                    .gap_1()
                                    .items_center()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(p.primary.opacity(0.11))
                                    .text_xs()
                                    .font_medium()
                                    .text_color(p.primary_fg)
                                    .tooltip(move |window, cx| {
                                        plain_tooltip(tip.clone(), window, cx)
                                    })
                                    .child(t_args(
                                        "settings.storage.holding_clean_action",
                                        &[("size", &format_bytes(clean_bytes))],
                                    ))
                                    .child(Icon::new(IconName::ArrowRight).xsmall())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.open_cleanup_focus(Some(kind), window, cx);
                                    })),
                            )
                            .into_any_element()
                    }
                    None => base_entry.into_any_element(),
                }
            })
            .collect();
        v_flex()
            .id(ElementId::Name(format!("storage-disk-{ix}").into()))
            .debug_selector(move || format!("storage-disk-{ix}"))
            .flex_1()
            .min_w(rems(18.))
            .max_w_full()
            .p_3p5()
            .gap_2p5()
            .rounded(p.radius_lg)
            .bg(if selected {
                p.primary.opacity(0.05)
            } else {
                p.secondary
            })
            .border_1()
            .border_color(if selected { p.primary } else { p.border })
            .keyboard_focusable(cx)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected_drive = (this.selected_drive != Some(ix)).then_some(ix);
                if this.selected_drive.is_some() {
                    this.treemap_drive = ix;
                }
                this.rebuild_game_rows(cx);
                cx.notify();
            }))
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .min_w_0()
                            .child(Icon::new(IconName::HardDrive).small().text_color(
                                if selected || show_mapped_cue {
                                    p.primary_fg
                                } else {
                                    p.muted_fg
                                },
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .font_semibold()
                                    .truncate()
                                    .child(drive.label()),
                            )
                            .child(pill_badge(
                                t_args(
                                    "settings.storage.used_percent",
                                    &[("percent", &used_pct.to_string())],
                                ),
                                if used_pct >= DRIVE_WARN_PERCENT {
                                    PillTone::Warning
                                } else {
                                    PillTone::Muted
                                },
                                p,
                            ))
                            .when(show_mapped_cue, |row| {
                                row.child(pill_badge(
                                    t("settings.storage.mapped_drive"),
                                    PillTone::Info,
                                    p,
                                ))
                            }),
                    )
                    .child(div().text_xs().text_color(p.muted_fg).child(t_args(
                        "settings.storage.disk_summary",
                        &[
                            ("free", &format_bytes(drive.free)),
                            ("total", &format_bytes(drive.total)),
                        ],
                    ))),
            )
            .child(bar)
            .child(legend)
            .when(!support.is_empty(), |card| {
                card.child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x_3()
                        .gap_y_1p5()
                        .pt_2()
                        .border_t_1()
                        .border_color(p.border)
                        .children(support),
                )
            })
            .into_any_element()
    }

    fn active_treemap_drive(&self, report: &StorageReport) -> usize {
        self.selected_drive
            .unwrap_or(self.treemap_drive)
            .min(report.disks.len().saturating_sub(1))
    }

    pub(super) fn render_treemap_card(
        &self,
        report: &StorageReport,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let active_ix = self.active_treemap_drive(report);
        let disk = report.disks.get(active_ix)?;
        if disk.games.is_empty() {
            return None;
        }
        let p = Palette::of(cx);
        let compact = visible_size(window).width < window.rem_size() * COMPACT_VIEWPORT_REM;
        let drive_label = disk.drive.label();
        let summary = if report.disks.len() > 1 {
            if disk.games.len() == 1 {
                t_args(
                    "settings.storage.treemap_summary_one",
                    &[
                        ("drive", &drive_label),
                        ("size", &format_bytes(disk.games_bytes())),
                    ],
                )
            } else {
                t_args(
                    "settings.storage.treemap_summary",
                    &[
                        ("drive", &drive_label),
                        ("size", &format_bytes(disk.games_bytes())),
                        ("count", &disk.games.len().to_string()),
                    ],
                )
            }
        } else if disk.games.len() == 1 {
            t_args(
                "settings.storage.treemap_summary_single_one",
                &[("size", &format_bytes(disk.games_bytes()))],
            )
        } else {
            t_args(
                "settings.storage.treemap_summary_single",
                &[
                    ("size", &format_bytes(disk.games_bytes())),
                    ("count", &disk.games.len().to_string()),
                ],
            )
        };
        let header = h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .justify_between()
            .items_center()
            .flex_wrap()
            .gap_2()
            .when(!self.treemap_collapsed, |h| {
                h.border_b_1().border_color(p.border)
            })
            .child(
                h_flex()
                    .gap_2p5()
                    .items_baseline()
                    .flex_wrap()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.storage.games_by_size")),
                    )
                    .child(div().text_xs().text_color(p.muted_fg).child(summary)),
            )
            .child(
                Button::new("storage-toggle-treemap")
                    .ghost()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(if self.treemap_collapsed {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronUp
                    })
                    .label(t(if self.treemap_collapsed {
                        "settings.storage.show_map"
                    } else {
                        "settings.storage.hide_map"
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.treemap_collapsed = !this.treemap_collapsed;
                        cx.notify();
                    })),
            );
        let body = (!self.treemap_collapsed).then(|| {
            let (major, minor) = partition_treemap(&disk.games);
            let minor_bytes: u64 = minor.iter().map(|g| g.bytes).sum();
            let mut values: Vec<f64> = major.iter().map(|g| g.bytes as f64).collect();
            if minor_bytes > 0 {
                values.push(minor_bytes as f64);
            }
            let rects = treemap::squarify(&values, TREEMAP_ASPECT, 1.);
            let library = models(cx).library.read(cx).snapshot.clone();
            let scrim_bg = p.bg.opacity(0.84);
            let now = irori_core::util::unix_now() as i64;
            let mut tiles: Vec<AnyElement> = Vec::with_capacity(rects.len());
            for (ix, (game, rect)) in major.iter().zip(&rects).enumerate() {
                let art = library
                    .get(&game.id)
                    .and_then(|g| g.hero_art().map(str::to_owned))
                    .and_then(|url| irori_ui::components::art_img(&url, TILE_ART_PX, false, cx));
                let id = game.id.clone();
                let show_label = rect.w >= LABEL_MIN.0 && rect.h >= LABEL_MIN.1;
                let tip: SharedString = format!(
                    "{} · {} · {}",
                    game.title,
                    format_bytes(game.bytes),
                    played_label(days_since(game.last_played.as_deref(), now))
                )
                .into();
                let tile = tile_frame(p.radius, p.charts[ix % p.charts.len()])
                    .id(ElementId::Name(
                        format!("storage-tile-{active_ix}-{}", game.id.key()).into(),
                    ))
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                    .when_some(art, |d, img| {
                        d.child(
                            img.absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    .when(show_label, |d| {
                        d.child(tile_label(
                            &game.title,
                            game.bytes,
                            scrim_bg,
                            p.fg,
                            p.muted_fg,
                        ))
                    })
                    .on_click(move |_, _, cx| navigate(Route::Game(id.clone()), cx));
                tiles.push(wrap_tile(*rect, tile.into_any_element()));
            }
            if minor_bytes > 0
                && let Some(rect) = rects.last()
            {
                let label = t_args(
                    "settings.storage.smaller_games",
                    &[("count", &minor.len().to_string())],
                );
                let size_str = format_bytes(minor_bytes);
                let tip: SharedString = format!("{label} · {size_str}").into();
                let show_full = rect.w >= LABEL_MIN.0 && rect.h >= LABEL_MIN.1;
                let cluster = tile_frame(p.radius, p.track)
                    .id(ElementId::Name(
                        format!("storage-cluster-{active_ix}").into(),
                    ))
                    .border_1()
                    .border_color(p.border)
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .p_1p5()
                    .when(show_full, |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .max_w_full()
                                .text_xs()
                                .font_semibold()
                                .truncate()
                                .child(label),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .text_xs()
                            .text_color(p.muted_fg)
                            .truncate()
                            .child(size_str),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_drive = Some(active_ix);
                        this.sort = GameSort::Size;
                        this.rebuild_game_rows(cx);
                        cx.notify();
                    }));
                tiles.push(wrap_tile(*rect, cluster.into_any_element()));
            }
            div()
                .p_3()
                .child(
                    div()
                        .image_cache(self.images.clone())
                        .relative()
                        .w_full()
                        .h(rems(if compact {
                            TREEMAP_COMPACT_REM
                        } else {
                            TREEMAP_REM
                        }))
                        .children(tiles),
                )
                .into_any_element()
        });
        Some(card_box(p).child(header).children(body).into_any_element())
    }
}

//! Storage summary, drive cards, tabs bar, and treemap rendering for `StoragePanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, px, relative, rems,
};
use irori_core::util::format_bytes;
use irori_services::storage::{DiskUsage, Holding, StorageReport};
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, caption};
use irori_ui::{Route, models, navigate};

use crate::treemap;
use crate::widgets::{muted, plain_tooltip};

use super::model::*;
use super::rows::{tile_frame, tile_label, wrap_tile};
use super::{
    DRIVE_WARN_PERCENT, LABEL_MIN, StoragePanel, StorageTab, TILE_ART_PX, TREEMAP_ASPECT,
    TREEMAP_REM,
};

impl StoragePanel {
    pub(super) fn render_summary(
        &self,
        report: &StorageReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::of(cx);
        let games: u64 = report.disks.iter().map(DiskUsage::games_bytes).sum();
        let game_count: usize = report.disks.iter().map(|d| d.games.len()).sum();
        let support: u64 = report.disks.iter().map(DiskUsage::support_bytes).sum();
        let (freeable, chosen_count, total_offered) = self.cleanup_totals(report);
        let optional_bytes = total_offered.saturating_sub(freeable);
        let (never_bytes, never_count) = report
            .disks
            .iter()
            .flat_map(|d| d.games.iter())
            .filter(|g| g.last_played.is_none())
            .fold((0u64, 0usize), |(b, n), g| (b + g.bytes, n + 1));
        let games_sub = if report.disks.len() == 1 {
            t_args(
                "settings.storage.kpi.games_sub_one_drive",
                &[("games", &game_count.to_string())],
            )
        } else {
            t_args(
                "settings.storage.kpi.games_sub",
                &[
                    ("games", &game_count.to_string()),
                    ("drives", &report.disks.len().to_string()),
                ],
            )
        };
        let freeable_sub = if freeable > 0 {
            count_text(
                chosen_count,
                "settings.storage.kpi.freeable_ready_one",
                "settings.storage.kpi.freeable_ready",
            )
        } else if optional_bytes > 0 {
            t_args(
                "settings.storage.kpi.freeable_optional",
                &[("size", &format_bytes(optional_bytes))],
            )
        } else {
            t("settings.storage.kpi.freeable_none")
        };
        let never_sub = count_text(
            never_count,
            "settings.storage.kpi.never_played_sub_one",
            "settings.storage.kpi.never_played_sub_other",
        );
        let kpi = |id, dot, label, val: String, sub, hi, active| {
            v_flex()
                .id(id)
                .flex_1()
                .min_w(rems(13.))
                .p_3p5()
                .gap_1()
                .rounded(p.radius_lg)
                .bg(if hi {
                    p.primary.opacity(0.08)
                } else {
                    p.secondary
                })
                .border_1()
                .border_color(if active {
                    p.primary
                } else if hi {
                    p.primary.opacity(0.36)
                } else {
                    p.border
                })
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(div().size_2().rounded_full().bg(dot).flex_shrink_0())
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.muted_fg)
                                .truncate()
                                .child(label),
                        ),
                )
                .child(
                    div()
                        .text_xl()
                        .font_semibold()
                        .when(hi, |d| d.text_color(p.primary))
                        .child(val),
                )
                .child(div().text_xs().text_color(p.muted_fg).truncate().child(sub))
        };
        let to_cleanup = cx.listener(|this, _, _, cx| {
            this.active_tab = StorageTab::Cleanup;
            cx.notify();
        });
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_3()
            .child(kpi(
                "storage-kpi-games",
                p.charts[0],
                t("settings.storage.games"),
                format_bytes(games),
                games_sub,
                false,
                false,
            ))
            .child(
                kpi(
                    "storage-kpi-support",
                    p.charts[1],
                    t("settings.storage.support"),
                    format_bytes(support),
                    t("settings.storage.kpi.support_sub"),
                    false,
                    false,
                )
                .keyboard_focusable(cx)
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.active_tab = StorageTab::Cleanup;
                    cx.notify();
                })),
            )
            .child(
                kpi(
                    "storage-kpi-freeable",
                    if freeable > 0 { p.primary } else { p.success },
                    t("settings.storage.freeable"),
                    format_bytes(freeable),
                    freeable_sub,
                    freeable > 0,
                    false,
                )
                .keyboard_focusable(cx)
                .cursor_pointer()
                .on_click(to_cleanup),
            )
            .child(
                kpi(
                    "storage-kpi-never",
                    p.warning,
                    t("settings.storage.kpi.never_played"),
                    format_bytes(never_bytes),
                    never_sub,
                    false,
                    self.only_never_played,
                )
                .keyboard_focusable(cx)
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.only_never_played = !this.only_never_played;
                    this.active_tab = StorageTab::Games;
                    this.rebuild_game_rows(cx);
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
        let filter_info: AnyElement = match self.selected_drive.and_then(|ix| report.disks.get(ix))
        {
            Some(disk) => h_flex()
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
                        .label(t("settings.storage.show_all_drives"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.selected_drive = None;
                            this.rebuild_game_rows(cx);
                            cx.notify();
                        })),
                )
                .into_any_element(),
            None => div()
                .text_xs()
                .text_color(p.muted_fg)
                .child(t("settings.storage.drives_hint"))
                .into_any_element(),
        };
        let cards: Vec<AnyElement> = report
            .disks
            .iter()
            .enumerate()
            .map(|(ix, disk)| self.render_disk(ix, disk, report, cx))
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
                    .child(filter_info),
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
            .h(px(9.))
            .rounded(px(5.))
            .overflow_hidden()
            .bg(p.track)
            .children(parts.iter().filter(|(_, b, _)| *b > 0).map(|(_, b, c)| {
                div()
                    .h_full()
                    .w(relative((*b as f32 / total).clamp(0., 1.)))
                    .bg(*c)
            }));
        let legend_item = |dot: gpui_kit::Div, what: &str, bytes: u64| {
            h_flex().gap_1p5().items_center().child(dot).child(t_args(
                "settings.storage.legend",
                &[("what", what), ("size", &format_bytes(bytes))],
            ))
        };
        let legend = h_flex()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1()
            .text_xs()
            .text_color(p.muted_fg)
            .children(
                parts
                    .iter()
                    .filter(|(_, b, _)| *b > 0)
                    .map(|(l, b, c)| legend_item(div().size_2().rounded_full().bg(*c), l, *b)),
            )
            .child(legend_item(
                div()
                    .size_2()
                    .rounded_full()
                    .bg(p.track)
                    .border_1()
                    .border_color(p.muted_fg),
                &t("settings.storage.free"),
                drive.free,
            ));
        let support: Vec<AnyElement> = Holding::SUPPORT
            .into_iter()
            .filter_map(|h| Some((h, *disk.support.get(&h)?)))
            .filter(|(_, bytes)| *bytes > 0)
            .map(|(holding, bytes)| {
                let target = holding_cleanup_target(holding)
                    .filter(|k| report.cleanup(*k).is_some_and(|c| !c.items.is_empty()));
                let chip = h_flex()
                    .id(ElementId::Name(
                        format!("storage-holding-{ix}-{holding:?}").into(),
                    ))
                    .gap_1p5()
                    .items_center()
                    .px_2()
                    .py_0p5()
                    .rounded(p.radius)
                    .border_1()
                    .text_xs()
                    .bg(if target.is_some() {
                        p.primary.opacity(0.09)
                    } else {
                        p.bg
                    })
                    .border_color(if target.is_some() {
                        p.primary.opacity(0.32)
                    } else {
                        p.border
                    })
                    .when(target.is_some(), |c| c.cursor_pointer())
                    .child(holding_label(holding))
                    .child(div().font_medium().child(format_bytes(bytes)))
                    .when(target.is_some(), |c| {
                        c.child(
                            div()
                                .text_color(p.primary)
                                .font_semibold()
                                .child(t("settings.storage.cleanable_badge")),
                        )
                    });
                match target {
                    Some(kind) => chip
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_cleanup_focus(Some(kind), window, cx);
                        }))
                        .into_any_element(),
                    None => chip.into_any_element(),
                }
            })
            .collect();
        v_flex()
            .id(ElementId::Name(format!("storage-disk-{ix}").into()))
            .debug_selector(move || format!("storage-disk-{ix}"))
            .flex_1()
            .min_w(rems(25.))
            .p_4()
            .gap_3()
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
                            .child(
                                Icon::new(IconName::HardDrive)
                                    .small()
                                    .text_color(if selected { p.primary } else { p.muted_fg }),
                            )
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
                            )),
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
                        .gap_1p5()
                        .pt_2()
                        .border_t_1()
                        .border_color(p.border)
                        .children(support),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_tabs(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
        let game_count: usize = report.disks.iter().map(|d| d.games.len()).sum();
        let chosen_bytes = self.selected_cleanup_bytes();
        let games_label: SharedString =
            format!("{} ({game_count})", t("settings.storage.tab.games")).into();
        let cleanup_badge: Option<SharedString> =
            (chosen_bytes > 0).then(|| SharedString::from(format_bytes(chosen_bytes)));
        div()
            .w_full()
            .child(
                CapsuleTabs::new("storage-tabs")
                    .selected_index(usize::from(self.active_tab == StorageTab::Cleanup))
                    .child(CapsuleTab::new(games_label).icon(IconName::HardDrive))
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

    pub(super) fn render_treemap_card(
        &self,
        report: &StorageReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_ix = self
            .selected_drive
            .unwrap_or(self.treemap_drive)
            .min(report.disks.len().saturating_sub(1));
        let Some(disk) = report.disks.get(active_ix) else {
            return div().into_any_element();
        };
        let p = Palette::of(cx);
        let drive_label = disk.drive.label();
        let summary = if disk.games.len() == 1 {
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
        };
        let drive_pills = (report.disks.len() > 1).then(|| {
            seg_bar(p).children(report.disks.iter().enumerate().map(|(ix, d)| {
                Button::new(ElementId::Name(format!("storage-tm-drive-{ix}").into()))
                    .xsmall()
                    .when(ix == active_ix, |b| b.primary())
                    .when(ix != active_ix, |b| b.ghost())
                    .label(d.drive.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.treemap_drive = ix;
                        if this.selected_drive.is_some() {
                            this.selected_drive = Some(ix);
                            this.rebuild_game_rows(cx);
                        }
                        cx.notify();
                    }))
            }))
        });
        let header = h_flex()
            .w_full()
            .px_4()
            .py_3()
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
                h_flex().gap_2().items_center().children(drive_pills).child(
                    Button::new("storage-toggle-treemap")
                        .ghost()
                        .small()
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
                ),
            );
        let body = if self.treemap_collapsed {
            None
        } else if disk.games.is_empty() {
            Some(
                div()
                    .p_4()
                    .child(muted(t("settings.storage.no_games_match"), cx))
                    .into_any_element(),
            )
        } else {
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
                let cluster = tile_frame(p.radius, p.track)
                    .id(ElementId::Name(
                        format!("storage-cluster-{active_ix}").into(),
                    ))
                    .border_1()
                    .border_color(p.border)
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .p_2()
                    .child(div().text_xs().font_semibold().truncate().child(label))
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted_fg)
                            .child(format_bytes(minor_bytes)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_drive = Some(active_ix);
                        this.sort = GameSort::Size;
                        this.rebuild_game_rows(cx);
                        cx.notify();
                    }));
                tiles.push(wrap_tile(*rect, cluster.into_any_element()));
            }
            Some(
                div()
                    .p_3()
                    .child(
                        div()
                            .image_cache(self.images.clone())
                            .relative()
                            .w_full()
                            .h(rems(TREEMAP_REM))
                            .children(tiles),
                    )
                    .into_any_element(),
            )
        };
        card_box(p).child(header).children(body).into_any_element()
    }
}

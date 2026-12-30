//! Storage tabs bar, compact drive cards, and synced treemap rendering for `StoragePanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, relative, rems,
};
use irori_core::util::format_bytes;
use irori_services_prefixes::storage::{DiskUsage, Holding, StorageReport};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, CapsuleTab, CapsuleTabs, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{
    KeyboardFocusable as _, TEXT_CONTRAST, caption, legible, max_h_scroll, visible_size,
};
use irori_ui::tooltip::plain;
use irori_ui::{Route, models, navigate};

use crate::treemap;

use super::model::*;
use super::rows::{tile_frame, tile_label, wrap_tile};
use super::{
    COMPACT_VIEWPORT_REM, DRIVE_WARN_PERCENT, LABEL_MIN, StoragePanel, StorageTab, TILE_ART_PX,
    TREEMAP_ASPECT, TREEMAP_COMPACT_REM, TREEMAP_REM,
};

impl StoragePanel {
    fn storage_destination(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let mut folders =
            CapsuleBtn::outline("storage-folders", t("settings.library_folders.change"));
        folders.on_click = Some(Box::new(|_, _, cx| {
            navigate(Route::Settings("field:panel.libraryFolders".into()), cx)
        }));
        let path = models(cx)
            .settings
            .read(cx)
            .app
            .default_install_path
            .clone();
        h_flex()
            .w_full()
            .items_center()
            .flex_wrap()
            .gap_3()
            .p_3()
            .rounded(rems(0.9))
            .bg(c.secondary)
            .child(Icon::new(IconName::FolderOpen).text_color(cx.theme().blue))
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(9.))
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.storage.destination")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(if path.is_empty() {
                                t("settings.field.panel_library_folders.label")
                            } else {
                                path.into()
                            }),
                    ),
            )
            .child(folders)
            .into_any_element()
    }

    pub(super) fn render_capacity(
        &self,
        report: &StorageReport,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let map = self.render_treemap_card(report, window, cx);
        v_flex()
            .w_full()
            .gap_2()
            .child(self.render_drives_header(report, cx))
            .child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_stretch()
                    .flex_wrap()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(24.))
                            .max_w_full()
                            .gap_2()
                            .child(self.render_drive_cards(report, cx))
                            .child(self.storage_destination(cx)),
                    )
                    .when_some(map, |row, map| {
                        row.child(
                            v_flex()
                                .debug_selector(|| "storage-map".into())
                                .flex_1()
                                .min_w(rems(24.))
                                .max_w_full()
                                .child(map),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_tabs(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
        let game_count: usize = report.disks.iter().map(|d| d.games.len()).sum();
        let chosen_bytes = self.selected_cleanup_bytes();
        div()
            .w_full()
            .child(
                CapsuleTabs::new("storage-tabs")
                    .selected_index(usize::from(self.active_tab == StorageTab::Cleanup))
                    .child(
                        CapsuleTab::new(t("settings.storage.tab.games"))
                            .icon(IconName::Gamepad2)
                            .opt_badge((game_count > 0).then(|| game_count.to_string().into())),
                    )
                    .child(
                        CapsuleTab::new(t("settings.storage.tab.cleanup"))
                            .icon(IconName::BrushCleaning)
                            .opt_badge(
                                (chosen_bytes > 0).then(|| format_bytes(chosen_bytes).into()),
                            ),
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

    fn render_drives_header(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let filter_info = self
            .selected_drive
            .and_then(|ix| report.disks.get(ix))
            .map(|disk| {
                let mut all_btn = CapsuleBtn::outline(
                    "storage-show-all-drives",
                    t("settings.storage.show_all_drives"),
                );
                all_btn.size = Size::XSmall;
                all_btn.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
                    this.selected_drive = None;
                    this.rebuild_game_rows(cx);
                    cx.notify();
                })));
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_xs().text_color(c.muted).child(t_args(
                        "settings.storage.filtering_drive",
                        &[("drive", &disk.drive.label())],
                    )))
                    .child(all_btn)
            });
        h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(caption(t("settings.storage.drives"), cx))
            .children(filter_info)
            .into_any_element()
    }

    fn render_drive_cards(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
        let mapped_ix = self.active_treemap_drive(report);
        let multi_drive = report.disks.len() > 1;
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
        h_flex()
            .flex_1()
            .w_full()
            .flex_wrap()
            .items_stretch()
            .gap_3()
            .children(cards)
            .into_any_element()
    }

    fn disk_holdings(
        ix: usize,
        disk: &DiskUsage,
        report: &StorageReport,
        primary_fg: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = UiColors::of(cx);
        Holding::SUPPORT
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
                    .text_color(c.muted)
                    .child(holding_label(holding))
                    .child(
                        div()
                            .font_medium()
                            .text_color(c.fg)
                            .child(format_bytes(bytes)),
                    );
                match target {
                    Some((kind, clean_bytes)) => {
                        let tip = t_args(
                            "settings.storage.holding_clean_tip",
                            &[
                                ("category", &kind_meta(kind).title),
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
                                    .bg(c.primary.opacity(0.11))
                                    .text_xs()
                                    .font_medium()
                                    .text_color(primary_fg)
                                    .tooltip(move |w, cx| plain(tip.clone(), w, cx))
                                    .child(t_args(
                                        "settings.storage.holding_clean_action",
                                        &[("size", &format_bytes(clean_bytes))],
                                    ))
                                    .child(Icon::new(IconName::ArrowRight).xsmall())
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        cx.stop_propagation();
                                        this.open_cleanup_focus(Some(kind), w, cx);
                                    })),
                            )
                            .into_any_element()
                    }
                    None => base_entry.into_any_element(),
                }
            })
            .collect()
    }

    fn disk_palette(selected: bool, cx: &gpui_kit::App) -> (gpui_kit::Hsla, gpui_kit::Hsla) {
        let c = UiColors::of(cx);
        // Blend both stops before interpolation to avoid a saturated midtone.
        let tint = c.secondary.blend(if selected {
            c.primary.opacity(0.12)
        } else {
            cx.theme().blue.opacity(0.08)
        });
        let primary_fg = legible(
            c.primary,
            &[c.secondary, tint, tint.blend(c.primary.opacity(0.11))],
            TEXT_CONTRAST + 0.15,
            cx,
        );
        (tint, primary_fg)
    }

    fn render_disk(
        &self,
        ix: usize,
        disk: &DiskUsage,
        show_mapped_cue: bool,
        report: &StorageReport,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let charts = chart_colors(cx);
        let drive = &disk.drive;
        let selected = self.selected_drive == Some(ix);
        let (tint, primary_fg) = Self::disk_palette(selected || show_mapped_cue, cx);
        let target =
            irori_core::paths::expand_home(&models(cx).settings.read(cx).app.default_install_path);
        let destination = report
            .disks
            .iter()
            .filter(|d| target.starts_with(&d.drive.mount))
            .max_by_key(|d| d.drive.mount.components().count())
            .is_some_and(|d| d.drive.mount == drive.mount);
        let used_pct = if drive.total > 0 {
            ((drive.used() as f64 / drive.total as f64) * 100.0).round() as u64
        } else {
            0
        };
        let parts = [
            (t("settings.storage.games"), disk.games_bytes(), charts[0]),
            (
                t("settings.storage.support"),
                disk.support_bytes(),
                charts[1],
            ),
            (t("settings.storage.other"), disk.other_bytes(), charts[2]),
        ];
        let total = drive.total.max(1) as f32;
        let bar = h_flex()
            .w_full()
            .h(rems(0.62))
            .rounded_full()
            .overflow_hidden()
            .bg(c.muted_bg)
            .children(parts.iter().filter(|(_, b, _)| *b > 0).map(|(_, b, col)| {
                div()
                    .h_full()
                    .w(relative((*b as f32 / total).clamp(0., 1.)))
                    .bg(*col)
            }));
        let legend = h_flex()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1()
            .text_xs()
            .text_color(legible(
                c.muted,
                &[c.secondary, tint],
                TEXT_CONTRAST + 0.15,
                cx,
            ))
            .children(parts.iter().filter(|(_, b, _)| *b > 0).map(|(l, b, col)| {
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(div().size_2().rounded_full().bg(*col))
                    .child(t_args(
                        "settings.storage.legend",
                        &[("what", l), ("size", &format_bytes(*b))],
                    ))
            }));
        let support = Self::disk_holdings(ix, disk, report, primary_fg, cx);
        let pct_label = t_args(
            "settings.storage.used_percent",
            &[("percent", &used_pct.to_string())],
        );
        v_flex()
            .id(ElementId::Name(format!("storage-disk-{ix}").into()))
            .debug_selector(move || format!("storage-disk-{ix}"))
            .flex_1()
            .min_w(rems(18.))
            .max_w_full()
            .p_3p5()
            .gap_2p5()
            .rounded(rems(1.))
            .bg(gpui_kit::linear_gradient(
                125.,
                gpui_kit::linear_color_stop(tint, 0.),
                gpui_kit::linear_color_stop(c.secondary, 1.),
            ))
            .border_1()
            .border_color(if selected {
                c.primary
            } else if show_mapped_cue {
                c.primary.opacity(0.45)
            } else {
                c.hairline
            })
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
                            .flex_wrap()
                            .items_center()
                            .min_w_0()
                            .child(
                                div()
                                    .rounded(rems(0.65))
                                    .bg(c.fg.opacity(0.07))
                                    .p_2()
                                    .child(Icon::new(IconName::HardDrive).text_color(
                                        if selected || show_mapped_cue {
                                            primary_fg
                                        } else {
                                            c.muted
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .font_semibold()
                                    .truncate()
                                    .child(drive.label()),
                            )
                            .child(if used_pct >= DRIVE_WARN_PERCENT {
                                Pill::tonal(pct_label, PillTone::Warning)
                            } else {
                                Pill::neutral(pct_label)
                            })
                            .when(destination, |row| {
                                row.child(Pill::tonal(
                                    t("settings.storage.destination"),
                                    PillTone::Info,
                                ))
                            })
                            .when(show_mapped_cue, |row| {
                                row.child(
                                    div()
                                        .text_xs()
                                        .text_color(primary_fg)
                                        .child(t("settings.storage.mapped_drive")),
                                )
                            })
                            .when(selected, |row| {
                                row.child(Icon::new(IconName::Check).small().text_color(primary_fg))
                            })
                            .when(report.disks.len() > 1, |row| {
                                row.child(Pill::neutral(if selected {
                                    t("settings.storage.clear_filters")
                                } else {
                                    t("settings.storage.filter_drive")
                                }))
                            }),
                    ),
            )
            .child(div().text_lg().font_semibold().child(t_args(
                "settings.storage.disk_summary",
                &[
                    ("free", &format_bytes(drive.free)),
                    ("total", &format_bytes(drive.total)),
                ],
            )))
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
                        .border_color(c.hairline)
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

    fn map_summary(&self, report: &StorageReport, disk: &DiskUsage) -> SharedString {
        let drive_label = disk.drive.label();
        let games_sz = format_bytes(disk.games_bytes());
        let cnt = disk.games.len().to_string();
        match (report.disks.len() > 1, disk.games.len() == 1) {
            (true, true) => t_args(
                "settings.storage.treemap_summary_one",
                &[("drive", &drive_label), ("size", &games_sz)],
            ),
            (true, false) => t_args(
                "settings.storage.treemap_summary",
                &[
                    ("drive", &drive_label),
                    ("size", &games_sz),
                    ("count", &cnt),
                ],
            ),
            (false, true) => t_args(
                "settings.storage.treemap_summary_single_one",
                &[("size", &games_sz)],
            ),
            (false, false) => t_args(
                "settings.storage.treemap_summary_single",
                &[("size", &games_sz), ("count", &cnt)],
            ),
        }
    }

    fn render_size_list(
        &self,
        active_ix: usize,
        disk: &DiskUsage,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let charts = chart_colors(cx);
        let hover = irori_ui::surface::hover_wash(cx);
        let mut games = disk.games.clone();
        sort_games_by(&mut games, GameSort::Size, |g| g);
        let max_bytes = games.first().map(|g| g.bytes).unwrap_or(1).max(1);
        let min_h = if compact {
            TREEMAP_COMPACT_REM
        } else {
            TREEMAP_REM
        };
        let max_h = if compact { 14. } else { 19. };
        let rows = v_flex()
            .w_full()
            .children(games.into_iter().enumerate().map(|(ix, game)| {
                let id = game.id.clone();
                let color = charts[ix % charts.len()];
                let share = (game.bytes as f32 / max_bytes as f32).clamp(0.03, 1.0);
                h_flex()
                    .id(ElementId::Name(
                        format!("storage-map-list-row-{active_ix}-{ix}").into(),
                    ))
                    .w_full()
                    .px_4()
                    .py_2()
                    .gap_2p5()
                    .items_center()
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .when(ix > 0, |d| d.border_t_1().border_color(c.hairline))
                    .on_click(move |_, _, cx| navigate(Route::Game(id.clone()), cx))
                    .child(div().size_2().rounded_full().flex_shrink_0().bg(color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_medium()
                            .truncate()
                            .child(game.title),
                    )
                    .child(
                        div().w(rems(4.5)).flex_shrink_0().child(
                            div()
                                .w_full()
                                .h(rems(0.35))
                                .rounded_full()
                                .bg(c.muted_bg)
                                .overflow_hidden()
                                .child(div().h_full().w(relative(share)).bg(color)),
                        ),
                    )
                    .child(
                        div()
                            .w(rems(4.75))
                            .flex_shrink_0()
                            .text_right()
                            .text_xs()
                            .font_medium()
                            .text_color(c.muted)
                            .child(format_bytes(game.bytes)),
                    )
            }));
        max_h_scroll("storage-map-list-scroll", rems(max_h), rows)
            .debug_selector(|| "storage-map-list".into())
            .flex_1()
            .min_h(rems(min_h))
            .into_any_element()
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
        let c = UiColors::of(cx);
        let charts = chart_colors(cx);
        let radius = cx.theme().radius;
        let compact = visible_size(window).width < window.rem_size() * COMPACT_VIEWPORT_REM;
        let summary = self.map_summary(report, disk);
        let toggle_btn = CapsuleTabs::new("storage-toggle-treemap")
            .selected_index(usize::from(self.treemap_collapsed))
            .child(CapsuleTab::new(t("settings.storage.map")).debug_selector("storage-toggle-map"))
            .child(
                CapsuleTab::new(t("settings.option.library_layout.list"))
                    .debug_selector("storage-toggle-list"),
            )
            .on_click(cx.listener(move |this, ix: &usize, _, cx| {
                this.treemap_collapsed = *ix == 1;
                cx.notify();
            }));
        let header = h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .justify_between()
            .items_center()
            .flex_wrap()
            .gap_2()
            .border_b_1()
            .border_color(c.hairline)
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
                    .child(div().text_xs().text_color(c.muted).child(summary)),
            )
            .child(toggle_btn);
        let body: AnyElement = if self.treemap_collapsed {
            self.render_size_list(active_ix, disk, compact, cx)
        } else {
            let (major, minor) = partition_treemap(&disk.games);
            let minor_bytes: u64 = minor.iter().map(|g| g.bytes).sum();
            let mut values: Vec<f64> = major.iter().map(|g| g.bytes as f64).collect();
            if minor_bytes > 0 {
                values.push(minor_bytes as f64);
            }
            let rects = treemap::squarify(&values, TREEMAP_ASPECT, 1.);
            let library = models(cx).library.read(cx).snapshot.clone();
            let scrim_bg = c.bg.opacity(0.84);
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
                let tile = tile_frame(radius, charts[ix % charts.len()])
                    .id(ElementId::Name(
                        format!("storage-tile-{active_ix}-{}", game.id.key()).into(),
                    ))
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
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
                        d.child(tile_label(&game.title, game.bytes, scrim_bg, c.fg, c.muted))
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
                let cluster = tile_frame(radius, c.muted_bg)
                    .id(ElementId::Name(
                        format!("storage-cluster-{active_ix}").into(),
                    ))
                    .border_1()
                    .border_color(c.hairline)
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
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
                            .text_color(c.muted)
                            .truncate()
                            .child(size_str),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_drive = Some(active_ix);
                        this.treemap_collapsed = true;
                        this.sort = GameSort::Size;
                        this.rebuild_game_rows(cx);
                        cx.notify();
                    }));
                tiles.push(wrap_tile(*rect, cluster.into_any_element()));
            }
            let min_h = if compact {
                TREEMAP_COMPACT_REM
            } else {
                TREEMAP_REM
            };
            v_flex()
                .flex_1()
                .p_3()
                .child(
                    div()
                        .image_cache(self.images.clone())
                        .relative()
                        .flex_1()
                        .w_full()
                        .min_h(rems(min_h))
                        .children(tiles),
                )
                .into_any_element()
        };
        Some(
            card_box(cx)
                .flex_1()
                .h_full()
                .child(header)
                .child(body)
                .into_any_element(),
        )
    }
}

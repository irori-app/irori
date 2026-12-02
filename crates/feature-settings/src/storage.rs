//! The Storage section (`Route::Settings("storage")`): every disk holding
//! Irori's games, prefixes, Wine builds, emulators and caches, with a usage
//! bar and a treemap of its games, and the cleanups that free space safely.
//!
//! The report comes from `Backend::storage_report`, measured off the UI
//! thread and cached on disk; opening the section reuses the cache and
//! Rescan measures again. Each cleanup lists what it deletes with a box per
//! item, and asks before deleting, naming how much goes and whether it goes
//! to the trash. The game list sorts installed games by size or by when they
//! were last played, and opens or uninstalls each.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Window, div, px,
    relative, rems, uniform_list,
};
use irori_core::util::format_bytes;
use irori_services::storage::{Cleanup, CleanupKind, DiskUsage, GameSize, Holding, StorageReport};
use irori_ui::art::LruImageCache;
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, caption};
use irori_ui::{Route, backend, models, navigate};

use crate::i18n::LanguageStamp;
use crate::treemap;
use crate::widgets::{muted, plain_tooltip};

/// Maximum width of the Storage content column in `SettingsView`.
pub(crate) const STORAGE_MAX_WIDTH_REM: f32 = 74.;
/// Games drawn as their own treemap tile per disk; the rest share one.
const TREEMAP_TILES: usize = 30;
/// The treemap's width over its height, for the tiles' shapes.
const TREEMAP_ASPECT: f64 = 3.1;
/// Height of the treemap, in rem.
const TREEMAP_REM: f32 = 14.;
/// Tiles narrower or shorter than this share of the treemap carry no label.
const LABEL_MIN: (f32, f32) = (0.095, 0.19);
/// Width of the art thumbnails in treemap tiles and list rows, in pixels.
const TILE_ART_PX: u32 = 480;
const THUMB_ART_PX: u32 = 160;
/// Smallest share of a disk's games shown as its own tile before grouping the tail.
const CLUSTER_MIN_SHARE: f64 = 0.036;
/// Items of a cleanup listed before "and N more".
const LISTED_ITEMS: usize = 8;
/// Rows of the game list shown before it scrolls.
const GAME_ROWS: usize = 9;
/// Height of a game list row, in rem.
const GAME_ROW_REM: f32 = 3.5;
/// A game not played for this many days is marked as one to consider.
const IDLE_DAYS: i64 = 182;
/// Percentage at or above which a drive usage pill uses the warning tone.
const DRIVE_WARN_PERCENT: u64 = 70;

/// Active workspace tab in the Storage view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum StorageTab {
    #[default]
    Games,
    Cleanup,
}

mod cleanup_actions;
mod model;
mod rows;
#[cfg(test)]
mod tests;

pub(crate) use model::GameSort;
use model::*;
use rows::{GameRow, game_row, tile_frame, tile_label, wrap_tile};

/// The Storage section's content.
pub(crate) struct StoragePanel {
    report: Option<Arc<StorageReport>>,
    loading: bool,
    error: Option<SharedString>,
    active_tab: StorageTab,
    selected_drive: Option<usize>,
    treemap_drive: usize,
    treemap_collapsed: bool,
    search: Entity<InputState>,
    search_query: String,
    sort: GameSort,
    only_never_played: bool,
    only_managed: bool,
    cached_rows: Rc<Vec<GameRow>>,
    selection: Selection,
    cleaning: bool,
    cleaning_kind: Option<CleanupKind>,
    expanded: HashSet<CleanupKind>,
    already_clean_open: bool,
    highlighted_cleanup: Option<CleanupKind>,
    images: Entity<LruImageCache>,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl StoragePanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let art = irori_ui::art::art_store(cx);
        let library = models(cx).library.clone();
        let settings = models(cx).settings.clone();
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("settings.storage.search_games")));
        let search_sub =
            cx.subscribe_in(&search, window, |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let q = state.read(cx).value().to_string();
                    if q != this.search_query {
                        this.search_query = q;
                        this.rebuild_game_rows(cx);
                        cx.notify();
                    }
                }
            });
        Self {
            report: None,
            loading: false,
            error: None,
            active_tab: StorageTab::Games,
            selected_drive: None,
            treemap_drive: 0,
            treemap_collapsed: false,
            search,
            search_query: String::new(),
            sort: GameSort::default(),
            only_never_played: false,
            only_managed: false,
            cached_rows: Rc::new(Vec::new()),
            selection: Selection::default(),
            cleaning: false,
            cleaning_kind: None,
            expanded: HashSet::new(),
            already_clean_open: false,
            highlighted_cleanup: None,
            images: LruImageCache::new(TREEMAP_TILES * 3, cx),
            language: LanguageStamp::new(),
            _subscriptions: vec![
                search_sub,
                cx.observe(&art, |_, _, cx| cx.notify()),
                cx.observe(&library, |this, _, cx| {
                    this.rebuild_game_rows(cx);
                    cx.notify();
                }),
                cx.observe(&settings, |_, _, cx| cx.notify()),
            ],
        }
    }

    pub(crate) fn loading(&self) -> bool {
        self.loading
    }

    pub(crate) fn cleaning(&self) -> bool {
        self.cleaning
    }

    pub(crate) fn selected_cleanup_bytes(&self) -> u64 {
        self.report
            .as_ref()
            .map(|r| r.cleanups.iter().map(|c| self.selection.bytes(c)).sum())
            .unwrap_or(0)
    }

    /// Measure on first show; later shows keep what is on screen.
    pub(crate) fn ensure_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.report.is_none() {
            self.load(false, window, cx);
        }
    }

    /// Jump directly to Free Up Space, optionally expanding and highlighting a
    /// category (used by Settings -> Advanced -> Artwork & metadata).
    pub(crate) fn open_cleanup_focus(
        &mut self,
        focus: Option<CleanupKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_tab = StorageTab::Cleanup;
        if let Some(kind) = focus {
            self.expanded.insert(kind);
            self.highlighted_cleanup = Some(kind);
        }
        self.ensure_loaded(window, cx);
        cx.notify();
    }

    pub(crate) fn confirm_selected_from_header(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_cleanup_bytes() > 0 {
            self.confirm_all_selected(window, cx);
        } else {
            self.active_tab = StorageTab::Cleanup;
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn set_report_for_test(&mut self, report: StorageReport, cx: &mut Context<Self>) {
        self.selection.sync(&report);
        self.report = Some(Arc::new(report));
        self.loading = false;
        self.rebuild_game_rows(cx);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn active_tab(&self) -> StorageTab {
        self.active_tab
    }

    #[cfg(test)]
    pub(crate) fn is_cleanup_expanded(&self, kind: CleanupKind) -> bool {
        self.expanded.contains(&kind)
    }

    #[cfg(test)]
    pub(crate) fn set_tab_for_test(&mut self, tab: StorageTab, cx: &mut Context<Self>) {
        self.active_tab = tab;
        cx.notify();
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_drive = None;
        self.only_never_played = false;
        self.only_managed = false;
        if !self.search_query.is_empty() {
            self.search_query.clear();
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.rebuild_game_rows(cx);
        cx.notify();
    }

    /// Pre-compute filtered and sorted rows outside `Render::render`.
    fn rebuild_game_rows(&mut self, cx: &App) {
        let Some(report) = &self.report else {
            self.cached_rows = Rc::new(Vec::new());
            return;
        };
        let library = models(cx).library.read(cx).snapshot.clone();
        let now = irori_core::util::unix_now() as i64;
        let query = self.search_query.trim().to_lowercase();
        let max_bytes = report
            .disks
            .iter()
            .flat_map(|d| d.games.iter())
            .map(|g| g.bytes)
            .max()
            .unwrap_or(1)
            .max(1);
        let mut pairs: Vec<(GameSize, SharedString)> = report
            .disks
            .iter()
            .enumerate()
            .filter(|(ix, _)| self.selected_drive.is_none_or(|sel| sel == *ix))
            .flat_map(|(_, d)| {
                let label: SharedString = d.drive.label().into();
                d.games.iter().cloned().map(move |g| (g, label.clone()))
            })
            .filter(|(g, _)| !self.only_never_played || g.last_played.is_none())
            .filter(|(g, _)| !self.only_managed || g.id.runner.manages_installs())
            .filter(|(g, _)| {
                query.is_empty()
                    || g.title.to_lowercase().contains(&query)
                    || g.id.runner.short_name().to_lowercase().contains(&query)
                    || g.id.runner.store_name().to_lowercase().contains(&query)
            })
            .collect();
        sort_games_by(&mut pairs, self.sort, |(g, _)| g);
        self.cached_rows = Rc::new(
            pairs
                .into_iter()
                .map(|(g, drive_label)| {
                    let info = library.get(&g.id);
                    GameRow {
                        folder: info
                            .and_then(|info| info.install.as_ref())
                            .map(|i| PathBuf::from(&i.install_path))
                            .filter(|p| !p.as_os_str().is_empty()),
                        art_url: info.and_then(|info| info.hero_art().map(str::to_owned)),
                        can_uninstall: g.id.runner.manages_installs(),
                        days: days_since(g.last_played.as_deref(), now),
                        drive_label,
                        share: (g.bytes as f32 / max_bytes as f32).clamp(0.03, 1.0),
                        game: g,
                    }
                })
                .collect(),
        );
    }

    fn cleanup_totals(&self, report: &StorageReport) -> (u64, usize, u64) {
        report
            .cleanups
            .iter()
            .fold((0u64, 0usize, 0u64), |(cb, cc, to), c| {
                let items = self.selection.items(c);
                (
                    cb + items.iter().map(|i| i.bytes).sum::<u64>(),
                    cc + items.len(),
                    to + c.bytes(),
                )
            })
    }

    /// Build the report again; `rescan` measures every folder again.
    pub(crate) fn load(&mut self, rescan: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.error = None;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.storage_report(rescan).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(report) => {
                        this.selection.sync(&report);
                        if this.selected_drive.is_some_and(|i| i >= report.disks.len()) {
                            this.selected_drive = None;
                        }
                        if this.treemap_drive >= report.disks.len() {
                            this.treemap_drive = 0;
                        }
                        this.report = Some(report);
                        this.rebuild_game_rows(cx);
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn render_summary(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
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

    fn render_drives(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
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

    fn render_tabs(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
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

    fn render_treemap_card(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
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

    /// Every installed game with aligned columns, search, filters and sort.
    fn render_games(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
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

    fn render_cleanup_tab(&self, report: &StorageReport, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(cx);
        let mut active: Vec<&Cleanup> = report
            .cleanups
            .iter()
            .filter(|c| !c.items.is_empty())
            .collect();
        active.sort_by_key(|c| kind_priority(c.kind));
        let empty: Vec<&Cleanup> = report
            .cleanups
            .iter()
            .filter(|c| c.items.is_empty())
            .collect();
        let (chosen_bytes, chosen_count, total_offered) = self.cleanup_totals(report);
        let optional_bytes = total_offered.saturating_sub(chosen_bytes);
        let all_clear = active.is_empty();
        let (summary_title, summary_desc) = if all_clear {
            (
                t("settings.storage.cleanup.all_clear_title"),
                t("settings.storage.cleanup.all_clear_desc"),
            )
        } else if chosen_bytes > 0 {
            let chosen_str = items_text(chosen_count, chosen_bytes);
            let desc = if optional_bytes > 0 {
                t_args(
                    "settings.storage.cleanup.ready_desc_with_optional",
                    &[
                        ("chosen", &chosen_str),
                        ("optional", &format_bytes(optional_bytes)),
                    ],
                )
            } else {
                t_args(
                    "settings.storage.cleanup.ready_desc",
                    &[("chosen", &chosen_str)],
                )
            };
            (
                t_args(
                    "settings.storage.cleanup.ready_title",
                    &[("size", &format_bytes(chosen_bytes))],
                ),
                desc,
            )
        } else {
            (
                t_args(
                    "settings.storage.cleanup.optional_title",
                    &[("size", &format_bytes(total_offered))],
                ),
                t("settings.storage.cleanup.optional_desc"),
            )
        };
        let summary_card = h_flex()
            .w_full()
            .p_4()
            .gap_4()
            .justify_between()
            .items_center()
            .flex_wrap()
            .rounded(p.radius_lg)
            .bg(if all_clear {
                p.success.opacity(0.08)
            } else if chosen_bytes > 0 {
                p.primary.opacity(0.08)
            } else {
                p.secondary
            })
            .border_1()
            .border_color(if all_clear {
                p.success.opacity(0.32)
            } else if chosen_bytes > 0 {
                p.primary.opacity(0.35)
            } else {
                p.border
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(16.))
                    .gap_0p5()
                    .child(div().text_base().font_semibold().child(summary_title))
                    .child(div().text_xs().text_color(p.muted_fg).child(summary_desc)),
            )
            .child(
                Button::new("storage-clean-all-selected")
                    .primary()
                    .icon(IconName::BrushCleaning)
                    .label(if chosen_bytes > 0 {
                        t_args(
                            "settings.storage.cleanup.clean_selected",
                            &[("size", &format_bytes(chosen_bytes))],
                        )
                    } else {
                        t("settings.storage.cleanup.nothing_selected")
                    })
                    .loading(self.cleaning && self.cleaning_kind.is_none())
                    .disabled(chosen_bytes == 0 || self.cleaning)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.confirm_all_selected(window, cx)),
                    ),
            );
        let active_rows: Vec<AnyElement> = active
            .iter()
            .enumerate()
            .map(|(ix, c)| {
                let row = self.render_cleanup(c, cx);
                div()
                    .when(ix > 0, |d| d.border_t_1().border_color(p.border))
                    .child(row)
                    .into_any_element()
            })
            .collect();
        let already_clean = (!empty.is_empty()).then(|| self.render_already_clean(&empty, cx));
        v_flex()
            .id("storage-tab-cleanup")
            .debug_selector(|| "storage-tab-cleanup".into())
            .w_full()
            .gap_3()
            .child(summary_card)
            .when(!active_rows.is_empty(), |v| {
                v.child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(caption(
                            t_args(
                                "settings.storage.cleanup.section_ready",
                                &[("count", &active.len().to_string())],
                            ),
                            cx,
                        ))
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.muted_fg)
                                .child(format_bytes(total_offered)),
                        ),
                )
                .child(card_box(p).children(active_rows))
            })
            .children(already_clean)
            .into_any_element()
    }

    fn render_cleanup(&self, cleanup: &Cleanup, cx: &mut Context<Self>) -> AnyElement {
        let kind = cleanup.kind;
        let p = Palette::of(cx);
        let chosen = self.selection.items(cleanup);
        let chosen_bytes: u64 = chosen.iter().map(|i| i.bytes).sum();
        let expanded = self.expanded.contains(&kind);
        let cleaning = self.cleaning && self.cleaning_kind == Some(kind);
        let focused = self.highlighted_cleanup == Some(kind);
        let (safety_key, safety_tone) = kind_safety_badge(kind);
        let summary = t_args(
            "settings.storage.chosen",
            &[
                ("chosen", &items_text(chosen.len(), chosen_bytes)),
                ("offered", &format_bytes(cleanup.bytes())),
            ],
        );
        let art_limit_row = (kind == CleanupKind::ArtCache).then(|| {
            let limit = models(cx).settings.read(cx).app.art_cache_limit;
            h_flex()
                .mt_1p5()
                .px_2p5()
                .py_1p5()
                .gap_3()
                .justify_between()
                .items_center()
                .flex_wrap()
                .rounded(p.radius)
                .bg(p.bg.opacity(0.65))
                .border_1()
                .border_color(p.border)
                .child(div().text_xs().text_color(p.muted_fg).child(t_args(
                    "settings.storage.cleanup.art_limit_label",
                    &[("limit", &art_cache_limit_text(limit))],
                )))
                .child(
                    Button::new("storage-open-art-limit")
                        .ghost()
                        .xsmall()
                        .label(t("settings.storage.cleanup.change_in_advanced"))
                        .on_click(|_, _, cx| navigate(Route::Settings("advanced".into()), cx)),
                )
        });
        let header = h_flex()
            .w_full()
            .gap_3()
            .items_start()
            .child(
                h_flex()
                    .w_8()
                    .h_8()
                    .mt_0p5()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(p.radius)
                    .bg(if chosen_bytes > 0 {
                        p.primary.opacity(0.13)
                    } else {
                        p.bg
                    })
                    .border_1()
                    .border_color(if chosen_bytes > 0 {
                        p.primary.opacity(0.32)
                    } else {
                        p.border
                    })
                    .child(
                        Icon::new(kind_icon(kind))
                            .small()
                            .text_color(if chosen_bytes > 0 {
                                p.primary
                            } else {
                                p.muted_fg
                            }),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(kind_text(kind, "title")),
                            )
                            .child(pill_badge(t(safety_key), safety_tone, p))
                            .when(kind == CleanupKind::ArtCache, |h| {
                                h.child(pill_badge(
                                    t("settings.storage.cleanup.tag_reloads_library"),
                                    PillTone::Muted,
                                    p,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted_fg)
                            .child(kind_text(kind, "description")),
                    )
                    .child(div().text_xs().text_color(p.muted_fg).child(summary))
                    .children(art_limit_row),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        Button::new(ElementId::Name(
                            format!("storage-show-{}", kind_id(kind)).into(),
                        ))
                        .ghost()
                        .small()
                        .icon(if expanded {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .label(t(if expanded {
                            "settings.storage.hide_items"
                        } else {
                            "settings.storage.show_items"
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.expanded.remove(&kind) {
                                this.expanded.insert(kind);
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        Button::new(ElementId::Name(
                            format!("storage-clean-{}", kind_id(kind)).into(),
                        ))
                        .when(chosen_bytes > 0, |b| b.primary())
                        .when(chosen_bytes == 0, |b| b.outline())
                        .small()
                        .icon(IconName::BrushCleaning)
                        .label(t("settings.storage.clean_up"))
                        .loading(cleaning)
                        .disabled(chosen.is_empty() || self.cleaning)
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.confirm(kind, window, cx)),
                        ),
                    ),
            );
        let list = expanded.then(|| {
            let all = chosen.len() == cleanup.items.len();
            let items = cleanup
                .items
                .iter()
                .take(LISTED_ITEMS)
                .enumerate()
                .map(|(ix, item)| {
                    let path = item.path.clone();
                    let reloads = item.reloads_library(kind);
                    h_flex()
                        .w_full()
                        .gap_3()
                        .px_2p5()
                        .py_1p5()
                        .rounded(p.radius)
                        .bg(p.secondary)
                        .border_1()
                        .border_color(p.border)
                        .items_center()
                        .child(
                            Checkbox::new(ElementId::Name(
                                format!("storage-item-{}-{ix}", kind_id(kind)).into(),
                            ))
                            .checked(self.selection.is_chosen(kind, &item.path))
                            .label(item_label(item))
                            .on_click(cx.listener(
                                move |this, checked: &bool, _, cx| {
                                    this.selection.set(kind, path.clone(), *checked);
                                    cx.notify();
                                },
                            )),
                        )
                        .when(reloads, |h| {
                            h.child(pill_badge(
                                t("settings.storage.cleanup.tag_reloads_library"),
                                PillTone::Info,
                                p,
                            ))
                        })
                        .child(div().flex_1())
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .font_medium()
                                .text_color(p.muted_fg)
                                .child(format_bytes(item.bytes)),
                        )
                });
            let more = cleanup.items.len().saturating_sub(LISTED_ITEMS);
            v_flex()
                .gap_2()
                .mt_2()
                .p_3()
                .rounded(p.radius)
                .bg(p.bg.opacity(0.55))
                .border_1()
                .border_color(p.border)
                .when(cleanup.items.len() > 1, |v| {
                    v.child(
                        Checkbox::new(ElementId::Name(
                            format!("storage-all-{}", kind_id(kind)).into(),
                        ))
                        .checked(all)
                        .label(t("settings.storage.choose_all"))
                        .on_click(cx.listener(
                            move |this, checked: &bool, _, cx| {
                                if let Some(c) = this.report.as_ref().and_then(|r| r.cleanup(kind))
                                {
                                    this.selection.set_all(c, *checked);
                                }
                                cx.notify();
                            },
                        )),
                    )
                })
                .children(items)
                .when(more > 0, |v| {
                    v.child(div().text_xs().text_color(p.muted_fg).child(t_args(
                        "settings.storage.and_more",
                        &[("count", &more.to_string())],
                    )))
                })
        });
        let warning = matches!(
            kind,
            CleanupKind::OrphanPrefixes | CleanupKind::StrayFolders | CleanupKind::SteamLeftovers
        )
        .then(|| {
            Alert::warning(
                ElementId::Name(format!("storage-warning-{}", kind_id(kind)).into()),
                kind_text(kind, "warning"),
            )
        });
        v_flex()
            .id(ElementId::Name(
                format!("storage-row-{}", kind_id(kind)).into(),
            ))
            .debug_selector(move || format!("storage-row-{}", kind_id(kind)))
            .w_full()
            .gap_2()
            .px_4()
            .py_3p5()
            .when(focused, |v| {
                v.bg(p.primary.opacity(0.06))
                    .border_l_2()
                    .border_color(p.primary)
            })
            .child(header)
            .children(warning)
            .children(list)
            .into_any_element()
    }

    fn render_already_clean(&self, empty: &[&Cleanup], cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(cx);
        let label = count_text(
            empty.len(),
            "settings.storage.cleanup.already_clean_one",
            "settings.storage.cleanup.already_clean_other",
        );
        let header = h_flex()
            .id("storage-already-clean-toggle")
            .w_full()
            .px_4()
            .py_3()
            .justify_between()
            .items_center()
            .gap_2()
            .keyboard_focusable(cx)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.already_clean_open = !this.already_clean_open;
                cx.notify();
            }))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::CircleCheck)
                            .small()
                            .text_color(p.success),
                    )
                    .child(div().text_sm().text_color(p.muted_fg).child(label)),
            )
            .child(
                Icon::new(if self.already_clean_open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .small()
                .text_color(p.muted_fg),
            );
        let body = self.already_clean_open.then(|| {
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_2()
                .p_3()
                .border_t_1()
                .border_color(p.border)
                .bg(p.bg.opacity(0.35))
                .children(empty.iter().map(|c| {
                    h_flex()
                        .flex_1()
                        .min_w(rems(18.))
                        .gap_2()
                        .items_start()
                        .p_2p5()
                        .rounded(p.radius)
                        .bg(p.secondary)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            Icon::new(kind_icon(c.kind))
                                .small()
                                .text_color(p.muted_fg)
                                .mt_0p5()
                                .flex_shrink_0(),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .child(kind_text(c.kind, "title")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.muted_fg)
                                        .child(kind_text(c.kind, "description")),
                                ),
                        )
                }))
        });
        card_box(p).child(header).children(body).into_any_element()
    }
}

impl Render for StoragePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| {
                let placeholder = t("settings.storage.search_games");
                this.search
                    .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
            });
        }
        let error = self
            .error
            .clone()
            .map(|e| Alert::error("storage-error", e).title(t("settings.storage.measure_failed")));
        let Some(report) = self.report.clone() else {
            return v_flex()
                .gap_4()
                .children(error)
                .when(self.loading, |v| {
                    v.child(muted(t("settings.storage.measuring"), cx))
                })
                .into_any_element();
        };
        let refreshing = models(cx).library.read(cx).refreshing;
        let (info, radius) = (cx.theme().info, cx.theme().radius);
        let tab_body: AnyElement = match self.active_tab {
            StorageTab::Games => v_flex()
                .id("storage-tab-games")
                .debug_selector(|| "storage-tab-games".into())
                .w_full()
                .gap_4()
                .when(!report.disks.is_empty(), |v| {
                    v.child(self.render_treemap_card(&report, cx))
                })
                .when(report.disks.iter().any(|d| !d.games.is_empty()), |v| {
                    v.child(self.render_games(&report, cx))
                })
                .into_any_element(),
            StorageTab::Cleanup => self.render_cleanup_tab(&report, cx),
        };
        v_flex()
            .w_full()
            .gap_4()
            .children(error)
            .when(refreshing, |v| {
                v.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .px_3()
                        .py_2()
                        .rounded(radius)
                        .bg(info.opacity(0.11))
                        .border_1()
                        .border_color(info.opacity(0.3))
                        .text_xs()
                        .text_color(info)
                        .child(Icon::new(IconName::RefreshCw).small())
                        .child(t("settings.storage.cleanup.refreshing_library")),
                )
            })
            .child(self.render_summary(&report, cx))
            .when(report.disks.is_empty(), |v| {
                v.child(muted(t("settings.storage.no_disks"), cx))
            })
            .when(!report.disks.is_empty(), |v| {
                v.child(self.render_drives(&report, cx))
            })
            .child(self.render_tabs(&report, cx))
            .child(tab_body)
            .into_any_element()
    }
}

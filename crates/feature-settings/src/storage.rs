//! The Storage section (`Route::Settings("storage")`): every disk holding
//! Irori's games, prefixes, Wine builds, emulators and caches, with a usage
//! bar and a treemap of its games, and the cleanups that free space safely.
//!
//! The report comes from `Backend::storage_report`, measured off the UI
//! thread and cached on disk; opening the section reuses the cache and
//! Rescan measures again. Each cleanup lists what it deletes with a box per
//! item, and asks before deleting, naming how much goes and whether it goes
//! to the trash. The game list sorts installed games by size, last played, or
//! name, and opens or uninstalls each.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::util::format_bytes;
use irori_services_prefixes::{
    PrefixServiceExt as _,
    storage::{CleanupKind, GameSize, StorageReport},
};
use irori_ui::art::LruImageCache;
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::t;
use irori_ui::{backend, models};

use crate::i18n::LanguageStamp;
use crate::widgets::muted;

/// Maximum width of the Storage content column in `SettingsView`.
pub(crate) const STORAGE_MAX_WIDTH_REM: f32 = 104.;
/// Games drawn as their own treemap tile per disk; the rest share one.
const TREEMAP_TILES: usize = 30;
/// Bounded decoded-image cache for treemap tiles and visible storage rows.
const STORAGE_IMAGE_CACHE_CAPACITY: usize = 36;
/// The treemap's width over its height, for the tiles' shapes.
const TREEMAP_ASPECT: f64 = 3.1;
/// Height of the treemap on desktop viewports, in rem.
const TREEMAP_REM: f32 = 11.5;
/// Compact height of the treemap on Steam Deck / narrow viewports, in rem.
const TREEMAP_COMPACT_REM: f32 = 10.;
/// Viewport width threshold (in rem) below which compact layout adjustments apply.
const COMPACT_VIEWPORT_REM: f32 = 72.;
/// Tiles narrower or shorter than this share of the treemap carry no label.
const LABEL_MIN: (f32, f32) = (0.095, 0.19);
/// Width of the art thumbnails in treemap tiles and list rows, in pixels.
const TILE_ART_PX: u32 = 480;
const THUMB_ART_PX: u32 = 160;
/// Smallest share of a disk's games shown as its own tile before grouping the tail.
const CLUSTER_MIN_SHARE: f64 = 0.036;
/// Items shown initially before the "Show all (N)" expansion control.
const INITIAL_LISTED_ITEMS: usize = 8;
/// Games shown in the installed games list before the "Show all (N)" toggle.
const INITIAL_GAME_ROWS: usize = 30;
/// Height of a game list row, in rem.
const GAME_ROW_REM: f32 = 3.5;
/// A game not played for this many days is highlighted as idle.
const IDLE_DAYS: i64 = 182;
/// Percentage at or above which a drive usage pill uses the warning tone.
const DRIVE_WARN_PERCENT: u64 = 70;

/// Active workspace tab in the Storage view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum StorageTab {
    #[default]
    Games,
    Cleanup,
    Folders,
}

mod cleanup_actions;
mod cleanup_view;
mod games_view;
mod model;
mod overview;
mod rows;
#[cfg(test)]
mod tests;

pub(crate) use model::GameSort;
use model::*;
use rows::GameRow;

/// The Storage section's content.
pub(crate) struct StoragePanel {
    pub(super) folder_settings: Option<gpui_kit::Entity<crate::form::SettingsForm>>,
    report: Option<Arc<StorageReport>>,
    loading: bool,
    error: Option<SharedString>,
    active_tab: StorageTab,
    folders: Option<Entity<crate::library_folders::LibraryFoldersPanel>>,
    selected_drive: Option<usize>,
    treemap_drive: usize,
    treemap_collapsed: bool,
    search: Entity<InputState>,
    search_query: String,
    sort: GameSort,
    only_never_played: bool,
    only_managed: bool,
    cached_rows: Rc<Vec<GameRow>>,
    show_all_games: bool,
    selection: Selection,
    cleaning: bool,
    cleaning_kind: Option<CleanupKind>,
    expanded: HashSet<CleanupKind>,
    expanded_all: HashSet<CleanupKind>,
    highlighted_cleanup: Option<CleanupKind>,
    images: Entity<LruImageCache>,
    downloaded_media: Entity<crate::screenscraper::DownloadedMediaCard>,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl StoragePanel {
    fn render_tabs(&self, report: Option<&StorageReport>, cx: &mut Context<Self>) -> AnyElement {
        let game_count: usize = report
            .into_iter()
            .flat_map(|r| r.disks.iter())
            .map(|d| d.games.len())
            .sum();
        let chosen_bytes = self.selected_cleanup_bytes();
        div()
            .w_full()
            .child(
                CapsuleTabs::new("storage-tabs")
                    .selected_index(self.active_tab as usize)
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
                    .child(
                        CapsuleTab::new(t("settings.group.folders"))
                            .icon(IconName::FolderOpen)
                            .debug_selector("storage-folders-tab"),
                    )
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.active_tab = match *ix {
                            1 => StorageTab::Cleanup,
                            2 => StorageTab::Folders,
                            _ => StorageTab::Games,
                        };
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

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
            folder_settings: None,
            report: None,
            loading: false,
            error: None,
            active_tab: StorageTab::Games,
            folders: None,
            selected_drive: None,
            treemap_drive: 0,
            treemap_collapsed: false,
            search,
            search_query: String::new(),
            sort: GameSort::default(),
            only_never_played: false,
            only_managed: false,
            cached_rows: Rc::new(Vec::new()),
            show_all_games: false,
            selection: Selection::default(),
            cleaning: false,
            cleaning_kind: None,
            expanded: HashSet::new(),
            expanded_all: HashSet::new(),
            highlighted_cleanup: None,
            images: LruImageCache::new(STORAGE_IMAGE_CACHE_CAPACITY, cx),
            downloaded_media: cx.new(crate::screenscraper::DownloadedMediaCard::new),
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

    pub(crate) fn is_cleanup_tab(&self) -> bool {
        self.active_tab == StorageTab::Cleanup
    }

    pub(crate) fn selected_cleanup_bytes(&self) -> u64 {
        self.report
            .as_ref()
            .map(|r| r.cleanups.iter().map(|c| self.selection.bytes(c)).sum())
            .unwrap_or(0)
    }

    pub(crate) fn clear_image_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
    }

    /// Measure on first show; later shows keep what is on screen.
    pub(crate) fn ensure_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.report.is_none() {
            self.load(false, window, cx);
        }
    }

    /// Jump directly to Free Up Space, optionally expanding and highlighting a
    /// category (used by Settings -> Media & metadata and drive holdings).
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

    pub(crate) fn open_folders(&mut self, cx: &mut Context<Self>) {
        self.active_tab = StorageTab::Folders;
        cx.notify();
    }

    pub(crate) fn step_tab(&mut self, delta: isize, cx: &mut Context<Self>) {
        const ORDER: [StorageTab; 3] =
            [StorageTab::Games, StorageTab::Cleanup, StorageTab::Folders];
        let idx = ORDER
            .iter()
            .position(|&t| t == self.active_tab)
            .unwrap_or(0);
        let len = ORDER.len();
        let next = if delta >= 0 {
            (idx + 1) % len
        } else {
            (idx + len - 1) % len
        };
        self.active_tab = ORDER[next];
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

    pub(super) fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    pub(super) fn rebuild_game_rows(&mut self, cx: &App) {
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

    pub(super) fn cleanup_totals(&self, report: &StorageReport) -> (u64, usize, u64) {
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
        if self.active_tab == StorageTab::Folders {
            let folders = self
                .folders
                .get_or_insert_with(|| {
                    cx.new(|cx| crate::library_folders::LibraryFoldersPanel::new(window, cx))
                })
                .clone();
            return v_flex()
                .w_full()
                .gap_3()
                .child(self.render_tabs(self.report.as_deref(), cx))
                .children(self.folder_settings.clone())
                .child(div().max_w(rems(64.)).child(folders))
                .into_any_element();
        }
        let Some(report) = self.report.clone() else {
            return v_flex()
                .child(self.render_tabs(None, cx))
                .gap_4()
                .children(error)
                .when(self.loading, |v| {
                    v.child(muted(t("settings.storage.measuring"), cx))
                })
                .when(!self.loading, |v| {
                    v.child(h_flex().child(self.rescan_action(cx)))
                })
                .into_any_element();
        };
        let refreshing = models(cx).library.read(cx).refreshing;
        let info = cx.theme().info;
        let info_fg = irori_ui::style::legible(
            info,
            &[cx.theme().background],
            irori_ui::style::TEXT_CONTRAST,
            cx,
        );
        let tab_body: AnyElement = match self.active_tab {
            StorageTab::Games => v_flex()
                .id("storage-tab-games")
                .debug_selector(|| "storage-tab-games".into())
                .w_full()
                .gap_4()
                .when(report.disks.is_empty(), |v| {
                    v.child(muted(t("settings.storage.no_disks"), cx))
                })
                .when(!report.disks.is_empty(), |v| {
                    v.child(self.render_capacity(&report, window, cx))
                })
                .when(report.disks.iter().any(|d| !d.games.is_empty()), |v| {
                    v.child(
                        gpui_kit::div()
                            .w_full()
                            .debug_selector(|| "storage-installed".into())
                            .child(self.render_games(&report, window, cx)),
                    )
                })
                .into_any_element(),
            StorageTab::Cleanup => self.render_cleanup_tab(&report, cx),
            StorageTab::Folders => div().into_any_element(),
        };
        v_flex()
            .w_full()
            .gap_3()
            .children(error)
            .when(refreshing, |v| {
                v.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .px_3()
                        .py_1p5()
                        .rounded_full()
                        .bg(info.opacity(0.11))
                        .border_1()
                        .border_color(info.opacity(0.3))
                        .text_xs()
                        .text_color(info_fg)
                        .child(Icon::new(IconName::RefreshCw).small())
                        .child(t("settings.storage.cleanup.refreshing_library")),
                )
            })
            .child(self.selection_summary(&report, cx))
            .child(self.render_tabs(Some(&report), cx))
            .when(self.active_tab == StorageTab::Cleanup, |v| {
                v.child(self.downloaded_media.clone())
            })
            .child(tab_body)
            .into_any_element()
    }
}

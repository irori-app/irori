//! Frame derivation, virtual-list layout items, and per-game state and
//! availability checks.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Context, Pixels, ScrollStrategy, SharedString, Size, Window, px, size};
use irori_core::settings::{CoverCaption, FocusSidebarMode, LibraryLayout, ListRowSize};
use irori_core::{GameId, GameInfo, InstallPlatform, Runner};
use irori_services::StoreFilter;
use irori_ui::i18n::t;
use irori_ui::{backend, models};

use super::{LibraryView, toolbar};
use crate::availability;
use crate::commands::GameState;
use crate::filter::{self, GroupKind, HiddenMode, StatusGroup};
use crate::grid::{self, GridMetrics};
use crate::layouts;
use crate::top::TopKind;

/// How long a checked shortcut state is trusted before it is checked again.
const SHORTCUT_TTL: Duration = Duration::from_secs(30);

/// One entry of the virtual list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    Top,
    /// Room for the toolbar under the top row (see `toolbar.rs`).
    Toolbar,
    Heading,
    /// The heading of `Frame::groups[ix]`.
    GroupHeading(usize),
    ListHeader,
    /// The games at `start..end` of the shown list.
    GridRow {
        start: usize,
        end: usize,
    },
    ListRow(usize),
    /// One compact single-column row inside Focus `List` mode.
    FocusListRow(usize),
}

#[derive(Debug, Clone, PartialEq)]
struct FrameKey {
    count: usize,
    top: Option<(TopKind, usize)>,
    groups: Vec<(GroupKind, usize)>,
    layout: LibraryLayout,
    focus_sidebar_mode: FocusSidebarMode,
    /// Width of the region the covers or rows fill, in rem.
    list_rem: u32,
    metrics: GridMetrics,
    rem: Pixels,
    width: Pixels,
    /// Height of the toolbar's room in the list, in whole pixels; zero
    /// when the toolbar is in the header.
    toolbar: u32,
    /// Height of the "Continue playing" card row in 1/16 rem units.
    top_card_h: u32,
    /// Whether the top section is collapsed down to its heading row.
    top_collapsed: bool,
    /// Whether the view tabs strip is shown (controls redundant `Item::Heading`).
    quick_controls: bool,
}

/// Everything derived for the current frame. Rebuilt only when its inputs
/// change (the game list itself is cached in `FilteredGames`).
pub(super) struct Frame {
    pub(super) games: Arc<[Arc<GameInfo>]>,
    /// Sections of `games`; empty when the list is not grouped.
    pub(super) groups: Arc<[StatusGroup]>,
    pub(super) top: Option<(TopKind, Arc<[Arc<GameInfo>]>)>,
    /// Dynamic widths (in rem) for each "Continue playing" card.
    pub(super) top_card_widths: Vec<f32>,
    /// Shared height (in rem) for the "Continue playing" cards.
    pub(super) top_card_height_rem: f32,
    pub(super) stores: Vec<Runner>,
    /// Total installed games in the snapshot (cached per revision).
    pub(super) installed_count: usize,
    /// Title of the main section under the top row.
    pub(super) heading: SharedString,
    pub(super) metrics: GridMetrics,
    pub(super) caption: CoverCaption,
    pub(super) filter_label: bool,
    pub(super) row_size: ListRowSize,
    /// Which of `grid::LIST_COLUMNS` fit the width.
    pub(super) list_columns: [bool; 8],
    pub(super) list_widths: [f32; 8],
    /// Width of the Focus view's column of covers, in rem.
    pub(super) focus_rem: f32,
    pub(super) items: Rc<Vec<Item>>,
    pub(super) sizes: Rc<Vec<Size<Pixels>>>,
    /// Sum of every item height in `sizes`, cached so toolbar clamping stays O(1).
    pub(super) content_height: Pixels,
    key: Option<FrameKey>,
    /// The library lists one store's games, so store badges would all
    /// say the same.
    pub(super) one_store: bool,
    /// The toolbar sits in the list under the top row, not in the header.
    pub(super) toolbar_in_list: bool,
    /// Cached counts for the preset tabs and narrowing saved views.
    pub(super) chip_counts: Arc<crate::chips::ChipCountMap>,
    /// Lifted secondary text colour when a Grid/List game-art backdrop is shown.
    pub(super) muted_ink: Option<gpui_kit::Hsla>,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            games: Arc::from(Vec::new()),
            groups: Arc::from(Vec::new()),
            top: None,
            top_card_widths: Vec::new(),
            top_card_height_rem: grid::TOP_CARD_MIN_HEIGHT_REM,
            stores: Vec::new(),
            installed_count: 0,
            heading: SharedString::default(),
            metrics: grid::grid_metrics(60.0, 11.0),
            caption: Default::default(),
            filter_label: false,
            row_size: Default::default(),
            list_columns: [true; 8],
            list_widths: grid::LIST_COLUMNS,
            focus_rem: layouts::focus_column_rem(2, layouts::FOCUS_TILE_REM),
            items: Rc::default(),
            sizes: Rc::default(),
            content_height: px(0.),
            one_store: false,
            key: None,
            toolbar_in_list: false,
            chip_counts: Default::default(),
            muted_ink: None,
        }
    }
}

type LibFilterInputs<'a> = (
    &'a irori_services::LibrarySnapshot,
    &'a Arc<irori_services::UserData>,
    &'a Arc<irori_services::CategoryIndex>,
    &'a Arc<HashSet<GameId>>,
    &'a Arc<HashSet<GameId>>,
);

impl LibraryView {
    fn filtered_games_and_groups(
        &mut self,
        filter: &filter::ViewFilter,
        stores: &[Runner],
        lib: LibFilterInputs<'_>,
        cx: &App,
    ) -> (Arc<[Arc<irori_core::GameInfo>]>, Arc<[filter::StatusGroup]>) {
        let (snapshot, user, categories, updates, missing) = lib;
        let b = backend(cx);
        let achievements = b.cached_achievement_index();
        let prefixes = irori_services_prefixes::PrefixServiceExt::cached_library_prefix_index(&b);
        let extras = filter::PrefixFilterExtras {
            updates,
            missing,
            achievements: &achievements,
            prefixes: Some(&prefixes),
        };
        let games = self
            .games
            .get_in_with_prefixes(filter, stores, snapshot, user, categories, extras);
        (games, self.games.groups())
    }

    /// The body excludes the shell rail. Keep card conditions on the same
    /// viewport as the virtual grid and fall back during the first layout.
    pub(super) fn card_facts(&self, window: &Window) -> irori_ui::pack_theme::scenes::Facts {
        let mut facts = irori_ui::pack_theme::scene::facts(window);
        if self.viewport.width > px(0.) {
            facts.usable_rem = self.viewport.width / window.rem_size();
        }
        facts
    }

    fn sync_card_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Preview and Discard can change the active layout without a settings event.
        self.density = irori_ui::pack_theme::card_density(&self.ui_prefs, cx);
        use irori_ui::pack_theme::scene;
        let mut options = irori_ui::pack_theme::scenes::Options::default();
        if let Some((s, p)) = scene::desktop("desktop.library", cx)
            && p.layout
            && s.root.is_some()
        {
            options = s.options.resolve(p);
            if let Some(gap) = s.native_gap(p, self.card_facts(window)) {
                self.density = irori_ui::pack_theme::cards::density(gap);
            }
        }
        // Never write a theme override back to the user's tab or settings.
        // The grid, column headers, thumbnails and overscan read one snapshot.
        self.frame.caption = options.caption.unwrap_or_else(|| match self.layout {
            LibraryLayout::Focus => self.ui_prefs.focus_cover_caption(),
            _ => self.ui_prefs.cover_caption,
        });
        use irori_ui::pack_theme::scenes::Legend;
        self.frame.caption = match self.board.legend() {
            Legend::Overlay | Legend::Hidden => CoverCaption::None,
            Legend::Above | Legend::Below => {
                if self.frame.caption == CoverCaption::Full {
                    CoverCaption::Full
                } else {
                    CoverCaption::Title
                }
            }
            Legend::Native => self.frame.caption,
        };
        self.frame.filter_label = options.filter_text(self.card_facts(window).usable_rem);
        self.frame.row_size = options.row_size.unwrap_or(self.list_row_size);
        if std::mem::take(&mut self.tile_slider_dirty) {
            let size = self.tile_rem;
            self.tile_slider
                .update(cx, |s, cx| s.set_value(size, window, cx));
        }
    }

    pub(super) fn prepare_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_board(window, cx);
        self.sync_card_layout(window, cx);
        let m = models(cx).clone();
        let (snapshot, user, updates, categories) = {
            let lib = m.library.read(cx);
            (
                lib.snapshot.clone(),
                lib.user.clone(),
                lib.updates.clone(),
                lib.categories.clone(),
            )
        };
        let stores = {
            let accounts = m.accounts.read(cx);
            let with_games = self
                .stores_with_games
                .get(&snapshot, filter::stores_with_games);
            filter::offered_stores(with_games, &|r| accounts.is_logged_in(&r))
        };
        let filter = self.filters.read(cx).filter().clone();
        self.check_availability(&snapshot, cx);
        let missing = self.availability.missing().clone();

        let compact_search = self.layout == LibraryLayout::Focus && !snapshot.games.is_empty();
        let placeholder =
            super::search_placeholder_for(self.active_tab.as_ref(), compact_search, &user);
        if self.search_placeholder_applied.as_ref() != Some(&placeholder) {
            let text = placeholder.clone();
            self.search
                .update(cx, |s, cx| s.set_placeholder(text, window, cx));
            self.search_placeholder_applied = Some(placeholder);
        }

        if self.ui_prefs.library_quick_controls {
            if let Some(cached) = self.chip_counts.get_if_fresh(
                snapshot.revision,
                &user,
                &categories,
                &stores,
                &updates,
                &missing,
            ) {
                self.frame.chip_counts = cached;
            } else {
                let smart_ids = crate::views::smart_collection_ids(&user);
                let inputs = crate::chips::ChipCountInputs {
                    smart_ids: &smart_ids,
                    stores: &stores,
                    library: &snapshot,
                    user: &user,
                    categories: &categories,
                    updates: &updates,
                    missing: &missing,
                };
                self.frame.chip_counts = self.chip_counts.get_arc(&inputs);
            }
        }

        let ext_cols = self.sync_ext_collections(cx);
        let (games, groups) = self.filtered_games_and_groups(
            &filter,
            &stores,
            (&snapshot, &user, &categories, &updates, &missing),
            cx,
        );
        if filter.group != self.grouping {
            if self.frame.key.is_some() {
                self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            self.grouping = filter.group;
        }
        // Focus keeps to the covers; its page says the rest.
        let top = if !self.board_active()
            && filter.query.trim().is_empty()
            && filter.hidden != HiddenMode::Only
            && self.layout != LibraryLayout::Focus
        {
            let app = &m.settings.read(cx).app;
            self.top.get(
                app.library_top_section,
                app.max_recent_games as usize,
                filter.hidden == HiddenMode::Show && !snapshot.hidden_locked,
                &snapshot,
                &user,
            )
        } else {
            None
        };

        let rem = window.rem_size();
        let width = if self.viewport.width > px(0.) {
            self.viewport.width
        } else {
            irori_ui::style::visible_size(window).width
        };
        let height = if self.viewport.height > px(0.) {
            self.viewport.height
        } else {
            irori_ui::style::visible_size(window).height
        };
        // The measured width is the library's whole body; the drawer and the
        // Focus page take their share of it.
        let body_rem = f32::from(width) / f32::from(rem);
        let focus_tile = layouts::focus_tile_rem(self.focus_cover_size);
        // Following the window's width switches the view for now; the
        // user's own choice stays what is saved.
        if self.ui_prefs.library_auto_layout {
            let wide = layouts::wide_enough_for_focus(body_rem, focus_tile);
            if let Some(layout) = layouts::auto_layout(self.layout, self.auto_wide, wide) {
                self.layout = layout;
                if !self.compat_active() {
                    self.cancel_compat();
                }
                self.scroll_to_focused();
                // The rows above were worked out for the other view.
                cx.notify();
            }
            self.auto_wide = Some(wide);
        }
        let focus_rem = match self.focus_sidebar_mode {
            FocusSidebarMode::List => layouts::focus_list_width(self.focus_list_rem, body_rem),
            FocusSidebarMode::Covers => layouts::focus_column_rem_at(
                layouts::focus_columns_for_at(
                    self.ui_prefs.library_focus_columns,
                    body_rem,
                    focus_tile,
                    self.density,
                ),
                focus_tile,
                self.density,
            ),
        };
        let list_rem = match self.layout {
            LibraryLayout::Grid if self.panels.drawer_open => {
                body_rem - layouts::drawer_width(self.panels.drawer_rem, body_rem)
            }
            LibraryLayout::Focus => focus_rem,
            _ => body_rem,
        };
        let available = (list_rem - 2.0 * grid::EDGE_REM).max(0.0);
        let caption = self.frame.caption;
        let mut metrics = match self.layout {
            LibraryLayout::Focus => {
                grid::focus_metrics_at(available, focus_tile, self.density, caption)
            }
            _ => grid::grid_metrics_shaped(
                available,
                self.tile_rem,
                self.density,
                caption,
                self.board.picture(self.cover_shape),
            ),
        };
        metrics.list_row_rem = grid::list_row_rem(self.frame.row_size, self.density);
        metrics.focus_list_row_rem = grid::focus_list_row_rem(self.density);
        let (top_card_widths, top_card_height_rem) = match &top {
            Some((kind, games)) => {
                grid::top_card_widths_for(games.len(), available, *kind == TopKind::ContinuePlaying)
            }
            None => (Vec::new(), grid::TOP_CARD_MIN_HEIGHT_REM),
        };
        let installed_count = *self.installed_count.get(&snapshot, |lib| {
            lib.games.iter().filter(|g| g.is_installed).count()
        });
        // The top row isn't filtered, so the controls that filter sit under
        // it; without one (or with nothing to show) they stay in the header.
        let toolbar_in_list = top.is_some() && !games.is_empty();
        let toolbar_height = self.toolbar_height(rem);

        let top_collapsed = self.ui_prefs.library_top_collapsed;
        let quick_controls = self.ui_prefs.library_quick_controls;
        let key = FrameKey {
            count: games.len(),
            top: top.as_ref().map(|(k, g)| (*k, g.len())),
            groups: groups
                .iter()
                .map(|g| (g.kind.clone(), g.range.len()))
                .collect(),
            layout: self.layout,
            focus_sidebar_mode: self.focus_sidebar_mode,
            list_rem: (list_rem * 16.0).round() as u32,
            metrics,
            rem,
            width,
            toolbar: if toolbar_in_list {
                f32::from(toolbar_height).round() as u32
            } else {
                0
            },
            top_card_h: (top_card_height_rem * 16.0).round() as u32,
            top_collapsed,
            quick_controls,
        };
        let had_frame = self.frame.key.is_some();
        if self.frame.key.as_ref() != Some(&key) {
            let mut items = Vec::new();
            if top.is_some() {
                items.push(Item::Top);
                if toolbar_in_list {
                    items.push(Item::Toolbar);
                }
                // Grouped lists head each section instead; with view tabs visible
                // the active tab already names the shown list.
                if groups.is_empty() && !quick_controls {
                    items.push(Item::Heading);
                }
            }
            if self.layout == LibraryLayout::List {
                items.push(Item::ListHeader);
            }
            for (ix, range) in section_ranges(&groups, games.len()).into_iter().enumerate() {
                if !groups.is_empty() {
                    items.push(Item::GroupHeading(ix));
                }
                match self.layout {
                    LibraryLayout::Focus if self.focus_sidebar_mode == FocusSidebarMode::List => {
                        items.extend(range.map(Item::FocusListRow))
                    }
                    LibraryLayout::Grid | LibraryLayout::Focus => {
                        items.extend(range.clone().step_by(metrics.columns.max(1)).map(|start| {
                            Item::GridRow {
                                start,
                                end: (start + metrics.columns).min(range.end),
                            }
                        }))
                    }
                    LibraryLayout::List => items.extend(range.map(Item::ListRow)),
                }
            }
            let top_kind = top.as_ref().map(|(k, _)| *k);
            let sizes: Vec<Size<Pixels>> = items
                .iter()
                .map(|item| match item {
                    Item::Toolbar => size(width, toolbar_height),
                    _ => size(
                        width,
                        rem * item_rem(
                            *item,
                            top_kind,
                            top_card_height_rem,
                            top_collapsed,
                            &metrics,
                        ),
                    ),
                })
                .collect();
            let content_height = sizes.iter().fold(px(0.), |sum, s| sum + s.height);
            self.frame.items = Rc::new(items);
            self.frame.sizes = Rc::new(sizes);
            self.frame.content_height = content_height;
            self.frame.key = Some(key);
        }
        // Picks a filter or search now hides are dropped: bulk actions only
        // ever touch games on screen.
        if !Arc::ptr_eq(&self.frame.games, &games) {
            self.selection.keep_shown(&games);
        }
        let prev_toolbar_in_list = self.frame.toolbar_in_list;
        self.frame.games = games;
        self.frame.groups = groups;
        self.frame.top = top;
        self.frame.top_card_widths = top_card_widths;
        self.frame.top_card_height_rem = top_card_height_rem;
        self.frame.installed_count = installed_count;
        self.frame.toolbar_in_list = toolbar_in_list;
        if had_frame && toolbar_in_list != prev_toolbar_in_list && self.look_open {
            // The View trigger moves between the top header and the in-list toolbar
            // when a top section appears or disappears; close the popover cleanly
            // instead of teleporting it out from under the cursor.
            self.look_open = false;
        }
        self.frame.stores = stores;
        self.frame.one_store = match filter.store {
            StoreFilter::Store(Runner::Emulation) => filter.systems.len() == 1,
            StoreFilter::Store(_) => true,
            _ => false,
        };
        self.frame.heading = if filter.has_categories() {
            crate::ext_collections::category_heading_with_ext(&filter, &user, &ext_cols).into()
        } else if filter.favourites_only {
            t("library.heading.favourites")
        } else if filter.install == crate::filter::InstallFilter::Installed {
            t("library.chips.installed")
        } else if filter.store == StoreFilter::Store(Runner::Emulation) {
            t("library.chips.emulated")
        } else if self.active_tab == Some(crate::views::TabKey::RecentlyAdded) {
            t("library.views.builtin.recently_added")
        } else {
            t("library.heading.all")
        };
        self.frame.metrics = metrics;
        self.prepare_list_columns(&filter, available);
        self.frame.focus_rem = focus_rem;
        self.follow_selection();
        if std::mem::take(&mut self.scroll_pending) {
            // A new view keeps the selected game in view, else it opens at
            // its top: the old view's offset means nothing in its rows.
            match self.focused_ix.and_then(|ix| self.item_of_game(ix)) {
                Some(item) => self.scroll.scroll_to_item(item, ScrollStrategy::Center),
                None => self.scroll.scroll_to_item(0, ScrollStrategy::Top),
            }
        }

        // Top-row banners show art and a logo each; only the cards that fit
        // the row are rendered.
        let top_images = match &self.frame.top {
            Some(_) => 2 * self.frame.top_card_widths.len(),
            None => 0,
        };
        let (per_row, row_rem) = self.image_cache_row_metrics(&metrics);
        let capacity = grid::cached_images(
            per_row,
            row_rem,
            f32::from(height) / f32::from(rem),
            top_images,
        );
        if capacity != self.image_capacity {
            self.image_capacity = capacity;
            self.images.update(cx, |images, cx| {
                images.set_capacity(capacity, Some(window), cx)
            });
        }
    }

    fn sync_ext_collections(
        &mut self,
        cx: &App,
    ) -> Arc<Vec<crate::ext_collections::ExtCollection>> {
        let (rev, cols) = crate::ext_collections::current_with_rev(cx);
        self.games.set_ext_collections(rev, cols.clone());
        cols
    }

    fn image_cache_row_metrics(&self, metrics: &GridMetrics) -> (usize, f32) {
        match self.layout {
            LibraryLayout::Focus if self.focus_sidebar_mode == FocusSidebarMode::List => {
                (1, metrics.focus_list_row_rem)
            }
            LibraryLayout::Grid | LibraryLayout::Focus => (metrics.columns, metrics.row_rem),
            LibraryLayout::List => (1, metrics.list_row_rem),
        }
    }

    pub(super) fn columns(&self) -> usize {
        match self.layout {
            LibraryLayout::Focus if self.focus_sidebar_mode == FocusSidebarMode::List => 1,
            LibraryLayout::Grid | LibraryLayout::Focus => self.frame.metrics.columns,
            LibraryLayout::List => 1,
        }
    }

    /// Keep the selection on a shown game after the list changed: Focus
    /// always shows one, the drawer closes when its game went.
    fn follow_selection(&mut self) {
        let len = self.frame.games.len();
        let found = self.focused.as_ref().and_then(|id| self.games.position(id));
        let always = self.layout == LibraryLayout::Focus;
        match layouts::keep_selection(found, self.focused_ix, len, always) {
            Some(ix) => {
                self.focused_ix = Some(ix);
                if found != Some(ix) {
                    self.focused = Some(self.frame.games[ix].id());
                }
            }
            // The grid's keyboard place is kept for when the game shows again;
            // its drawer closes.
            None => self.panels.drawer_open = false,
        }
    }

    /// Virtual-list index of the row holding the game at `game_ix`.
    pub(super) fn item_of_game(&self, game_ix: usize) -> Option<usize> {
        self.frame.items.iter().position(|item| match item {
            Item::GridRow { start, end } => (*start..*end).contains(&game_ix),
            Item::ListRow(i) | Item::FocusListRow(i) => *i == game_ix,
            _ => false,
        })
    }

    /// Ranges of the shown list that start a new row.
    pub(super) fn sections(&self) -> Vec<Range<usize>> {
        section_ranges(&self.frame.groups, self.frame.games.len())
    }

    // ---- state and commands ---------------------------------------------

    pub(super) fn state_for(&self, game: &GameInfo, in_recent: bool, cx: &App) -> GameState {
        let m = models(cx);
        let lib = m.library.read(cx);
        let id = game.id();
        GameState {
            installed: game.is_installed,
            installable: game.installable,
            sideload: id.runner == Runner::Sideload,
            recomp: id.runner == Runner::Recomp,
            browser: game.browser_url.is_some()
                || game.installed_platform() == Some(InstallPlatform::Browser),
            external: !id.runner.manages_installs(),
            client: id.runner == Runner::Steam,
            status: m.statuses.read(cx).kind(&id),
            has_update: lib.has_update(&id),
            favourite: lib.is_favourite(&id),
            hidden: lib.is_hidden(&id),
            has_install_path: game.install_path().is_some(),
            in_recent,
            launching: self.launching.contains(&id),
            shortcut: self.shortcuts.get(&id).map(|(exists, _)| *exists),
            unavailable: game.is_installed && self.availability.missing().contains(&id),
            rom: id.runner == Runner::Emulation,
            romm: id.runner == Runner::Emulation && id.app_name.starts_with("romm:"),
            romm_configured: irori_ui::hooks::romm_configured(cx),
            viewer_mode: irori_ui::models::viewer_mode(cx),
        }
    }

    /// Start a background availability check when the library changed.
    fn check_availability(
        &mut self,
        snapshot: &irori_services::LibrarySnapshot,
        cx: &mut Context<Self>,
    ) {
        let revision = snapshot.revision;
        if !self.availability.start(revision) {
            return;
        }
        let ids = availability::candidates(snapshot);
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let mut missing = HashSet::new();
            for id in ids {
                if let Some(store) = b.store(&id.runner)
                    && !store.is_available(&id.app_name).await
                {
                    missing.insert(id);
                }
            }
            missing
        });
        cx.spawn(async move |this, cx| {
            let missing = task.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                if this.availability.finish(revision, missing) {
                    let any_missing = !this.availability.missing().is_empty();
                    this.filters_panel
                        .update(cx, |p, cx| p.set_has_missing(any_missing, cx));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Check whether a game has shortcuts, unless a recent answer is known.
    pub(super) fn check_shortcut(&mut self, id: &GameId, cx: &mut Context<Self>) {
        if self
            .shortcuts
            .get(id)
            .is_some_and(|(_, at)| at.elapsed() < SHORTCUT_TTL)
        {
            return;
        }
        let Some(game) = self.game(id, cx).filter(|g| g.is_installed) else {
            return;
        };
        if !self.shortcut_checks.insert(id.clone()) {
            return;
        }
        let task = irori_ui::state::run_infallible(cx, async move {
            irori_extras::shortcuts::exists(&game).await
        });
        let id = id.clone();
        cx.spawn(async move |this, cx| {
            let exists = task.await;
            this.update(cx, |this, _| {
                this.shortcut_checks.remove(&id);
                if let Some(exists) = exists {
                    this.shortcuts.insert(id, (exists, Instant::now()));
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn game(&self, id: &GameId, cx: &App) -> Option<Arc<GameInfo>> {
        models(cx).library.read(cx).snapshot.get(id).cloned()
    }

    pub(super) fn game_card_facts(
        mut facts: irori_ui::pack_theme::scenes::Facts,
        game: &GameInfo,
        key: &str,
        cx: &App,
    ) -> irori_ui::pack_theme::scenes::Facts {
        facts.installed = game.is_installed;
        facts.media = game.cover_art().is_some() || game.hero_art().is_some();
        facts.achievements = irori_ui::backend(cx)
            .cached_achievement_index()
            .games
            .get(key)
            .is_some_and(|a| a.total > 0 && !a.partial);
        facts
    }
}

/// The sections of a list of `len` games, or the whole list when it is not
/// grouped.
fn section_ranges(groups: &[StatusGroup], len: usize) -> Vec<Range<usize>> {
    if groups.is_empty() {
        let whole = 0..len;
        vec![whole]
    } else {
        groups.iter().map(|g| g.range.clone()).collect()
    }
}

/// Height of a virtual-list item, in rem.
pub(super) fn item_rem(
    item: Item,
    _top: Option<TopKind>,
    top_card_height_rem: f32,
    top_collapsed: bool,
    metrics: &GridMetrics,
) -> f32 {
    match item {
        Item::Top if top_collapsed => grid::TOP_EYEBROW_REM + 0.35,
        Item::Top => grid::TOP_EYEBROW_REM + grid::ROW_INSET_REM + top_card_height_rem + 0.65,
        Item::Heading | Item::GroupHeading(_) => grid::HEADING_REM,
        Item::Toolbar => toolbar::TOOLBAR_REM,
        Item::ListHeader => 2.25,
        Item::GridRow { .. } => metrics.row_rem,
        Item::ListRow(_) => metrics.list_row_rem,
        Item::FocusListRow(_) => metrics.focus_list_row_rem,
    }
}

impl LibraryView {
    fn prepare_list_columns(&mut self, filter: &crate::filter::ViewFilter, available: f32) {
        let mut cols = self.ui_prefs.library_list_columns;
        if filter.sort == irori_services::LibrarySort::Score {
            cols.score = true;
        }
        if filter.install == crate::filter::InstallFilter::Installed {
            cols.status = false;
        }
        self.frame.list_columns = grid::list_columns_for(available, cols, self.frame.row_size);
        self.frame.list_widths = grid::list_widths(available, self.frame.list_columns);
        super::list_columns::adjust_widths(
            &mut self.frame.list_widths,
            self.frame.list_columns,
            available,
            grid::list_thumb_rem(self.frame.row_size),
            &self.ui_prefs.library_column_widths,
        );
    }
}

#[cfg(test)]
#[path = "focus_backdrop_tests.rs"]
mod focus_backdrop_tests;

//! Saved library views: the filters, grouping and sort of the library under
//! a name ("Playing now", "Backlog"), one click away in the toolbar, the
//! sidebar and the command palette.
//!
//! A few useful views are added the first time, and from then on they are
//! the user's like any other: renamed, reordered or deleted, never brought
//! back. Built-in views keep their translated name until renamed. Views are
//! kept in `state/library-views.json`; the search text is never part of one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use gpui_kit::{App, AppContext as _, Context, Entity, Global, SharedString, Task};
use irori_core::Paths;
use irori_core_io::json_store;
use irori_services::{EffectiveStatus, LibrarySort, ScoreProvider};
use irori_settings_schema::settings::{
    CoverShape, FocusCoverSize, FocusSidebarMode, IconStyle, LibraryLayout, ListRowSize,
};
use irori_ui::i18n::t;
use serde::{Deserialize, Serialize};

use crate::filter::{Grouping, InstallFilter, ViewFilter};
use crate::filters_panel::active_filters;

/// The views Irori adds the first time, kept apart so their names follow
/// the interface language until the user renames them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BuiltinView {
    /// Games being played, most recently played first.
    PlayingNow,
    /// Games planned, paused or never played, in status sections.
    Backlog,
    /// Installed games not finished or dropped, most recently played first.
    ReadyToPlay,
    /// Newest in the library first.
    RecentlyAdded,
}

impl BuiltinView {
    /// Built-in views added for a fresh library.
    pub const SEEDED: [BuiltinView; 1] = [BuiltinView::RecentlyAdded];

    /// Built-in views no longer seeded; untouched copies are trimmed once on
    /// upgrade while renamed or edited copies stay as user views.
    pub fn is_retired(self) -> bool {
        matches!(
            self,
            BuiltinView::PlayingNow | BuiltinView::Backlog | BuiltinView::ReadyToPlay
        )
    }

    pub fn name(self) -> SharedString {
        t(match self {
            BuiltinView::PlayingNow => "library.views.builtin.playing_now",
            BuiltinView::Backlog => "library.views.builtin.backlog",
            BuiltinView::ReadyToPlay => "library.views.builtin.ready_to_play",
            BuiltinView::RecentlyAdded => "library.views.builtin.recently_added",
        })
    }

    /// The criteria the view starts with.
    pub fn filter(self) -> ViewFilter {
        let statuses = |s: &[EffectiveStatus]| s.iter().copied().collect::<BTreeSet<_>>();
        match self {
            BuiltinView::PlayingNow => ViewFilter {
                statuses: statuses(&[EffectiveStatus::Playing]),
                sort: LibrarySort::LastPlayed,
                ..Default::default()
            },
            BuiltinView::Backlog => ViewFilter {
                statuses: statuses(&[
                    EffectiveStatus::PlanToPlay,
                    EffectiveStatus::OnHold,
                    EffectiveStatus::NotPlayed,
                ]),
                group: Grouping::Status,
                sort: LibrarySort::DateAdded,
                ..Default::default()
            },
            BuiltinView::ReadyToPlay => ViewFilter {
                install: InstallFilter::Installed,
                statuses: statuses(&[
                    EffectiveStatus::Playing,
                    EffectiveStatus::OnHold,
                    EffectiveStatus::PlanToPlay,
                    EffectiveStatus::Played,
                    EffectiveStatus::NotPlayed,
                ]),
                sort: LibrarySort::LastPlayed,
                ..Default::default()
            },
            BuiltinView::RecentlyAdded => ViewFilter {
                sort: LibrarySort::DateAdded,
                ..Default::default()
            },
        }
    }
}

/// One saved view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedView {
    /// Stable within the file; never reused.
    pub id: u64,
    /// The user's name. `None` for a built-in view not renamed yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin: Option<BuiltinView>,
    pub filter: ViewFilter,
    /// Layout pinned by this view (Grid, List or Focus), or `None` to keep
    /// whichever layout the library currently uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<LibraryLayout>,
}

impl SavedView {
    /// The name shown.
    pub fn label(&self) -> SharedString {
        match (&self.name, self.builtin) {
            (Some(name), _) => name.clone().into(),
            (None, Some(builtin)) => builtin.name(),
            (None, None) => SharedString::default(),
        }
    }

    /// Whether `filter` shows what this view shows (the search text aside).
    pub fn shows(&self, filter: &ViewFilter) -> bool {
        self.filter
            == ViewFilter {
                query: String::new(),
                ..filter.clone()
            }
    }

    /// Whether `filter` and `layout` match this view (the search text aside).
    /// Views without a pinned layout match any layout.
    pub fn matches(&self, filter: &ViewFilter, layout: LibraryLayout) -> bool {
        self.shows(filter) && self.layout.is_none_or(|pinned| pinned == layout)
    }
}

/// Why a view name cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    Empty,
    Exists,
}

impl NameError {
    pub fn message(self) -> SharedString {
        match self {
            NameError::Empty => t("library.views.name_empty"),
            NameError::Exists => t("library.views.name_exists"),
        }
    }
}

/// One tab in the library's top strip: a built-in preset or a dynamic
/// collection (smart category). `View(u64)` is kept deserializable so legacy
/// `library-views.json` files continue to load cleanly for the command palette.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum TabKey {
    All,
    Installed,
    Favorites,
    Emulated,
    RecentlyAdded,
    View(u64),
    Collection(String),
    ManualCollection(String),
}

impl TabKey {
    /// Whether this tab is one of the built-in library presets.
    pub fn is_preset(&self) -> bool {
        matches!(
            self,
            TabKey::All
                | TabKey::Installed
                | TabKey::Favorites
                | TabKey::Emulated
                | TabKey::RecentlyAdded
        )
    }

    /// Canonical JSON map key for per-tab visualization preferences.
    pub fn storage_key(&self) -> String {
        match self {
            TabKey::All => "all".into(),
            TabKey::Installed => "installed".into(),
            TabKey::Favorites => "favorites".into(),
            TabKey::Emulated => "emulated".into(),
            TabKey::RecentlyAdded => "recentlyAdded".into(),
            TabKey::View(id) => format!("view:{id}"),
            TabKey::Collection(id) => format!("collection:{id}"),
            TabKey::ManualCollection(name) => format!("manual:{name}"),
        }
    }
}

/// A sort order; one a newer Irori saved reads as none, so the rest of the
/// file still loads.
pub(crate) fn lenient_sort<'de, D>(d: D) -> Result<Option<LibrarySort>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Known(Option<LibrarySort>),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Repr::deserialize(d)? {
        Repr::Known(sort) => sort,
        Repr::Other(_) => None,
    })
}

/// Visualization preferences remembered independently for one library tab:
/// layout, cover shape, size, and sort/group order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TabViewPrefs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<LibraryLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_shape: Option<CoverShape>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid_icons: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_icons: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid_icon_style: Option<IconStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus_icon_style: Option<IconStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emulated_physical_media: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_row_size: Option<ListRowSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_cover_size: Option<FocusCoverSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_sidebar_mode: Option<FocusSidebarMode>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_sort"
    )]
    pub sort: Option<LibrarySort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score_provider: Option<ScoreProvider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descending: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Grouping>,
}

impl TabViewPrefs {
    pub fn is_empty(&self) -> bool {
        self.layout.is_none()
            && self.cover_shape.is_none()
            && self.grid_icons.is_none()
            && self.list_icons.is_none()
            && self.grid_icon_style.is_none()
            && self.focus_icon_style.is_none()
            && self.emulated_physical_media.is_none()
            && self.tile_size.is_none()
            && self.list_row_size.is_none()
            && self.focus_cover_size.is_none()
            && self.focus_sidebar_mode.is_none()
            && self.sort.is_none()
            && self.score_provider.is_none()
            && self.descending.is_none()
            && self.group.is_none()
    }
}

/// Smart category IDs in the user's canonical category order (pinned first,
/// then by name).
pub fn smart_collection_ids(user: &irori_services::UserData) -> Vec<String> {
    user.categories_in_order()
        .into_iter()
        .filter_map(|(cat, _)| match cat {
            irori_services::CategoryRef::Smart(id) => Some(id),
            irori_services::CategoryRef::Manual(_) => None,
        })
        .collect()
}

/// Saved library views (for the command palette) plus the tab strip's order,
/// visibility, active tab and per-tab visualization settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedViews {
    pub views: Vec<SavedView>,
    /// The built-in views were added once; deleting them keeps them gone.
    pub seeded: bool,
    /// Retired built-in views (Playing now, Backlog, Ready to play) were
    /// trimmed once when untouched.
    pub trimmed: bool,
    next_id: u64,
    /// User-defined tab order across presets and dynamic collections.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tab_order: Vec<TabKey>,
    /// Tabs hidden from the top strip (`All` and `Installed` are always shown).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden_tabs: BTreeSet<TabKey>,
    /// Per-tab visualization settings keyed by [`TabKey::storage_key`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tab_prefs: BTreeMap<String, TabViewPrefs>,
    /// Last active tab, restored on startup so `All` and `Recently added`
    /// remain distinct even when sort was customized.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab: Option<TabKey>,
    /// Built-in preset tabs pinned to the sidebar, in user-pinned order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned_presets: Vec<TabKey>,
    /// Custom display order of pinned sidebar entries (presets, smart
    /// collections, and manual collections mixed together). Empty falls back
    /// to `pinned_presets` followed by pinned categories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned_sidebar_order: Vec<TabKey>,
}

impl SavedViews {
    /// Add the built-in views the first time.
    pub fn seed(&mut self) {
        if self.seeded {
            return;
        }
        self.seeded = true;
        self.trimmed = true;
        for builtin in BuiltinView::SEEDED {
            let id = self.take_id();
            self.views.push(SavedView {
                id,
                name: None,
                builtin: Some(builtin),
                filter: builtin.filter(),
                layout: None,
            });
        }
    }

    /// One-time migration: remove retired built-in views (`PlayingNow`,
    /// `Backlog`, `ReadyToPlay`) that were never renamed (`name.is_none()`)
    /// and never edited (`filter == builtin.filter()`). Returns `true` when
    /// the migration ran so the caller can persist `trimmed: true`.
    pub fn trim_retired_builtins(&mut self) -> bool {
        if self.trimmed {
            return false;
        }
        self.trimmed = true;
        self.views.retain(|view| {
            !matches!(
                view.builtin,
                Some(b)
                    if b.is_retired()
                        && view.name.is_none()
                        && view.filter == b.filter()
                        && view.layout.is_none()
            )
        });
        true
    }

    fn take_id(&mut self) -> u64 {
        let used = self.views.iter().map(|v| v.id).max().unwrap_or(0);
        self.next_id = self.next_id.max(used) + 1;
        self.next_id
    }

    pub fn get(&self, id: u64) -> Option<&SavedView> {
        self.views.iter().find(|v| v.id == id)
    }

    /// The first view matching `filter` and `layout`, preferring views that
    /// explicitly pin `layout` over layout-agnostic views.
    pub fn active(&self, filter: &ViewFilter, layout: LibraryLayout) -> Option<&SavedView> {
        self.views
            .iter()
            .find(|v| v.layout == Some(layout) && v.shows(filter))
            .or_else(|| {
                self.views
                    .iter()
                    .find(|v| v.layout.is_none() && v.shows(filter))
            })
    }

    /// Check a name, ignoring case, against the other views (`renaming` is
    /// the view being renamed).
    pub fn validate_name(&self, raw: &str, renaming: Option<u64>) -> Result<String, NameError> {
        let name = raw.trim();
        if name.is_empty() {
            return Err(NameError::Empty);
        }
        let lower = name.to_lowercase();
        if self
            .views
            .iter()
            .any(|v| Some(v.id) != renaming && v.label().to_lowercase() == lower)
        {
            return Err(NameError::Exists);
        }
        Ok(name.to_string())
    }

    /// Save `filter` (without its search text) and optional pinned `layout` as
    /// a new view at the end.
    pub fn add(
        &mut self,
        name: &str,
        filter: &ViewFilter,
        layout: Option<LibraryLayout>,
    ) -> Result<u64, NameError> {
        let name = self.validate_name(name, None)?;
        let id = self.take_id();
        self.views.push(SavedView {
            id,
            name: Some(name),
            builtin: None,
            filter: ViewFilter {
                query: String::new(),
                ..filter.clone()
            },
            layout,
        });
        Ok(id)
    }

    /// Replace a view's criteria with `filter` and its pinned layout with `layout`.
    pub fn update_filter(
        &mut self,
        id: u64,
        filter: &ViewFilter,
        layout: Option<LibraryLayout>,
    ) -> bool {
        let Some(view) = self.views.iter_mut().find(|v| v.id == id) else {
            return false;
        };
        view.filter = ViewFilter {
            query: String::new(),
            ..filter.clone()
        };
        view.layout = layout;
        true
    }

    pub fn rename(&mut self, id: u64, name: &str) -> Result<(), NameError> {
        let name = self.validate_name(name, Some(id))?;
        if let Some(view) = self.views.iter_mut().find(|v| v.id == id) {
            view.name = Some(name);
        }
        Ok(())
    }

    /// Move a view up (`-1`) or down (`1`) the list; false at either end.
    pub fn shift(&mut self, id: u64, by: isize) -> bool {
        let Some(from) = self.views.iter().position(|v| v.id == id) else {
            return false;
        };
        let to = from as isize + by;
        if to < 0 || to as usize >= self.views.len() {
            return false;
        }
        let view = self.views.remove(from);
        self.views.insert(to as usize, view);
        true
    }

    /// Remove a view, returning it and where it was, for an undo.
    pub fn remove(&mut self, id: u64) -> Option<(usize, SavedView)> {
        let at = self.views.iter().position(|v| v.id == id)?;
        let key = TabKey::View(id);
        self.tab_order.retain(|k| k != &key);
        self.hidden_tabs.remove(&key);
        Some((at, self.views.remove(at)))
    }

    /// Put a removed view back where it was.
    pub fn restore(&mut self, at: usize, view: SavedView) {
        if self.get(view.id).is_none() {
            self.views.insert(at.min(self.views.len()), view);
        }
    }

    /// Whether `key` is hidden from the top tab bar.
    pub fn is_tab_hidden(&self, key: &TabKey) -> bool {
        self.hidden_tabs.contains(key)
    }

    fn smart_tabs(smart_ids: &[String]) -> Vec<TabKey> {
        smart_ids.iter().cloned().map(TabKey::Collection).collect()
    }

    /// Show or hide `key` in the top tab bar. Refuses to hide the last
    /// remaining visible tab (keeping at least one tab visible). Returns
    /// `false` if already in that state or blocked by the minimum-one guard.
    pub fn set_tab_hidden(&mut self, key: &TabKey, hidden: bool, smart_ids: &[String]) -> bool {
        self.set_tab_hidden_all(key, hidden, &Self::smart_tabs(smart_ids))
    }

    /// Resolve every tab in the top strip (presets and dynamic collections)
    /// into a deterministic list, preserving saved order, placing new
    /// collections right after `Favorites`, and dropping stale or legacy
    /// saved-view entries.
    pub fn resolved_tabs(&self, smart_ids: &[String]) -> Vec<TabKey> {
        self.resolved_tabs_all(&Self::smart_tabs(smart_ids))
    }

    /// Saved visualization preferences for `key`, if any were customized.
    pub fn prefs_for(&self, key: &TabKey) -> Option<&TabViewPrefs> {
        self.tab_prefs.get(&key.storage_key())
    }

    /// Update the per-tab visualization preferences for `key`, pruning empty
    /// entries so untouched tabs stay omitted from disk.
    pub fn update_prefs(&mut self, key: &TabKey, f: impl FnOnce(&mut TabViewPrefs)) {
        let storage_key = key.storage_key();
        let entry = self.tab_prefs.entry(storage_key.clone()).or_default();
        f(entry);
        if entry.is_empty() {
            self.tab_prefs.remove(&storage_key);
        }
    }

    /// Remember which tab is currently active (or `None` for custom filter
    /// combinations).
    pub fn set_active_tab(&mut self, key: Option<TabKey>) {
        self.active_tab = key;
    }

    /// Whether built-in preset tab `key` is pinned to the sidebar.
    pub fn is_preset_pinned(&self, key: &TabKey) -> bool {
        key.is_preset() && self.pinned_presets.contains(key)
    }

    /// Pin or unpin a built-in preset tab in the sidebar. Returns `true` when
    /// the pinned list changed.
    pub fn set_preset_pinned(&mut self, key: &TabKey, pinned: bool) -> bool {
        if !key.is_preset() {
            return false;
        }
        if pinned {
            if self.pinned_presets.contains(key) {
                return false;
            }
            self.pinned_presets.push(key.clone());
            self.append_sidebar_pin(key);
            true
        } else {
            let before = self.pinned_presets.len();
            self.pinned_presets.retain(|k| k != key);
            let removed_order = self.remove_sidebar_pin(key);
            self.pinned_presets.len() != before || removed_order
        }
    }

    /// Remove and return the saved visualization preferences for `key` (used
    /// when deleting a collection with Undo support).
    pub fn take_tab_prefs(&mut self, key: &TabKey) -> Option<TabViewPrefs> {
        self.tab_prefs.remove(&key.storage_key())
    }

    /// Restore previously removed per-tab visualization preferences for `key`.
    pub fn restore_tab_prefs(&mut self, key: &TabKey, prefs: TabViewPrefs) {
        if !prefs.is_empty() {
            self.tab_prefs.insert(key.storage_key(), prefs);
        }
    }

    /// Tabs currently visible in the top strip, in resolved order. Always
    /// yields at least one tab even if a persisted file hid every entry.
    pub fn visible_tabs(&self, smart_ids: &[String]) -> Vec<TabKey> {
        self.visible_tabs_all(&Self::smart_tabs(smart_ids))
    }

    /// Move `from` to `to`'s slot in the unified tab order.
    pub fn move_tab(&mut self, from: &TabKey, to: &TabKey, smart_ids: &[String]) -> bool {
        self.move_tab_all(from, to, &Self::smart_tabs(smart_ids))
    }

    /// Shift `key` by `by` (`-1` earlier, `+1` later) in the unified tab order.
    pub fn shift_tab(&mut self, key: &TabKey, by: isize, smart_ids: &[String]) -> bool {
        self.shift_tab_all(key, by, &Self::smart_tabs(smart_ids))
    }

    /// Shift `key` across currently visible tabs (`-1` left, `+1` right) so
    /// tab-bar actions move past hidden tabs in a single step.
    pub fn shift_visible_tab(&mut self, key: &TabKey, by: isize, smart_ids: &[String]) -> bool {
        let visible = self.visible_tabs(smart_ids);
        let Some(vis_from) = visible.iter().position(|k| k == key) else {
            return false;
        };
        let vis_to = vis_from as isize + by;
        if vis_to < 0 || vis_to as usize >= visible.len() {
            return false;
        }
        let target = visible[vis_to as usize].clone();
        self.move_tab(key, &target, smart_ids)
    }

    /// Ensure `key` is visible (not hidden) in the tab bar.
    pub fn ensure_tab_visible(&mut self, key: &TabKey) {
        self.hidden_tabs.remove(key);
    }

    /// Drop any saved order, visibility or per-tab visualization state for a
    /// deleted tab.
    pub fn forget_tab(&mut self, key: &TabKey) {
        self.tab_order.retain(|k| k != key);
        self.pinned_sidebar_order.retain(|k| k != key);
        self.hidden_tabs.remove(key);
        self.tab_prefs.remove(&key.storage_key());
        if self.active_tab.as_ref() == Some(key) {
            self.active_tab = None;
        }
    }
}

fn state_file() -> PathBuf {
    Paths::get().state_dir().join("library-views.json")
}

/// The saved views as an observable model, persisted off the UI thread.
pub struct ViewsModel {
    views: SavedViews,
    _save: Option<Task<()>>,
}

impl ViewsModel {
    pub fn views(&self) -> &SavedViews {
        &self.views
    }

    /// Values from the same tab edited by the library's appearance controls.
    pub fn active_look(&self, cx: &App) -> irori_ui::hooks::ActiveLibraryLook {
        let filter = active_filters(cx)
            .map(|filters| filters.read(cx).filter().clone())
            .unwrap_or_else(crate::filter::load);
        let collections = all_collection_tabs(&irori_ui::models(cx).library.read(cx).user);
        self.look_for_filter(&filter, &collections)
    }

    fn look_for_filter(
        &self,
        filter: &ViewFilter,
        collections: &[TabKey],
    ) -> irori_ui::hooks::ActiveLibraryLook {
        // The first tab is inferred from the filter, even before a tab click
        // has persisted active_tab. Use the same resolution as LibraryView.
        let key = crate::chips::active_tab_for_collections(
            filter,
            self.views.active_tab.as_ref(),
            collections,
        );
        let prefs = key.as_ref().and_then(|key| self.views.prefs_for(key));
        irori_ui::hooks::ActiveLibraryLook {
            layout: prefs.and_then(|p| p.layout),
            shape: prefs.and_then(|p| p.cover_shape),
            focus_sidebar_mode: prefs.and_then(|p| p.focus_sidebar_mode),
            list_icons: prefs.and_then(|p| p.list_icons),
            grid_icons: prefs.and_then(|p| p.grid_icons),
        }
    }

    /// Change the views; saves and notifies when something changed.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut SavedViews) -> R, cx: &mut Context<Self>) -> R {
        let before = self.views.clone();
        let out = f(&mut self.views);
        if before != self.views {
            if !cfg!(test) {
                let snapshot = self.views.clone();
                self._save = Some(cx.background_spawn(async move {
                    if let Err(e) = json_store::write(&state_file(), &snapshot) {
                        tracing::warn!("saving library views: {e:#}");
                    }
                }));
            }
            cx.notify();
        }
        out
    }
}

struct ViewsHandle(Entity<ViewsModel>);
impl Global for ViewsHandle {}

/// The saved views, loaded (and the built-in ones added) on first use.
pub fn saved_views(cx: &mut App) -> Entity<ViewsModel> {
    if let Some(handle) = cx.try_global::<ViewsHandle>() {
        return handle.0.clone();
    }
    // A small file, read once like the library's own view criteria.
    let mut views: SavedViews = if cfg!(test) {
        SavedViews::default()
    } else {
        json_store::read_or_default(&state_file())
    };
    let fresh = !views.seeded;
    views.seed();
    let trimmed = views.trim_retired_builtins();
    let model = cx.new(|cx| {
        let mut model = ViewsModel { views, _save: None };
        if (fresh || trimmed) && !cfg!(test) {
            let snapshot = model.views.clone();
            model._save = Some(cx.background_spawn(async move {
                if let Err(e) = json_store::write(&state_file(), &snapshot) {
                    tracing::warn!("saving library views: {e:#}");
                }
            }));
        }
        model
    });
    cx.set_global(ViewsHandle(model.clone()));
    model
}

/// Every view as (id, name), in order, for menus and the palette.
pub fn list(cx: &mut App) -> Vec<(u64, SharedString)> {
    let model = saved_views(cx);
    model
        .read(cx)
        .views()
        .views
        .iter()
        .map(|v| (v.id, v.label()))
        .collect()
}

/// The view the library shows now, if its criteria and layout match one.
pub fn active_view(cx: &mut App) -> Option<u64> {
    let filters = active_filters(cx)?;
    let model = saved_views(cx);
    let filter = filters.read(cx).filter().clone();
    let layout = crate::view::remove::active_library(cx)
        .map(|v| v.read(cx).current_layout())
        .unwrap_or_else(|| crate::library_layout(cx));
    model.read(cx).views().active(&filter, layout).map(|v| v.id)
}

/// Show a saved view in the library, keeping the search text. Also switches
/// the library's layout when the view pins one. Without a library view yet,
/// the criteria and layout are stored for the one about to open.
pub fn apply_view(id: u64, cx: &mut App) {
    let model = saved_views(cx);
    let Some((filter, layout)) = model
        .read(cx)
        .views()
        .get(id)
        .map(|v| (v.filter.clone(), v.layout))
    else {
        return;
    };
    match active_filters(cx) {
        Some(filters) => filters.update(cx, |m, cx| {
            m.update(
                move |f| {
                    *f = ViewFilter {
                        query: std::mem::take(&mut f.query),
                        ..filter
                    }
                },
                cx,
            )
        }),
        None => {
            if let Err(e) = crate::filter::save(&filter) {
                tracing::warn!("saving library view: {e:#}");
            }
        }
    }
    if let Some(layout) = layout {
        match crate::view::remove::active_library(cx) {
            Some(view) => view.update(cx, |v, cx| v.set_layout(layout, cx)),
            None => crate::set_library_layout(layout, cx),
        }
    }
    irori_ui::navigate(irori_ui::Route::Library, cx);
}

mod manual_tabs;
mod sidebar_order;
pub use manual_tabs::all_collection_tabs;

#[cfg(test)]
mod tests;

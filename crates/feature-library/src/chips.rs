//! The library's tab bar helpers: built-in presets (`All`, `Installed`,
//! `Favorites`, `Recently added`) and dynamic collections (smart categories).
//!
//! Active tab matching ignores the search query, sort order, sort direction
//! and grouping (since those are remembered independently per tab in
//! [`crate::views::TabViewPrefs`]). Tab counts use the exact same filtering
//! pipeline as the cover grid and are cached until the library, user data,
//! stores, availability or collections change; `Recently added` shows no count.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_core::{GameId, Runner};
use irori_services::{CategoryIndex, LibrarySnapshot, LibrarySort, StoreFilter, UserData};
use irori_ui::i18n::{t, t_args};

use crate::filter::{
    self, CategoryFilter, Grouping, HiddenMode, InstallFilter, ReleaseWindow, ViewFilter,
};
use crate::views::TabKey;

/// The built-in preset tabs in the library's top strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PresetChip {
    All,
    Installed,
    Favourites,
    Emulated,
    RecentlyAdded,
}

impl PresetChip {
    pub fn id(self) -> &'static str {
        match self {
            PresetChip::All => "chip-all",
            PresetChip::Installed => "chip-installed",
            PresetChip::Favourites => "chip-favourites",
            PresetChip::Emulated => "chip-emulated",
            PresetChip::RecentlyAdded => "chip-recently-added",
        }
    }

    pub fn label(self) -> SharedString {
        t(match self {
            PresetChip::All => "library.chips.all",
            PresetChip::Installed => "library.chips.installed",
            PresetChip::Favourites => "library.chips.favourites",
            PresetChip::Emulated => "library.chips.emulated",
            PresetChip::RecentlyAdded => "library.views.builtin.recently_added",
        })
    }

    pub fn icon(self) -> IconName {
        match self {
            PresetChip::All => IconName::LibraryBig,
            PresetChip::Installed => IconName::HardDrive,
            PresetChip::Favourites => IconName::Star,
            PresetChip::Emulated => IconName::Gamepad2,
            PresetChip::RecentlyAdded => IconName::Clock,
        }
    }

    /// Default criteria when this preset tab is opened for the first time
    /// (before the user customizes its per-tab sort or grouping).
    pub fn filter(self) -> ViewFilter {
        match self {
            PresetChip::All => ViewFilter::default(),
            PresetChip::Installed => ViewFilter {
                install: InstallFilter::Installed,
                ..Default::default()
            },
            PresetChip::Favourites => ViewFilter {
                favourites_only: true,
                ..Default::default()
            },
            PresetChip::Emulated => ViewFilter {
                store: StoreFilter::Store(Runner::Emulation),
                ..Default::default()
            },
            PresetChip::RecentlyAdded => ViewFilter {
                sort: LibrarySort::DateAdded,
                ..Default::default()
            },
        }
    }
}

/// Criteria applied when a dynamic collection tab is clicked (before applying
/// any per-tab saved sort or grouping).
pub fn collection_filter(id: &str) -> ViewFilter {
    let mut filter = ViewFilter::default();
    filter.smart_categories.insert(id.to_owned());
    filter
}

/// Criteria applied when a manual collection tab is clicked.
pub fn manual_collection_filter(name: &str) -> ViewFilter {
    let mut filter = ViewFilter::default();
    filter
        .categories
        .insert(CategoryFilter::Named(name.to_owned()));
    filter
}

/// Strip search text, sort, direction and grouping so active-tab matching
/// compares only the tab's narrowing criteria.
fn narrowing_only(filter: &ViewFilter) -> ViewFilter {
    ViewFilter {
        query: String::new(),
        sort: LibrarySort::default(),
        score_provider: irori_services::ScoreProvider::Default,
        descending: false,
        group: Grouping::None,
        ..filter.clone()
    }
}

/// Return the preset or dynamic collection tab whose narrowing criteria match
/// `filter` (ignoring search text, sort, direction and grouping), or `None`
/// when additional filters from the Filters popover are active.
///
/// Because `All` and `Recently added` both show the un-narrowed library,
/// `current` disambiguates them once the user customizes sort or grouping on
/// either tab.
#[cfg(test)]
pub fn active_tab_for(
    filter: &ViewFilter,
    current: Option<&TabKey>,
    smart_ids: &[String],
) -> Option<TabKey> {
    let tabs: Vec<TabKey> = smart_ids
        .iter()
        .map(|id| TabKey::Collection(id.clone()))
        .collect();
    active_tab_for_collections(filter, current, &tabs)
}

pub fn active_tab_for_collections(
    filter: &ViewFilter,
    current: Option<&TabKey>,
    collections: &[TabKey],
) -> Option<TabKey> {
    let base = narrowing_only(filter);
    if base == narrowing_only(&PresetChip::Installed.filter()) {
        return Some(TabKey::Installed);
    }
    if base == narrowing_only(&PresetChip::Favourites.filter()) {
        return Some(TabKey::Favorites);
    }
    let mut base_no_systems = base.clone();
    base_no_systems.systems.clear();
    if base_no_systems == narrowing_only(&PresetChip::Emulated.filter()) {
        return Some(TabKey::Emulated);
    }
    for tab in collections {
        match tab {
            TabKey::Collection(id) if base == narrowing_only(&collection_filter(id)) => {
                return Some(tab.clone());
            }
            TabKey::ManualCollection(name)
                if base == narrowing_only(&manual_collection_filter(name)) =>
            {
                return Some(tab.clone());
            }
            _ => {}
        }
    }
    if base == ViewFilter::default() {
        if current == Some(&TabKey::RecentlyAdded) {
            return Some(TabKey::RecentlyAdded);
        }
        if current.is_none()
            && filter.sort == LibrarySort::DateAdded
            && !filter.descending
            && filter.group == Grouping::None
        {
            return Some(TabKey::RecentlyAdded);
        }
        return Some(TabKey::All);
    }
    None
}

/// Counts for every counted preset tab and dynamic collection.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ChipCountMap {
    pub presets: [usize; 4],
    pub collections: HashMap<String, usize>,
    pub manual_collections: HashMap<String, usize>,
}

impl ChipCountMap {
    pub fn preset(&self, preset: PresetChip) -> Option<usize> {
        match preset {
            PresetChip::All => Some(self.presets[0]),
            PresetChip::Installed => Some(self.presets[1]),
            PresetChip::Favourites => Some(self.presets[2]),
            PresetChip::Emulated => Some(self.presets[3]),
            PresetChip::RecentlyAdded => None,
        }
    }

    pub fn collection(&self, id: &str) -> usize {
        self.collections.get(id).copied().unwrap_or(0)
    }

    pub fn manual_collection(&self, name: &str) -> usize {
        self.manual_collections.get(name).copied().unwrap_or(0)
    }
}

/// Library state needed to compute and cache tab counts.
pub struct ChipCountInputs<'a> {
    pub smart_ids: &'a [String],
    pub stores: &'a [Runner],
    pub library: &'a LibrarySnapshot,
    pub user: &'a Arc<UserData>,
    pub categories: &'a Arc<CategoryIndex>,
    pub updates: &'a HashSet<GameId>,
    pub missing: &'a HashSet<GameId>,
}

/// Compute counts for all counted presets and dynamic collections using the
/// same filter criteria as the grid, in a single O(N) pass without sorting.
pub fn chip_counts(inputs: &ChipCountInputs<'_>) -> ChipCountMap {
    // Keep `filter::apply_in` referenced for non-test builds without editing `filter.rs`.
    let _ = filter::apply_in;
    let check_emulated = inputs.stores.contains(&Runner::Emulation);
    let (mut all, mut installed, mut favourites, mut emulated) = (0usize, 0usize, 0usize, 0usize);
    let mut smart_entries: Vec<(&str, bool, usize)> = inputs
        .smart_ids
        .iter()
        .map(|id| {
            (
                id.as_str(),
                inputs.user.smart_categories.contains_key(id),
                0,
            )
        })
        .collect();
    let mut manual_entries: Vec<_> = inputs
        .user
        .categories
        .iter()
        .map(|(name, set)| (name.as_str(), set, 0usize))
        .collect();

    let mut key_buf = String::with_capacity(64);
    let mut copy_key_buf = String::new();
    let write_key = |buf: &mut String, id: &GameId| {
        buf.clear();
        buf.push_str(id.runner.id());
        buf.push(':');
        buf.push_str(&id.app_name);
    };
    for g in &inputs.library.games {
        let id = g.id();
        write_key(&mut key_buf, &id);
        let hidden = inputs.user.hidden.contains(key_buf.as_str());
        if check_emulated {
            if g.runner() == Runner::Emulation {
                emulated += usize::from(!hidden);
            } else if let Some(copy) = inputs.library.copy_on(&id, Runner::Emulation) {
                write_key(&mut copy_key_buf, &copy.id());
                emulated += usize::from(!inputs.user.hidden.contains(copy_key_buf.as_str()));
            }
        }
        if hidden {
            continue;
        }
        all += 1;
        installed += usize::from(g.is_installed);
        favourites += usize::from(inputs.user.favourites.contains(key_buf.as_str()));
        for (smart_id, exists, count) in &mut smart_entries {
            if !*exists || inputs.categories.contains(smart_id, &id) {
                *count += 1;
            }
        }
        for (_, set, count) in &mut manual_entries {
            if set.contains(key_buf.as_str()) {
                *count += 1;
            }
        }
    }

    ChipCountMap {
        presets: [all, installed, favourites, emulated],
        collections: smart_entries
            .into_iter()
            .map(|(id, _, n)| (id.to_owned(), n))
            .collect(),
        manual_collections: manual_entries
            .into_iter()
            .map(|(name, _, n)| (name.to_owned(), n))
            .collect(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheKey {
    revision: u64,
    user: usize,
    categories: usize,
    stores: Vec<Runner>,
    updates: HashSet<GameId>,
    missing: HashSet<GameId>,
    smart_ids: Vec<String>,
}

impl CacheKey {
    fn matches_base(
        &self,
        revision: u64,
        user: &Arc<UserData>,
        categories: &Arc<CategoryIndex>,
        stores: &[Runner],
        updates: &HashSet<GameId>,
        missing: &HashSet<GameId>,
    ) -> bool {
        self.revision == revision
            && self.user == Arc::as_ptr(user) as usize
            && self.categories == Arc::as_ptr(categories) as usize
            && self.stores.as_slice() == stores
            && self.updates == *updates
            && self.missing == *missing
    }

    fn matches(&self, inputs: &ChipCountInputs<'_>) -> bool {
        self.matches_base(
            inputs.library.revision,
            inputs.user,
            inputs.categories,
            inputs.stores,
            inputs.updates,
            inputs.missing,
        ) && self.smart_ids.as_slice() == inputs.smart_ids
    }
}

/// [`chip_counts`] cached by library revision, user data, categories, stores,
/// availability, updates and collections.
#[derive(Default)]
pub struct ChipCountCache {
    key: Option<CacheKey>,
    counts: Arc<ChipCountMap>,
    computes: usize,
}

impl ChipCountCache {
    /// Return the cached counts without allocating when the snapshot, `Arc`
    /// identities, stores, updates, and missing sets are unchanged (assuming
    /// `smart_ids` is derived purely from `user`).
    pub(crate) fn get_if_fresh(
        &self,
        revision: u64,
        user: &Arc<UserData>,
        categories: &Arc<CategoryIndex>,
        stores: &[Runner],
        updates: &HashSet<GameId>,
        missing: &HashSet<GameId>,
    ) -> Option<Arc<ChipCountMap>> {
        self.key
            .as_ref()
            .filter(|k| k.matches_base(revision, user, categories, stores, updates, missing))
            .map(|_| Arc::clone(&self.counts))
    }

    pub fn get_arc(&mut self, inputs: &ChipCountInputs<'_>) -> Arc<ChipCountMap> {
        if !self.key.as_ref().is_some_and(|k| k.matches(inputs)) {
            self.counts = Arc::new(chip_counts(inputs));
            self.key = Some(CacheKey {
                revision: inputs.library.revision,
                user: Arc::as_ptr(inputs.user) as usize,
                categories: Arc::as_ptr(inputs.categories) as usize,
                stores: inputs.stores.to_vec(),
                updates: inputs.updates.clone(),
                missing: inputs.missing.clone(),
                smart_ids: inputs.smart_ids.to_vec(),
            });
            self.computes += 1;
        }
        Arc::clone(&self.counts)
    }

    #[cfg(test)]
    pub fn get(&mut self, inputs: &ChipCountInputs<'_>) -> &ChipCountMap {
        let _ = self.get_arc(inputs);
        &self.counts
    }

    #[cfg(test)]
    pub fn computes(&self) -> usize {
        self.computes
    }
}

/// Criterion represented by one removable inline filter chip in the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterChipKind {
    Store,
    Account,
    Platform,
    Install,
    Favourites,
    Hidden,
    Offline,
    HideThirdParty,
    Updates,
    HideUnavailable,
    HasAchievements,
    AchievementStatuses,
    Released,
    ReleaseYears,
    Systems,
    ExoCollections,
    Statuses,
    MaxAge,
    Modes,
    Controller,
    Genres,
    Tags,
    Developers,
    Publishers,
    Categories,
    ExcludedCategories,
}

impl FilterChipKind {
    pub fn id(self) -> &'static str {
        match self {
            FilterChipKind::Store => "store",
            FilterChipKind::Account => "account",
            FilterChipKind::Platform => "platform",
            FilterChipKind::Install => "install",
            FilterChipKind::Favourites => "favourites",
            FilterChipKind::Hidden => "hidden",
            FilterChipKind::Offline => "offline",
            FilterChipKind::HideThirdParty => "hide-third-party",
            FilterChipKind::Updates => "updates",
            FilterChipKind::HideUnavailable => "hide-unavailable",
            FilterChipKind::HasAchievements => "has-achievements",
            FilterChipKind::AchievementStatuses => "achievement-statuses",
            FilterChipKind::Released => "released",
            FilterChipKind::ReleaseYears => "release-years",
            FilterChipKind::Systems => "systems",
            FilterChipKind::ExoCollections => "exo-collections",
            FilterChipKind::Statuses => "statuses",
            FilterChipKind::MaxAge => "max-age",
            FilterChipKind::Modes => "modes",
            FilterChipKind::Controller => "controller",
            FilterChipKind::Genres => "genres",
            FilterChipKind::Tags => "tags",
            FilterChipKind::Developers => "developers",
            FilterChipKind::Publishers => "publishers",
            FilterChipKind::Categories => "categories",
            FilterChipKind::ExcludedCategories => "excluded-categories",
        }
    }
}

/// One removable inline filter chip displayed next to the Filters button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterChip {
    pub kind: FilterChipKind,
    pub label: String,
}

/// Active filter criteria that should surface as inline removable chips.
///
/// When `active_tab` already communicates the sole implicit criterion (for
/// example `Installed`, `Favorites`, or a single dynamic collection), that
/// criterion is omitted so the toolbar never duplicates the selected tab.
pub fn active_filter_chips(
    filter: &ViewFilter,
    active_tab: Option<&TabKey>,
    user: &UserData,
) -> Vec<FilterChip> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<FilterChip>, kind: FilterChipKind, label: String| {
        out.push(FilterChip { kind, label });
    };

    let selected_stores = filter.selected_stores();
    let tab_is_emulated = active_tab == Some(&TabKey::Emulated)
        && selected_stores.len() == 1
        && selected_stores.contains(&Runner::Emulation);
    if !selected_stores.is_empty() && !tab_is_emulated {
        let sep = t("library.filter.list_separator");
        let label = selected_stores
            .iter()
            .map(|r| r.store_name())
            .collect::<Vec<_>>()
            .join(&sep);
        push(&mut out, FilterChipKind::Store, label);
    }
    if let Some(account) = &filter.account {
        push(
            &mut out,
            FilterChipKind::Account,
            account.runner.store_name().to_string(),
        );
    }
    if let Some(p) = filter.platform {
        push(
            &mut out,
            FilterChipKind::Platform,
            filter::platform_label(p),
        );
    }

    let tab_is_installed =
        active_tab == Some(&TabKey::Installed) && filter.install == InstallFilter::Installed;
    if !tab_is_installed {
        match filter.install {
            InstallFilter::Any => {}
            InstallFilter::Installed => push(
                &mut out,
                FilterChipKind::Install,
                t("library.filter.describe.installed").to_string(),
            ),
            InstallFilter::NotInstalled => push(
                &mut out,
                FilterChipKind::Install,
                t("library.filter.describe.not_installed").to_string(),
            ),
        }
    }

    if filter.favourites_only && active_tab != Some(&TabKey::Favorites) {
        push(
            &mut out,
            FilterChipKind::Favourites,
            t("library.filter.describe.favourites").to_string(),
        );
    }
    match filter.hidden {
        HiddenMode::Hide => {}
        HiddenMode::Show => push(
            &mut out,
            FilterChipKind::Hidden,
            t("library.filter.describe.hidden_shown").to_string(),
        ),
        HiddenMode::Only => push(
            &mut out,
            FilterChipKind::Hidden,
            t("library.filter.describe.hidden_only").to_string(),
        ),
    }
    if filter.offline_only {
        push(
            &mut out,
            FilterChipKind::Offline,
            t("library.filter.describe.offline").to_string(),
        );
    }
    if filter.hide_third_party {
        push(
            &mut out,
            FilterChipKind::HideThirdParty,
            t("library.filter.describe.no_third_party").to_string(),
        );
    }
    if filter.updates_only {
        push(
            &mut out,
            FilterChipKind::Updates,
            t("library.filter.describe.updates").to_string(),
        );
    }
    if filter.hide_unavailable {
        push(
            &mut out,
            FilterChipKind::HideUnavailable,
            t("library.filter.describe.missing_hidden").to_string(),
        );
    }
    if filter.has_achievements_only {
        push(
            &mut out,
            FilterChipKind::HasAchievements,
            t("library.filters.has_achievements").to_string(),
        );
    }
    if !filter.achievement_statuses.is_empty() {
        let sep = t("library.filter.list_separator");
        let names: Vec<String> = filter
            .achievement_statuses
            .iter()
            .map(|s| filter::achievement_status_label(*s).to_string())
            .collect();
        push(
            &mut out,
            FilterChipKind::AchievementStatuses,
            names.join(&sep),
        );
    }
    if filter.released != ReleaseWindow::Any {
        let when = filter.released.label();
        push(
            &mut out,
            FilterChipKind::Released,
            t_args("library.filter.describe.released", &[("when", &when)]).to_string(),
        );
    }
    let sep = t("library.filter.list_separator");
    if !filter.release_years.is_empty() {
        let years: Vec<String> = filter
            .release_years
            .iter()
            .rev()
            .map(ToString::to_string)
            .collect();
        push(&mut out, FilterChipKind::ReleaseYears, years.join(&sep));
    }
    if !filter.systems.is_empty() && !tab_is_emulated {
        let names: Vec<&str> = filter
            .systems
            .iter()
            .map(|id| irori_engines::systems::get(id).map_or(id.as_str(), |s| s.short.as_str()))
            .collect();
        push(&mut out, FilterChipKind::Systems, names.join(&sep));
    }
    if !filter.exo_collections.is_empty() {
        let names: Vec<&str> = filter.exo_collections.iter().map(String::as_str).collect();
        push(&mut out, FilterChipKind::ExoCollections, names.join(&sep));
    }
    if !filter.statuses.is_empty() {
        let names: Vec<String> = filter
            .statuses
            .iter()
            .map(|s| irori_ui::play_status::label(*s).to_string())
            .collect();
        push(&mut out, FilterChipKind::Statuses, names.join(&sep));
    }
    if let Some(age) = filter.max_age {
        let key = if filter.include_unrated {
            "library.filter.describe.max_age_unrated"
        } else {
            "library.filter.describe.max_age"
        };
        push(
            &mut out,
            FilterChipKind::MaxAge,
            t_args(key, &[("age", &age.to_string())]).to_string(),
        );
    }
    if !filter.modes.is_empty() {
        let names: Vec<String> = filter
            .modes
            .iter()
            .map(|m| irori_ui::game_mode::label(*m).to_string())
            .collect();
        push(&mut out, FilterChipKind::Modes, names.join(&sep));
    }
    if let Some(level) = filter.controller {
        push(
            &mut out,
            FilterChipKind::Controller,
            filter::controller_label(level).to_string(),
        );
    }
    if !filter.genres.is_empty() {
        let names: Vec<&str> = filter.genres.iter().map(String::as_str).collect();
        push(&mut out, FilterChipKind::Genres, names.join(&sep));
    }
    if !filter.tags.is_empty() {
        let names: Vec<&str> = filter.tags.iter().map(String::as_str).collect();
        push(&mut out, FilterChipKind::Tags, names.join(&sep));
    }
    if !filter.developers.is_empty() {
        let names: Vec<&str> = filter.developers.iter().map(String::as_str).collect();
        push(
            &mut out,
            FilterChipKind::Developers,
            t_args(
                "library.filter.describe.developers",
                &[("names", &names.join(&sep))],
            )
            .to_string(),
        );
    }
    if !filter.publishers.is_empty() {
        let names: Vec<&str> = filter.publishers.iter().map(String::as_str).collect();
        push(
            &mut out,
            FilterChipKind::Publishers,
            t_args(
                "library.filter.describe.publishers",
                &[("names", &names.join(&sep))],
            )
            .to_string(),
        );
    }

    let tab_is_this_collection = matches!(
        active_tab,
        Some(TabKey::Collection(id))
            if filter.categories.is_empty()
                && filter.smart_categories.len() == 1
                && filter.smart_categories.contains(id)
    ) || matches!(
        active_tab,
        Some(TabKey::ManualCollection(name))
            if filter.smart_categories.is_empty()
                && filter.categories.len() == 1
                && filter.categories.contains(&CategoryFilter::Named(name.clone()))
    );
    if !tab_is_this_collection {
        let heading = filter.category_heading(user);
        match filter.category_names(user).len() {
            0 => {}
            1 => push(
                &mut out,
                FilterChipKind::Categories,
                t_args("library.filter.describe.category", &[("name", &heading)]).to_string(),
            ),
            _ => push(
                &mut out,
                FilterChipKind::Categories,
                t_args("library.filter.describe.categories", &[("names", &heading)]).to_string(),
            ),
        }
    }

    let left_out = filter.excluded_names(user);
    if !left_out.is_empty() {
        push(
            &mut out,
            FilterChipKind::ExcludedCategories,
            t_args(
                "library.filter.describe.not_in_categories",
                &[("names", &left_out.join(&sep))],
            )
            .to_string(),
        );
    }

    out
}

/// Clear the single filter criterion represented by `kind` without disturbing
/// other active criteria, search text, sorting, or grouping.
pub fn remove_filter_chip(filter: &mut ViewFilter, kind: FilterChipKind) {
    match kind {
        FilterChipKind::Store => filter.clear_stores(),
        FilterChipKind::Account => filter.account = None,
        FilterChipKind::Platform => filter.platform = None,
        FilterChipKind::Install => filter.install = InstallFilter::Any,
        FilterChipKind::Favourites => filter.favourites_only = false,
        FilterChipKind::Hidden => filter.hidden = HiddenMode::Hide,
        FilterChipKind::Offline => filter.offline_only = false,
        FilterChipKind::HideThirdParty => filter.hide_third_party = false,
        FilterChipKind::Updates => filter.updates_only = false,
        FilterChipKind::HideUnavailable => filter.hide_unavailable = false,
        FilterChipKind::HasAchievements => filter.has_achievements_only = false,
        FilterChipKind::AchievementStatuses => filter.achievement_statuses.clear(),
        FilterChipKind::Released => filter.released = ReleaseWindow::Any,
        FilterChipKind::ReleaseYears => filter.release_years.clear(),
        FilterChipKind::Systems => filter.systems.clear(),
        FilterChipKind::ExoCollections => filter.exo_collections.clear(),
        FilterChipKind::Statuses => filter.statuses.clear(),
        FilterChipKind::MaxAge => {
            filter.max_age = None;
            filter.include_unrated = false;
        }
        FilterChipKind::Modes => filter.modes.clear(),
        FilterChipKind::Controller => filter.controller = None,
        FilterChipKind::Genres => filter.genres.clear(),
        FilterChipKind::Tags => filter.tags.clear(),
        FilterChipKind::Developers => filter.developers.clear(),
        FilterChipKind::Publishers => filter.publishers.clear(),
        FilterChipKind::Categories => {
            filter.categories.clear();
            filter.smart_categories.clear();
        }
        FilterChipKind::ExcludedCategories => {
            filter.excluded_categories.clear();
            filter.excluded_smart_categories.clear();
        }
    }
}

#[cfg(test)]
#[path = "chips_tests.rs"]
mod tests;

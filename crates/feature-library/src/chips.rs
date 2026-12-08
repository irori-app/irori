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

use crate::filter::{self, Grouping, HiddenMode, InstallFilter, ReleaseWindow, ViewFilter};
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
pub fn active_tab_for(
    filter: &ViewFilter,
    current: Option<&TabKey>,
    smart_ids: &[String],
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
    if let Some(id) = smart_ids
        .iter()
        .find(|id| base == narrowing_only(&collection_filter(id)))
    {
        return Some(TabKey::Collection(id.clone()));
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
/// same filter criteria as the grid.
pub fn chip_counts(inputs: &ChipCountInputs<'_>) -> ChipCountMap {
    let count = |f: &ViewFilter| {
        filter::apply_in(
            f,
            inputs.stores,
            inputs.library,
            inputs.user,
            inputs.categories,
            inputs.updates,
            inputs.missing,
        )
        .len()
    };
    let emulated_count = if inputs.stores.contains(&Runner::Emulation) {
        count(&PresetChip::Emulated.filter())
    } else {
        0
    };
    let presets = [
        count(&PresetChip::All.filter()),
        count(&PresetChip::Installed.filter()),
        count(&PresetChip::Favourites.filter()),
        emulated_count,
    ];
    let mut collection_counts = HashMap::new();
    for id in inputs.smart_ids {
        collection_counts.insert(id.clone(), count(&collection_filter(id)));
    }
    ChipCountMap {
        presets,
        collections: collection_counts,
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

/// [`chip_counts`] cached by library revision, user data, categories, stores,
/// availability, updates and collections.
#[derive(Default)]
pub struct ChipCountCache {
    key: Option<CacheKey>,
    counts: ChipCountMap,
    computes: usize,
}

impl ChipCountCache {
    pub fn get(&mut self, inputs: &ChipCountInputs<'_>) -> &ChipCountMap {
        let key = CacheKey {
            revision: inputs.library.revision,
            user: Arc::as_ptr(inputs.user) as usize,
            categories: Arc::as_ptr(inputs.categories) as usize,
            stores: inputs.stores.to_vec(),
            updates: inputs.updates.clone(),
            missing: inputs.missing.clone(),
            smart_ids: inputs.smart_ids.to_vec(),
        };
        if self.key.as_ref() != Some(&key) {
            self.counts = chip_counts(inputs);
            self.key = Some(key);
            self.computes += 1;
        }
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
    Released,
    ReleaseYears,
    Systems,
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
            FilterChipKind::Released => "released",
            FilterChipKind::ReleaseYears => "release-years",
            FilterChipKind::Systems => "systems",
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

    let tab_is_emulated = active_tab == Some(&TabKey::Emulated)
        && filter.store == StoreFilter::Store(Runner::Emulation);
    if let StoreFilter::Store(r) = filter.store
        && !tab_is_emulated
    {
        push(&mut out, FilterChipKind::Store, r.store_name().to_string());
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
        FilterChipKind::Store => {
            filter.store = StoreFilter::All;
            filter.account = None;
        }
        FilterChipKind::Account => filter.account = None,
        FilterChipKind::Platform => filter.platform = None,
        FilterChipKind::Install => filter.install = InstallFilter::Any,
        FilterChipKind::Favourites => filter.favourites_only = false,
        FilterChipKind::Hidden => filter.hidden = HiddenMode::Hide,
        FilterChipKind::Offline => filter.offline_only = false,
        FilterChipKind::HideThirdParty => filter.hide_third_party = false,
        FilterChipKind::Updates => filter.updates_only = false,
        FilterChipKind::HideUnavailable => filter.hide_unavailable = false,
        FilterChipKind::Released => filter.released = ReleaseWindow::Any,
        FilterChipKind::ReleaseYears => filter.release_years.clear(),
        FilterChipKind::Systems => filter.systems.clear(),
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
mod tests {
    use super::*;
    use crate::filter::tests::game;
    use irori_services::StoreFilter;

    #[test]
    fn active_tab_matches_presets_and_collections_across_sort_and_group() {
        let smart = vec!["s-souls".to_string()];

        assert_eq!(
            active_tab_for(&ViewFilter::default(), None, &smart),
            Some(TabKey::All)
        );
        // Customizing sort/group/query inside All keeps All active.
        assert_eq!(
            active_tab_for(
                &ViewFilter {
                    query: "hades".into(),
                    sort: LibrarySort::Score,
                    descending: true,
                    group: Grouping::Status,
                    ..Default::default()
                },
                Some(&TabKey::All),
                &smart
            ),
            Some(TabKey::All)
        );
        // Customizing sort/group inside RecentlyAdded keeps RecentlyAdded active.
        assert_eq!(
            active_tab_for(
                &ViewFilter {
                    sort: LibrarySort::Playtime,
                    group: Grouping::Genre,
                    ..Default::default()
                },
                Some(&TabKey::RecentlyAdded),
                &smart
            ),
            Some(TabKey::RecentlyAdded)
        );
        // Cold start on default DateAdded resolves to RecentlyAdded.
        assert_eq!(
            active_tab_for(&PresetChip::RecentlyAdded.filter(), None, &smart),
            Some(TabKey::RecentlyAdded)
        );
        assert_eq!(
            active_tab_for(
                &ViewFilter {
                    query: "hades".into(),
                    install: InstallFilter::Installed,
                    sort: LibrarySort::LastPlayed,
                    ..Default::default()
                },
                Some(&TabKey::Installed),
                &smart
            ),
            Some(TabKey::Installed)
        );
        assert_eq!(
            active_tab_for(
                &ViewFilter {
                    favourites_only: true,
                    group: Grouping::Store,
                    ..Default::default()
                },
                None,
                &smart
            ),
            Some(TabKey::Favorites)
        );
        assert_eq!(
            active_tab_for(
                &ViewFilter {
                    sort: LibrarySort::Score,
                    descending: true,
                    ..collection_filter("s-souls")
                },
                Some(&TabKey::Collection("s-souls".into())),
                &smart
            ),
            Some(TabKey::Collection("s-souls".into()))
        );
        // Extra narrowing filters from the Filters popover leave no tab active.
        assert_eq!(
            active_tab_for(
                &ViewFilter {
                    store: StoreFilter::Store(Runner::Gog),
                    ..Default::default()
                },
                Some(&TabKey::All),
                &smart
            ),
            None
        );
        assert_eq!(
            active_tab_for(
                &ViewFilter {
                    install: InstallFilter::Installed,
                    favourites_only: true,
                    ..Default::default()
                },
                Some(&TabKey::Installed),
                &smart
            ),
            None
        );
    }

    #[test]
    fn chip_counts_match_grid_and_cache_by_revision() {
        let games = vec![
            game(Runner::Gog, "1", "Witcher", true),
            game(Runner::Legendary, "a", "Hades", true),
            game(Runner::Legendary, "b", "Celeste", false),
            game(Runner::Steam, "s", "Hidden Game", true),
        ];
        let snapshot = crate::filter::tests::snapshot(games);
        let mut user = UserData::default();
        user.favourites.insert("legendary:a".into());
        user.hidden.insert("steam:s".into());
        let user = Arc::new(user);
        let categories = Arc::new(CategoryIndex::default());
        let stores = vec![Runner::Gog, Runner::Legendary, Runner::Steam];
        let updates = HashSet::new();
        let missing = HashSet::new();

        let mut cache = ChipCountCache::default();
        let smart_ids = Vec::new();
        let inputs = ChipCountInputs {
            smart_ids: &smart_ids,
            stores: &stores,
            library: &snapshot,
            user: &user,
            categories: &categories,
            updates: &updates,
            missing: &missing,
        };
        let counts = cache.get(&inputs);
        assert_eq!(counts.preset(PresetChip::All), Some(3));
        assert_eq!(counts.preset(PresetChip::Installed), Some(2));
        assert_eq!(counts.preset(PresetChip::Favourites), Some(1));
        assert_eq!(counts.preset(PresetChip::RecentlyAdded), None);
        assert_eq!(cache.computes(), 1);

        // Same inputs hit cache.
        let _ = cache.get(&inputs);
        assert_eq!(cache.computes(), 1);

        // New library revision invalidates cache.
        let mut next =
            crate::filter::tests::snapshot(vec![game(Runner::Gog, "1", "Witcher", true)]);
        next.revision = 2;
        let next_inputs = ChipCountInputs {
            library: &next,
            ..inputs
        };
        let counts = cache.get(&next_inputs);
        assert_eq!(counts.preset(PresetChip::All), Some(1));
        assert_eq!(cache.computes(), 2);
    }

    #[test]
    fn active_filter_chips_omit_active_tab_criterion_and_remove_individually() {
        crate::i18n::register();
        let user = UserData::default();

        // Installed tab alone produces no redundant filter chip.
        let installed = PresetChip::Installed.filter();
        assert!(active_filter_chips(&installed, Some(&TabKey::Installed), &user).is_empty());

        // Adding a store criterion drops active_tab and surfaces both chips;
        // removing the store chip restores Installed cleanly.
        let mut combined = installed.clone();
        combined.store = StoreFilter::Store(Runner::Steam);
        let chips = active_filter_chips(&combined, None, &user);
        assert_eq!(chips.len(), 2);
        assert_eq!(chips[0].kind, FilterChipKind::Store);
        assert_eq!(chips[1].kind, FilterChipKind::Install);

        remove_filter_chip(&mut combined, FilterChipKind::Store);
        assert_eq!(combined, installed);
        assert!(active_filter_chips(&combined, Some(&TabKey::Installed), &user).is_empty());
    }
}

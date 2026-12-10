//! Finding a filter value by name in the Filters popover: every system,
//! play status, genre and store tag the library has, each
//! with how many shown games carry it. Typing in the popover's search field
//! lists the values whose names hold the text; picking one ticks it as its
//! own section would.
//!
//! The values and counts are worked out once per library revision and user
//! data ([`ValueCache`]), never per keystroke; a search
//! only folds and compares names.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use irori_core::{ControllerSupport, GameMode, InstallPlatform, Runner};
use irori_services::search::tag_key;
use irori_services::{EffectiveStatus, LibrarySnapshot, LibrarySort, UserData};
use irori_ui::i18n::t;

use crate::filter::{Grouping, HiddenMode, InstallFilter, ViewFilter, genre_key};
use crate::view::sort::{ALL_GROUPS, ALL_SORTS};

/// Most values a search lists; more ask for a longer text.
pub const MAX_SHOWN: usize = 40;

/// Which section of the popover a value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    Install,
    Platform,
    Store,
    System,
    Status,
    GameMode,
    Controller,
    Genre,
    Tag,
    More,
    Hidden,
    Sort,
    Group,
}

impl Section {
    /// Whether results in this section represent game counts (shown next to the
    /// section label) rather than static toggles or sort/group choices.
    pub fn shows_count(self) -> bool {
        matches!(
            self,
            Section::Store | Section::System | Section::Status | Section::Genre | Section::Tag
        )
    }

    pub fn is_organize(self) -> bool {
        matches!(self, Section::Sort | Section::Group)
    }

    pub fn label(self) -> gpui_kit::SharedString {
        match self {
            Section::Install => t("library.filters.section.install"),
            Section::Platform => t("library.filters.section.platform"),
            Section::Store => t("library.filters.section.store"),
            Section::System => t("library.filters.section.system"),
            Section::Status => t("library.filters.section.play_status"),
            Section::GameMode => t("library.filters.section.game_mode"),
            Section::Controller => t("library.filters.section.controller"),
            Section::Genre => t("library.filters.section.genre"),
            Section::Tag => t("library.filters.section.steam_tags"),
            Section::More => t("library.filters.section.more_filters"),
            Section::Hidden => t("library.filters.section.hidden"),
            Section::Sort => t("library.sort.section.sort_by"),
            Section::Group => t("library.toolbar.group_by"),
        }
    }
}

/// Boolean quick filters from the `More filters` section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickToggle {
    Favourites,
    Updates,
    Offline,
    HideUnavailable,
    HideThirdParty,
}

/// One value a filter (or Sort & Group option) can pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Install(InstallFilter),
    Platform(InstallPlatform),
    Store(Runner),
    /// A systems catalog id.
    System(String),
    Status(EffectiveStatus),
    GameMode(GameMode),
    Controller(ControllerSupport),
    /// A genre by its [`genre_key`], with the name the library shows.
    Genre {
        key: String,
        name: String,
    },
    /// A store tag by its [`tag_key`], with the name the library shows.
    Tag {
        key: String,
        name: String,
    },
    Quick(QuickToggle),
    Hidden(HiddenMode),
    Sort(LibrarySort),
    Group(Grouping),
}

impl Value {
    pub fn section(&self) -> Section {
        match self {
            Value::Install(_) => Section::Install,
            Value::Platform(_) => Section::Platform,
            Value::Store(_) => Section::Store,
            Value::System(_) => Section::System,
            Value::Status(_) => Section::Status,
            Value::GameMode(_) => Section::GameMode,
            Value::Controller(_) => Section::Controller,
            Value::Genre { .. } => Section::Genre,
            Value::Tag { .. } => Section::Tag,
            Value::Quick(_) => Section::More,
            Value::Hidden(_) => Section::Hidden,
            Value::Sort(_) => Section::Sort,
            Value::Group(_) => Section::Group,
        }
    }

    /// Whether `filter` has this value picked.
    pub fn is_picked(&self, filter: &ViewFilter) -> bool {
        match self {
            Value::Install(mode) => filter.install == *mode,
            Value::Platform(p) => filter.platform == Some(*p),
            Value::Store(r) => filter.selected_stores().contains(r),
            Value::System(s) => filter.systems.contains(s),
            Value::Status(s) => filter.statuses.contains(s),
            Value::GameMode(m) => filter.modes.contains(m),
            Value::Controller(c) => filter.controller == Some(*c),
            Value::Genre { key, .. } => filter.genres.iter().any(|g| genre_key(g) == *key),
            Value::Tag { key, .. } => filter.tags.iter().any(|t| tag_key(t) == *key),
            Value::Quick(QuickToggle::Favourites) => filter.favourites_only,
            Value::Quick(QuickToggle::Updates) => filter.updates_only,
            Value::Quick(QuickToggle::Offline) => filter.offline_only,
            Value::Quick(QuickToggle::HideUnavailable) => filter.hide_unavailable,
            Value::Quick(QuickToggle::HideThirdParty) => filter.hide_third_party,
            Value::Hidden(mode) => filter.hidden == *mode,
            Value::Sort(s) => filter.sort == *s,
            Value::Group(g) => filter.group == *g,
        }
    }

    /// Pick the value in `filter`, or take it out when it is picked.
    pub fn toggle(&self, filter: &mut ViewFilter) {
        match self {
            Value::Install(mode) => {
                filter.install = if filter.install == *mode {
                    InstallFilter::Any
                } else {
                    *mode
                };
            }
            Value::Platform(p) => {
                filter.platform = if filter.platform == Some(*p) {
                    None
                } else {
                    Some(*p)
                };
            }
            Value::Store(r) => filter.toggle_store(*r),
            Value::System(s) => {
                if !filter.systems.remove(s) {
                    filter.systems.insert(s.clone());
                }
            }
            Value::Status(s) => {
                if !filter.statuses.remove(s) {
                    filter.statuses.insert(*s);
                }
            }
            Value::GameMode(m) => {
                if !filter.modes.remove(m) {
                    filter.modes.insert(*m);
                }
            }
            Value::Controller(c) => {
                filter.controller = if filter.controller == Some(*c) {
                    None
                } else {
                    Some(*c)
                };
            }
            Value::Genre { key, name } => {
                let before = filter.genres.len();
                filter.genres.retain(|g| genre_key(g) != *key);
                if filter.genres.len() == before {
                    filter.genres.insert(name.clone());
                }
            }
            Value::Tag { key, name } => {
                let before = filter.tags.len();
                filter.tags.retain(|t| tag_key(t) != *key);
                if filter.tags.len() == before {
                    filter.tags.insert(name.clone());
                }
            }
            Value::Quick(QuickToggle::Favourites) => {
                filter.favourites_only = !filter.favourites_only;
            }
            Value::Quick(QuickToggle::Updates) => {
                filter.updates_only = !filter.updates_only;
            }
            Value::Quick(QuickToggle::Offline) => {
                filter.offline_only = !filter.offline_only;
            }
            Value::Quick(QuickToggle::HideUnavailable) => {
                filter.hide_unavailable = !filter.hide_unavailable;
            }
            Value::Quick(QuickToggle::HideThirdParty) => {
                filter.hide_third_party = !filter.hide_third_party;
            }
            Value::Hidden(mode) => filter.hidden = *mode,
            Value::Sort(s) => {
                if filter.sort != *s {
                    filter.sort = *s;
                    filter.descending = false;
                }
            }
            Value::Group(g) => {
                filter.group = if filter.group == *g {
                    Grouping::None
                } else {
                    *g
                };
            }
        }
    }
}

/// A value with its name and how many shown games carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub value: Value,
    pub label: String,
    pub count: usize,
    /// The label folded for comparing ([`fold`]).
    folded: String,
}

impl Candidate {
    pub fn new(value: Value, label: impl Into<String>, count: usize) -> Self {
        let label = label.into();
        Self {
            folded: fold(&label),
            value,
            label,
            count,
        }
    }
}

/// How names and searches compare: letters and digits only, lower case.
pub fn fold(text: &str) -> String {
    tag_key(text)
}

/// How each value of the library is named in the interface.
pub struct Labels<'a> {
    pub system: &'a dyn Fn(&str) -> String,
    pub status: &'a dyn Fn(EffectiveStatus) -> String,
}

/// Every value the library's shown games (hidden ones aside) carry, with
/// their counts.
pub fn candidates(
    library: &LibrarySnapshot,
    user: &UserData,
    labels: &Labels<'_>,
) -> Vec<Candidate> {
    let mut systems: BTreeMap<String, usize> = BTreeMap::new();
    let mut statuses: BTreeMap<EffectiveStatus, usize> = BTreeMap::new();
    // key → (first name seen, count)
    let mut genres: HashMap<String, (String, usize)> = HashMap::new();
    let mut tags: HashMap<String, (String, usize)> = HashMap::new();
    for g in library.games.iter() {
        let key = g.id().key();
        if user.hidden.contains(&key) {
            continue;
        }
        if let Some(s) = &g.system {
            *systems.entry(s.clone()).or_default() += 1;
        }
        *statuses.entry(user.effective_status(&key)).or_default() += 1;
        count_names(&mut genres, &g.genres, genre_key);
        count_names(&mut tags, library.store_tags(g), tag_key);
    }
    let mut out: Vec<Candidate> =
        Vec::with_capacity(systems.len() + statuses.len() + genres.len() + tags.len());
    out.extend(
        systems
            .into_iter()
            .map(|(s, n)| Candidate::new(Value::System(s.clone()), (labels.system)(&s), n)),
    );
    out.extend(
        statuses
            .into_iter()
            .map(|(s, n)| Candidate::new(Value::Status(s), (labels.status)(s), n)),
    );
    out.extend(genres.into_iter().map(|(key, (name, n))| {
        Candidate::new(
            Value::Genre {
                key,
                name: name.clone(),
            },
            name,
            n,
        )
    }));
    out.extend(tags.into_iter().map(|(key, (name, n))| {
        Candidate::new(
            Value::Tag {
                key,
                name: name.clone(),
            },
            name,
            n,
        )
    }));
    out
}

/// Count each of a game's names once by `key`.
fn count_names<S: AsRef<str>>(
    counts: &mut HashMap<String, (String, usize)>,
    names: &[S],
    key: impl Fn(&str) -> String,
) {
    let mut seen: Vec<String> = Vec::with_capacity(names.len());
    for name in names {
        let name = name.as_ref();
        let k = key(name);
        if k.is_empty() || seen.contains(&k) {
            continue;
        }
        counts
            .entry(k.clone())
            .or_insert_with(|| (name.trim().to_owned(), 0))
            .1 += 1;
        seen.push(k);
    }
}

/// Full candidate list for the unified Filters & Sort popover: dynamic library
/// metadata (`candidates`) plus every static Play status (even with 0 games, so
/// searching "Beaten" always works), static filters (Install state, Platform,
/// Store, More filters, Hidden, Game modes, Controller), and all Sort & Group
/// options.
pub fn panel_candidates(
    library: &LibrarySnapshot,
    user: &UserData,
    labels: &Labels<'_>,
    has_updates: bool,
    has_missing: bool,
    has_browser: bool,
) -> Vec<Candidate> {
    let mut out = candidates(library, user, labels);
    let present_statuses: HashSet<EffectiveStatus> = out
        .iter()
        .filter_map(|c| match c.value {
            Value::Status(s) => Some(s),
            _ => None,
        })
        .collect();
    for status in EffectiveStatus::ALL {
        if !present_statuses.contains(&status) {
            out.push(Candidate::new(
                Value::Status(status),
                (labels.status)(status),
                0,
            ));
        }
    }

    // Stores present in the library with their game counts.
    let mut stores: BTreeMap<Runner, usize> = BTreeMap::new();
    let mut modes: HashSet<GameMode> = HashSet::new();
    let mut has_controller = false;
    for g in library.games.iter() {
        if user.hidden.contains(&g.id().key()) {
            continue;
        }
        *stores.entry(g.runner()).or_default() += 1;
        modes.extend(g.game_modes.iter().copied());
        if g.controller_support.is_some() {
            has_controller = true;
        }
    }
    for (runner, count) in stores {
        out.push(Candidate::new(
            Value::Store(runner),
            runner.store_name(),
            count,
        ));
    }
    for mode in [
        GameMode::Single,
        GameMode::Coop,
        GameMode::Local,
        GameMode::Online,
        GameMode::Mmo,
    ] {
        if modes.contains(&mode) {
            out.push(Candidate::new(
                Value::GameMode(mode),
                irori_ui::game_mode::label(mode).to_string(),
                0,
            ));
        }
    }
    if has_controller {
        for (ctrl, key) in [
            (ControllerSupport::Full, "library.controller.full"),
            (ControllerSupport::Partial, "library.controller.any"),
        ] {
            out.push(Candidate::new(
                Value::Controller(ctrl),
                t(key).to_string(),
                0,
            ));
        }
    }

    // Install state.
    out.push(Candidate::new(
        Value::Install(InstallFilter::Installed),
        t("library.filters.install.installed").to_string(),
        0,
    ));
    out.push(Candidate::new(
        Value::Install(InstallFilter::NotInstalled),
        t("library.filters.install.not_installed").to_string(),
        0,
    ));

    // Platforms.
    for platform in [
        InstallPlatform::Windows,
        InstallPlatform::Linux,
        InstallPlatform::Mac,
    ] {
        out.push(Candidate::new(
            Value::Platform(platform),
            platform.label().to_string(),
            0,
        ));
    }
    if has_browser {
        out.push(Candidate::new(
            Value::Platform(InstallPlatform::Browser),
            t("library.platform.browser").to_string(),
            0,
        ));
    }

    // More filters.
    out.push(Candidate::new(
        Value::Quick(QuickToggle::Favourites),
        t("library.filters.favourites").to_string(),
        0,
    ));
    if has_updates {
        out.push(Candidate::new(
            Value::Quick(QuickToggle::Updates),
            t("library.filters.updates").to_string(),
            0,
        ));
    }
    out.push(Candidate::new(
        Value::Quick(QuickToggle::Offline),
        t("library.filters.offline").to_string(),
        0,
    ));
    if has_missing {
        out.push(Candidate::new(
            Value::Quick(QuickToggle::HideUnavailable),
            t("library.filters.hide_missing").to_string(),
            0,
        ));
    }
    out.push(Candidate::new(
        Value::Quick(QuickToggle::HideThirdParty),
        t("library.filters.hide_third_party").to_string(),
        0,
    ));

    // Hidden games.
    for (mode, key) in [
        (HiddenMode::Hide, "library.filters.hidden.hide"),
        (HiddenMode::Show, "library.filters.hidden.show"),
        (HiddenMode::Only, "library.filters.hidden.only"),
    ] {
        out.push(Candidate::new(Value::Hidden(mode), t(key).to_string(), 0));
    }

    // Sort & Group options.
    for sort in ALL_SORTS {
        out.push(Candidate::new(
            Value::Sort(sort),
            crate::i18n::sort_label(sort),
            0,
        ));
    }
    for group in ALL_GROUPS {
        out.push(Candidate::new(Value::Group(group), group.label(), 0));
    }

    out
}

/// The candidates whose names hold `query`, best first: names that start
/// with it, then the rest; within each, the commonest first, then by name.
/// An empty query finds nothing.
#[cfg(test)]
pub fn find<'a>(candidates: &'a [Candidate], query: &str) -> Vec<&'a Candidate> {
    find_for_tab(candidates, query, false)
}

/// Tab-aware variant of [`find`]: when `prefer_organize` is true (`Sort & Group`
/// tab is active), `Sort` and `Group` matches rank ahead of filter matches;
/// otherwise filter matches rank ahead of `Sort` and `Group`.
pub fn find_for_tab<'a>(
    candidates: &'a [Candidate],
    query: &str,
    prefer_organize: bool,
) -> Vec<&'a Candidate> {
    let q = fold(query);
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(bool, bool, &Candidate)> = candidates
        .iter()
        .filter_map(|c| {
            let at = c.folded.find(&q)?;
            let secondary_group = c.value.section().is_organize() != prefer_organize;
            Some((secondary_group, at != 0, c))
        })
        .collect();
    irori_core::util::sort_by(&mut hits, |(a_tab, a_inner, a), (b_tab, b_inner, b)| {
        a_tab
            .cmp(b_tab)
            .then(a_inner.cmp(b_inner))
            .then(b.count.cmp(&a.count))
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
            .then(a.value.section().cmp(&b.value.section()))
    });
    hits.into_iter().map(|(_, _, c)| c).collect()
}

/// What a [`ValueCache`] was worked out from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheKey {
    revision: u64,
    user: usize,
    language: String,
}

/// The candidates of one set of inputs, worked out again only when one of
/// them changed.
#[derive(Default)]
pub struct ValueCache {
    key: Option<CacheKey>,
    candidates: Arc<[Candidate]>,
}

impl ValueCache {
    /// The candidates for these inputs. `language` tells the interface
    /// language apart (names are translated).
    pub fn get(
        &mut self,
        library: &LibrarySnapshot,
        user: &Arc<UserData>,
        language: String,
        make: impl FnOnce() -> Vec<Candidate>,
    ) -> Arc<[Candidate]> {
        let key = CacheKey {
            revision: library.revision,
            user: Arc::as_ptr(user) as usize,
            language,
        };
        if self.key.as_ref() != Some(&key) {
            self.candidates = make().into();
            self.key = Some(key);
        }
        self.candidates.clone()
    }

    /// The candidates last worked out, if any.
    #[cfg(test)]
    pub fn cached(&self) -> Option<Arc<[Candidate]>> {
        self.key.as_ref().map(|_| self.candidates.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use irori_core::{GameInfo, GameMode, Runner};

    use super::*;

    fn game(app: &str, genres: &[&str], tags: &[&str], modes: &[GameMode]) -> Arc<GameInfo> {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Steam),
                app_name: app.into(),
                title: app.into(),
                genres: genres.iter().map(|s| s.to_string()).collect(),
                store_tags: tags.iter().map(|s| Arc::from(*s)).collect(),
                game_modes: modes.to_vec(),
                developer: Some("Valve".into()),
                publisher: Some("Devolver".into()),
                ..Default::default()
            }
            .finalize(),
        )
    }

    fn sample() -> (LibrarySnapshot, UserData) {
        let games = vec![
            game(
                "1",
                &["Role-playing", "Action"],
                &["RPG", "Open World", "Action-RPG"],
                &[GameMode::Single],
            ),
            game("2", &["role-playing "], &["Roguelike"], &[GameMode::Coop]),
            game("3", &["Puzzle"], &["Rogue-like"], &[GameMode::Coop]),
            game("4", &["Puzzle"], &[], &[]),
        ];
        let lib = LibrarySnapshot::new(
            1,
            irori_services::copies::Grouped {
                entries: games,
                ..Default::default()
            },
            HashMap::new(),
        );
        let mut user = UserData::default();
        user.hidden.insert("steam:4".into());
        (lib, user)
    }

    fn all(lib: &LibrarySnapshot, user: &UserData) -> Vec<Candidate> {
        let labels = Labels {
            system: &|s| s.to_uppercase(),
            status: &|s| format!("{s:?}"),
        };
        candidates(lib, user, &labels)
    }

    #[test]
    fn finds_values_of_every_section_with_counts() {
        let (lib, user) = sample();
        let values = all(&lib, &user);
        let found = find(&values, "rogue");
        let names: Vec<(&str, usize)> = found.iter().map(|c| (c.label.as_str(), c.count)).collect();
        // One tag for both spellings, counted per game.
        assert_eq!(names, [("Roguelike", 2)]);
        // Genres are compared like the genre filter; hidden games don't count.
        let rpg = find(&values, "role play");
        assert_eq!(rpg.len(), 1);
        assert_eq!((rpg[0].label.as_str(), rpg[0].count), ("Role-playing", 2));
        assert!(find(&values, "puzzle").iter().all(|c| c.count == 1));
        // Names that start with the text come before those that hold it.
        let rpg_tags = find(&values, "rpg");
        assert_eq!(rpg_tags[0].label, "RPG");
        assert_eq!(rpg_tags[1].label, "Action-RPG");
        // Removed popover sections (game modes, developers, publishers) stay out.
        assert!(find(&values, "coop").is_empty());
        assert!(find(&values, "valve").is_empty());
        assert!(find(&values, "devolver").is_empty());
        assert!(find(&values, "  ").is_empty());
        assert!(find(&values, "zzz").is_empty());
    }

    #[test]
    fn picking_a_value_ticks_it_as_its_section_does() {
        let (lib, user) = sample();
        let values = all(&lib, &user);
        let mut filter = ViewFilter::default();
        for c in find(&values, "rogue") {
            assert!(!c.value.is_picked(&filter));
            c.value.toggle(&mut filter);
            assert!(c.value.is_picked(&filter));
        }
        assert_eq!(filter.tags.len(), 1);
        let genre = find(&values, "role")[0].value.clone();
        genre.toggle(&mut filter);
        assert!(genre.is_picked(&filter));
        genre.toggle(&mut filter);
        assert!(filter.genres.is_empty());
        let status = Value::Status(EffectiveStatus::NotPlayed);
        status.toggle(&mut filter);
        assert!(status.is_picked(&filter));
        status.toggle(&mut filter);
        assert!(filter.statuses.is_empty());
        let sys = Value::System("snes".into());
        sys.toggle(&mut filter);
        assert!(sys.is_picked(&filter));
        sys.toggle(&mut filter);
        assert!(filter.systems.is_empty());
    }

    #[test]
    fn values_are_worked_out_once_per_input() {
        let (lib, user) = sample();
        let user = Arc::new(user);
        let mut cache = ValueCache::default();
        let mut made = 0;
        for _ in 0..3 {
            cache.get(&lib, &user, "en".into(), || {
                made += 1;
                Vec::new()
            });
        }
        cache.get(&lib, &user, "de".into(), || {
            made += 1;
            Vec::new()
        });
        assert_eq!(made, 2);
    }

    #[test]
    fn panel_candidates_find_zero_count_statuses_static_filters_and_sort_group() {
        crate::i18n::register();
        let (lib, user) = sample();
        let sys = |id: &str| id.to_uppercase();
        let status = |s: EffectiveStatus| irori_ui::play_status::label(s).to_string();
        let labels = Labels {
            system: &sys,
            status: &status,
        };
        let all = panel_candidates(&lib, &user, &labels, false, false, false);

        // Even with 0 beaten games, searching "beaten" finds EffectiveStatus::Beaten.
        let beaten = find_for_tab(&all, "beaten", false);
        assert!(
            beaten
                .iter()
                .any(|c| c.value == Value::Status(EffectiveStatus::Beaten)),
            "expected Beaten status in {beaten:?}"
        );

        // Static filters (Install state, Platform, More filters) are searchable.
        assert!(
            find_for_tab(&all, "installed", false)
                .iter()
                .any(|c| c.value == Value::Install(InstallFilter::Installed))
        );
        assert!(
            find_for_tab(&all, "windows", false)
                .iter()
                .any(|c| c.value == Value::Platform(InstallPlatform::Windows))
        );

        // Sort & Group options are searchable and ranked first on the Organize tab.
        let org = find_for_tab(&all, "playtime", true);
        assert!(
            org.first().is_some_and(|c| c.value.section().is_organize()),
            "expected Sort/Group match first on Organize tab: {org:?}"
        );
        assert!(
            org.iter()
                .any(|c| c.value == Value::Sort(LibrarySort::Playtime))
        );
        assert!(
            org.iter()
                .any(|c| c.value == Value::Group(Grouping::Playtime))
        );

        // Toggling Sort and Group updates ViewFilter cleanly.
        let mut filter = ViewFilter::default();
        Value::Sort(LibrarySort::Playtime).toggle(&mut filter);
        assert_eq!(filter.sort, LibrarySort::Playtime);
        Value::Group(Grouping::Store).toggle(&mut filter);
        assert_eq!(filter.group, Grouping::Store);
        Value::Group(Grouping::Store).toggle(&mut filter);
        assert_eq!(filter.group, Grouping::None);
    }
}

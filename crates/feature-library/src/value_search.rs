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
    CncDdraw,
}

/// One value a filter (or Sort & Group option) can pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Install(InstallFilter),
    Platform(InstallPlatform),
    Store(Runner),
    /// A systems catalog id.
    System(String),
    /// A local eXo collection id (`"eXoDOS"`, `"eXoWin9x"`, etc.).
    ExoCollection(String),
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
            Value::System(_) | Value::ExoCollection(_) => Section::System,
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
            Value::ExoCollection(c) => filter
                .exo_collections
                .iter()
                .any(|x| x.eq_ignore_ascii_case(c)),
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
            Value::Quick(QuickToggle::CncDdraw) => filter.cnc_ddraw_only,
            Value::Hidden(mode) => filter.hidden == *mode,
            Value::Sort(s) => filter.sort == *s,
            Value::Group(g) => filter.group == *g,
        }
    }

    /// Pick the value in `filter`, or take it out when it is picked.
    pub fn toggle(&self, filter: &mut ViewFilter) {
        fn toggle_set<T: Ord>(set: &mut std::collections::BTreeSet<T>, val: T) {
            if !set.remove(&val) {
                set.insert(val);
            }
        }
        fn toggle_keyed(
            set: &mut std::collections::BTreeSet<String>,
            matches: impl Fn(&str) -> bool,
            insert: &str,
        ) {
            let before = set.len();
            set.retain(|x| !matches(x));
            if set.len() == before {
                set.insert(insert.to_owned());
            }
        }
        match self {
            Value::Install(mode) => {
                filter.install = if filter.install == *mode {
                    InstallFilter::Any
                } else {
                    *mode
                };
            }
            Value::Platform(p) => {
                filter.platform = (filter.platform != Some(*p)).then_some(*p);
            }
            Value::Store(r) => filter.toggle_store(r.clone()),
            Value::System(s) => toggle_set(&mut filter.systems, s.clone()),
            Value::ExoCollection(c) => {
                toggle_keyed(
                    &mut filter.exo_collections,
                    |x| x.eq_ignore_ascii_case(c),
                    c,
                );
            }
            Value::Status(s) => toggle_set(&mut filter.statuses, *s),
            Value::GameMode(m) => toggle_set(&mut filter.modes, *m),
            Value::Controller(c) => {
                filter.controller = (filter.controller != Some(*c)).then_some(*c);
            }
            Value::Genre { key, name } => {
                toggle_keyed(&mut filter.genres, |g| genre_key(g) == *key, name);
            }
            Value::Tag { key, name } => {
                toggle_keyed(&mut filter.tags, |t| tag_key(t) == *key, name);
            }
            Value::Quick(QuickToggle::Favourites) => {
                filter.favourites_only = !filter.favourites_only
            }
            Value::Quick(QuickToggle::Updates) => filter.updates_only = !filter.updates_only,
            Value::Quick(QuickToggle::Offline) => filter.offline_only = !filter.offline_only,
            Value::Quick(QuickToggle::HideUnavailable) => {
                filter.hide_unavailable = !filter.hide_unavailable;
            }
            Value::Quick(QuickToggle::HideThirdParty) => {
                filter.hide_third_party = !filter.hide_third_party;
            }
            Value::Quick(QuickToggle::CncDdraw) => {
                filter.cnc_ddraw_only = !filter.cnc_ddraw_only;
            }
            Value::Hidden(mode) => filter.hidden = *mode,
            Value::Sort(s) if filter.sort != *s => {
                filter.sort = *s;
                filter.descending = false;
            }
            Value::Sort(_) => {}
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
    let mut exo_collections: BTreeMap<String, usize> = BTreeMap::new();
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
        if let Some(exo) = &g.exo_collection {
            *exo_collections.entry(exo.clone()).or_default() += 1;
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
        exo_collections
            .into_iter()
            .map(|(c, n)| Candidate::new(Value::ExoCollection(c.clone()), c, n)),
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
    let mut cnc_ddraw_count = 0usize;
    for g in library.games.iter() {
        if user.hidden.contains(&g.id().key()) {
            continue;
        }
        *stores.entry(g.runner()).or_default() += 1;
        modes.extend(g.game_modes.iter().copied());
        if g.controller_support.is_some() {
            has_controller = true;
        }
        if library.entry_supports_cnc_ddraw(g) {
            cnc_ddraw_count += 1;
        }
    }
    for (runner, count) in stores {
        out.push(Candidate::new(
            Value::Store(runner.clone()),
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

    // Static i18n-labelled options: install state, browser platform, quick toggles, hidden modes.
    let static_opts = [
        (
            true,
            Value::Install(InstallFilter::Installed),
            "library.filters.install.installed",
        ),
        (
            true,
            Value::Install(InstallFilter::NotInstalled),
            "library.filters.install.not_installed",
        ),
        (
            has_browser,
            Value::Platform(InstallPlatform::Browser),
            "library.platform.browser",
        ),
        (
            true,
            Value::Quick(QuickToggle::Favourites),
            "library.filters.favourites",
        ),
        (
            has_updates,
            Value::Quick(QuickToggle::Updates),
            "library.filters.updates",
        ),
        (
            true,
            Value::Quick(QuickToggle::Offline),
            "library.filters.offline",
        ),
        (
            has_missing,
            Value::Quick(QuickToggle::HideUnavailable),
            "library.filters.hide_missing",
        ),
        (
            true,
            Value::Quick(QuickToggle::HideThirdParty),
            "library.filters.hide_third_party",
        ),
        (
            cnc_ddraw_count > 0,
            Value::Quick(QuickToggle::CncDdraw),
            "library.filters.cnc_ddraw",
        ),
        (
            true,
            Value::Hidden(HiddenMode::Hide),
            "library.filters.hidden.hide",
        ),
        (
            true,
            Value::Hidden(HiddenMode::Show),
            "library.filters.hidden.show",
        ),
        (
            true,
            Value::Hidden(HiddenMode::Only),
            "library.filters.hidden.only",
        ),
    ];
    for (include, value, key) in static_opts {
        if include {
            out.push(Candidate::new(value, t(key).to_string(), 0));
        }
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
#[path = "value_search_tests.rs"]
mod tests;

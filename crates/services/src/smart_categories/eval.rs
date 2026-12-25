//! Which games each category holds, worked out once per library revision,
//! user data change and HowLongToBeat change ([`CategoryIndex`]), never per
//! frame.
//!
//! Answers are three-valued ([`Truth`]): a rule this version can't read is
//! *unknown*, leaving it out keeps it unknown, and a game whose answer is
//! unknown isn't shown, so a category this version can't fully read shows
//! no games rather than a guess. A rule this version reads still decides
//! where it can: an "any" with a known match matches.
//!
//! An entry of several copies (one game on several stores) is in a category
//! when any of its copies is.
//!
//! Besides the library and the user data, answers read [`Inputs`]:
//! HowLongToBeat times, the play history's counts and the waiting updates,
//! each of which tells its changes apart ([`IndexKey`]).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use chrono::{NaiveDate, TimeZone};
use irori_core::{GameId, GameInfo, GameMode, Runner};

use super::{
    AchievementStatus, CategoryRef, Match, Rule, SmartCategory,
    is_retroachievements_supported_system,
};
use crate::achievements::AchievementIndex;
use crate::play_status::EffectiveStatus;
use crate::search::{ParsedQuery, Query, tag_key};
use crate::sessions::SessionStats;
use crate::{LibrarySnapshot, UserData};

/// A three-valued answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Truth {
    Yes,
    No,
    /// The answer depends on something this version can't read.
    Unknown,
}

impl Truth {
    fn from_bool(b: bool) -> Self {
        if b { Truth::Yes } else { Truth::No }
    }

    /// The opposite; unknown stays unknown.
    #[allow(clippy::should_implement_trait, reason = "Kleene not, not ! on bools")]
    pub(crate) fn not(self) -> Self {
        match self {
            Truth::Yes => Truth::No,
            Truth::No => Truth::Yes,
            Truth::Unknown => Truth::Unknown,
        }
    }

    /// Both: a known "no" decides, else an unknown leaves it unknown.
    pub(crate) fn and(self, other: Truth) -> Self {
        match (self, other) {
            (Truth::No, _) | (_, Truth::No) => Truth::No,
            (Truth::Unknown, _) | (_, Truth::Unknown) => Truth::Unknown,
            _ => Truth::Yes,
        }
    }

    /// Either: a known "yes" decides, else an unknown leaves it unknown.
    pub(crate) fn or(self, other: Truth) -> Self {
        match (self, other) {
            (Truth::Yes, _) | (_, Truth::Yes) => Truth::Yes,
            (Truth::Unknown, _) | (_, Truth::Unknown) => Truth::Unknown,
            _ => Truth::No,
        }
    }
}

/// HowLongToBeat main-story hours per game key, as far as they are known
/// (learned when a game's page looked them up). `revision` changes with
/// every change, so cached answers know when to look again.
#[derive(Debug, Clone, Default)]
pub struct HltbTimes {
    pub revision: u64,
    pub hours: Arc<HashMap<String, u32>>,
}

/// What answers read besides the library and the user data.
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    pub hltb: HltbTimes,
    /// How often and how long games were played ([`crate::sessions::stats`]).
    pub plays: Arc<SessionStats>,
    /// Games with an update waiting; a new `Arc` per change.
    pub updates: Arc<HashSet<GameId>>,
    /// Per-game achievement progress index; a new `Arc` per change.
    pub achievements: Arc<AchievementIndex>,
    /// Per-game Wine/Proton prefix identifiers (managed id and/or canonical path).
    pub game_prefixes: Arc<HashMap<GameId, Vec<String>>>,
}

/// How many local calendar days before `today` the time `stamp` was:
/// RFC 3339 times count by their day in `tz` (a game played at 23:30 local
/// time was played that day, whatever the UTC date), plain `YYYY-MM-DD`
/// dates as written.
pub(crate) fn days_ago<Tz: TimeZone>(stamp: &str, today: NaiveDate, tz: &Tz) -> Option<i64> {
    let day = match chrono::DateTime::parse_from_rfc3339(stamp) {
        Ok(at) => at.with_timezone(tz).date_naive(),
        Err(_) => NaiveDate::parse_from_str(stamp.get(..10)?, "%Y-%m-%d").ok()?,
    };
    Some((today - day).num_days())
}

/// What an index was worked out from; an index is current while these are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndexKey {
    /// The library snapshot's revision.
    pub revision: u64,
    /// The user data's identity (a new `Arc` is published per change).
    pub user: usize,
    /// [`HltbTimes::revision`].
    pub hltb: u64,
    /// Local today, for "last played" rules.
    pub today: Option<NaiveDate>,
    /// [`SessionStats::revision`].
    pub plays: u64,
    /// The waiting updates' identity.
    pub updates: usize,
    /// The achievement index's identity.
    pub achievements: usize,
    /// The prefix map's identity.
    pub prefixes: usize,
}

impl IndexKey {
    pub fn new(library: &LibrarySnapshot, user: &Arc<UserData>, inputs: &Inputs) -> Self {
        Self {
            revision: library.revision,
            user: Arc::as_ptr(user) as usize,
            hltb: inputs.hltb.revision,
            today: Some(chrono::Local::now().date_naive()),
            plays: inputs.plays.revision,
            updates: Arc::as_ptr(&inputs.updates) as *const () as usize,
            achievements: Arc::as_ptr(&inputs.achievements) as *const () as usize,
            prefixes: Arc::as_ptr(&inputs.game_prefixes) as *const () as usize,
        }
    }
}

/// The games of every category, and how many each shows.
#[derive(Debug, Clone, Default)]
pub struct CategoryIndex {
    pub key: IndexKey,
    /// Every copy of the entries in each smart category, by id.
    smart: HashMap<String, HashSet<GameId>>,
    /// Shown (not hidden) entries per category of either kind.
    counts: HashMap<CategoryRef, usize>,
    /// Smart categories with a part this version can't read.
    unreadable: BTreeSet<String>,
}

impl CategoryIndex {
    /// Work out every category of `user` over `library` as of `key`
    /// (whose `today` is read once for the whole pass).
    pub fn build<Tz: TimeZone>(
        key: IndexKey,
        library: &LibrarySnapshot,
        user: &UserData,
        inputs: &Inputs,
        tz: &Tz,
    ) -> Self {
        let today = key
            .today
            .unwrap_or_else(|| chrono::Local::now().date_naive());
        let facts = Facts::new(library, user, inputs, today, tz);
        let mut smart = HashMap::new();
        let (mut counts, mut unreadable, mut s) =
            (HashMap::new(), BTreeSet::new(), Scratch::default());
        for (id, cat) in &user.smart_categories {
            if !cat.is_readable() {
                unreadable.insert(id.clone());
            }
            let (members, shown) = Compiled::new(cat, user).members(&facts, &mut s);
            smart.insert(id.clone(), members);
            counts.insert(CategoryRef::Smart(id.clone()), shown);
        }
        let has_hidden = !user.hidden.is_empty();
        for (name, games) in &user.categories {
            let shown = if games.is_empty() {
                0
            } else {
                library
                    .games
                    .iter()
                    .filter(|g| {
                        !(has_hidden && user.hidden.contains(s.key_of(g)))
                            && with_copies(library, g, |cs| {
                                cs.iter().any(|c| games.contains(s.key_of(c)))
                            })
                    })
                    .count()
            };
            counts.insert(CategoryRef::Manual(name.clone()), shown);
        }
        Self {
            key,
            smart,
            counts,
            unreadable,
        }
    }

    /// Whether `game` (any copy of an entry) is in smart category `id`.
    pub fn contains(&self, id: &str, game: &GameId) -> bool {
        self.smart.get(id).is_some_and(|s| s.contains(game))
    }

    /// How many games a category shows (hidden ones aside).
    pub fn count(&self, category: &CategoryRef) -> usize {
        self.counts.get(category).copied().unwrap_or(0)
    }

    /// Whether this version reads every part of smart category `id`.
    pub fn is_readable(&self, id: &str) -> bool {
        !self.unreadable.contains(id)
    }
}

/// How many entries `category` would show (hidden ones aside), for an editor's preview.
pub fn count_matches<Tz: TimeZone>(
    category: &SmartCategory,
    library: &LibrarySnapshot,
    user: &UserData,
    inputs: &Inputs,
    today: NaiveDate,
    tz: &Tz,
) -> usize {
    let facts = Facts::new(library, user, inputs, today, tz);
    Compiled::new(category, user)
        .members(&facts, &mut Scratch::default())
        .1
}

/// Whether `id` (or any combined copy of its entry) matches `category`'s
/// dynamic rules alone, ignoring manual `included_games` and `excluded_games`.
pub fn matches_rules_only<Tz: TimeZone>(
    category: &SmartCategory,
    library: &LibrarySnapshot,
    user: &UserData,
    inputs: &Inputs,
    id: &GameId,
    today: NaiveDate,
    tz: &Tz,
) -> bool {
    let Some((ix, entry)) =
        library.games.iter().enumerate().find(|(_, g)| {
            g.id() == *id || library.copies_of(&g.id()).iter().any(|copy| copy == id)
        })
    else {
        return false;
    };
    let facts = Facts::new(library, user, inputs, today, tz);
    let compiled = Compiled::new(category, user);
    let mut s = Scratch::default();
    with_copies(library, entry, |cs| {
        cs.iter()
            .any(|c| compiled.test_rules(&facts, c, ix, &mut s) == Truth::Yes)
    })
}

/// Every library entry matching `category`'s dynamic rules alone, ignoring
/// manual `included_games` and `excluded_games`.
///
/// Each returned [`GameId`] is the primary [`GameInfo::id`] of a matching
/// entry in `library.games`.
pub fn rule_matches<Tz: TimeZone>(
    category: &SmartCategory,
    library: &LibrarySnapshot,
    user: &UserData,
    inputs: &Inputs,
    today: NaiveDate,
    tz: &Tz,
) -> HashSet<GameId> {
    if category.rules.is_empty() && category.manual_only {
        return HashSet::new();
    }
    let facts = Facts::new(library, user, inputs, today, tz);
    let compiled = Compiled::new(category, user);
    let mut s = Scratch::default();
    let mut matched = HashSet::new();
    for (ix, entry) in library.games.iter().enumerate() {
        if with_copies(library, entry, |cs| {
            cs.iter()
                .any(|c| compiled.test_rules(&facts, c, ix, &mut s) == Truth::Yes)
        }) {
            matched.insert(entry.id());
        }
    }
    matched
}

#[derive(Default)]
struct Scratch {
    key: String,
    tag: String,
}

impl Scratch {
    fn key_of(&mut self, game: &GameInfo) -> &str {
        self.key.clear();
        self.key.push_str(game.runner().id());
        self.key.push(':');
        self.key.push_str(&game.app_name);
        &self.key
    }

    fn matches_norm(&mut self, raw: &str, alnum_only: bool, wanted: &HashSet<String>) -> bool {
        self.tag.clear();
        let src = if alnum_only { raw } else { raw.trim() };
        self.tag.extend(
            src.chars()
                .filter(|c| !alnum_only || c.is_alphanumeric())
                .flat_map(char::to_lowercase),
        );
        wanted.contains(&self.tag)
    }
}

fn with_copies<'a, R>(
    library: &'a LibrarySnapshot,
    entry: &'a Arc<GameInfo>,
    f: impl FnOnce(&[&'a Arc<GameInfo>]) -> R,
) -> R {
    if library.has_copy_groups() {
        let ids = library.copies_of(&entry.id());
        if !ids.is_empty() {
            let list: Vec<_> = ids.iter().filter_map(|id| library.get(id)).collect();
            return f(&list);
        }
    }
    f(&[entry])
}

/// What answers depend on.
struct Facts<'a, Tz: TimeZone> {
    library: &'a LibrarySnapshot,
    user: &'a UserData,
    inputs: &'a Inputs,
    today: NaiveDate,
    tz: &'a Tz,
}

impl<'a, Tz: TimeZone> Facts<'a, Tz> {
    fn new(
        library: &'a LibrarySnapshot,
        user: &'a UserData,
        inputs: &'a Inputs,
        today: NaiveDate,
        tz: &'a Tz,
    ) -> Self {
        Self {
            library,
            user,
            inputs,
            today,
            tz,
        }
    }
    /// Days since `stamp` within `min..=max` days ago; an unreadable or
    /// missing time doesn't match.
    fn days_within(&self, stamp: Option<&str>, min: Option<u32>, max: Option<u32>) -> bool {
        stamp
            .and_then(|at| days_ago(at, self.today, self.tz))
            .is_some_and(|days| within(days, min.map(i64::from), max.map(i64::from)))
    }
}

const GIB: u64 = 1 << 30;

/// The year a release date names ("2017-03-03", "2017").
fn release_year(library: &LibrarySnapshot, game: &GameInfo) -> Option<i32> {
    library.release_date(game)?.trim().get(..4)?.parse().ok()
}

/// Whether `company` holds any of the `wanted` keys ([`tag_key`]).
fn company_matches(company: Option<&str>, wanted: &[String]) -> bool {
    company.is_some_and(|c| {
        let key = tag_key(c);
        wanted.iter().any(|w| key.contains(w.as_str()))
    })
}

/// A rule made ready to test many games.
enum Test<'a> {
    Unknown,
    Store(&'a BTreeSet<Runner>),
    Tags(HashSet<String>),
    Mode(&'a BTreeSet<GameMode>),
    Status(&'a BTreeSet<EffectiveStatus>),
    Age(u8, bool),
    Installed(bool),
    Controller(bool),
    Playtime(Option<u64>, Option<u64>),
    LastPlayed(Option<u32>, Option<u32>),
    Hltb(Option<u32>, Option<u32>),
    System(&'a BTreeSet<String>),
    ExoCollection(&'a BTreeSet<String>),
    Category(Vec<&'a BTreeSet<String>>),
    Query(Box<(ParsedQuery, Option<Query>)>),
    Favourite,
    Genre(HashSet<String>),
    DateAdded(Option<u32>, Option<u32>),
    ReleaseYear(Option<i32>, Option<i32>),
    Rating(Option<u8>, Option<u8>),
    Score(Option<u8>, Option<u8>),
    Size(Option<u32>, Option<u32>),
    Update,
    Offline,
    TimesPlayed(Option<u32>, Option<u32>),
    AverageSession(Option<u64>, Option<u64>),
    FirstPlayed(Option<u32>, Option<u32>),
    HltbProgress(Option<u32>, Option<u32>),
    Hidden,
    Notes,
    Developer(Vec<String>),
    Publisher(Vec<String>),
    Copies,
    HasAchievements,
    AchievementStatus(&'a BTreeSet<AchievementStatus>),
    RetroAchievementsSupported,
    Prefix(&'a str),
}

fn company_keys(names: &[String]) -> Vec<String> {
    names
        .iter()
        .map(|n| tag_key(n))
        .filter(|k| !k.is_empty())
        .collect()
}

fn within<T: PartialOrd>(value: T, min: Option<T>, max: Option<T>) -> bool {
    min.is_none_or(|m| value >= m) && max.is_none_or(|m| value <= m)
}

impl<'a> Test<'a> {
    fn new(rule: Option<&'a Rule>, user: &'a UserData) -> Self {
        let Some(rule) = rule else {
            return Test::Unknown;
        };
        match rule {
            Rule::Store { stores } => Test::Store(stores),
            Rule::Tags { tags } => Test::Tags(tags.iter().map(|t| tag_key(t)).collect()),
            Rule::Mode { modes } => Test::Mode(modes),
            Rule::Status { statuses } => Test::Status(statuses),
            Rule::AgeRating {
                max_age: a,
                include_unrated: u,
            } => Test::Age(*a, *u),
            Rule::Installed { installed } => Test::Installed(*installed),
            Rule::Controller { full } => Test::Controller(*full),
            Rule::Playtime {
                min_minutes: a,
                max_minutes: b,
            } => Test::Playtime(*a, *b),
            Rule::LastPlayed { min_days, max_days } => Test::LastPlayed(*min_days, *max_days),
            Rule::Hltb {
                min_hours: a,
                max_hours: b,
            } => Test::Hltb(*a, *b),
            Rule::System { systems } => Test::System(systems),
            Rule::ExoCollection { collections } => Test::ExoCollection(collections),
            Rule::Category { names } => Test::Category(
                names
                    .iter()
                    .filter_map(|n| user.categories.get(n))
                    .collect(),
            ),
            Rule::Query { query } => {
                let parsed = ParsedQuery::new(query);
                let text = Query::new(&parsed.text);
                Test::Query(Box::new((parsed, text)))
            }
            Rule::Favourite {} => Test::Favourite,
            Rule::Genre { genres } => {
                Test::Genre(genres.iter().map(|g| g.trim().to_lowercase()).collect())
            }
            Rule::DateAdded { min_days, max_days } => Test::DateAdded(*min_days, *max_days),
            Rule::ReleaseYear { min_year, max_year } => Test::ReleaseYear(*min_year, *max_year),
            Rule::Rating {
                min_stars: a,
                max_stars: b,
            } => Test::Rating(*a, *b),
            Rule::Score {
                min_score: a,
                max_score: b,
            } => Test::Score(*a, *b),
            Rule::Size { min_gib, max_gib } => Test::Size(*min_gib, *max_gib),
            Rule::Update {} => Test::Update,
            Rule::Offline {} => Test::Offline,
            Rule::TimesPlayed { min, max } => Test::TimesPlayed(*min, *max),
            Rule::AverageSession {
                min_minutes: a,
                max_minutes: b,
            } => Test::AverageSession(*a, *b),
            Rule::FirstPlayed { min_days, max_days } => Test::FirstPlayed(*min_days, *max_days),
            Rule::HltbProgress {
                min_percent: a,
                max_percent: b,
            } => Test::HltbProgress(*a, *b),
            Rule::Hidden {} => Test::Hidden,
            Rule::Notes {} => Test::Notes,
            Rule::Developer { names } => Test::Developer(company_keys(names)),
            Rule::Publisher { names } => Test::Publisher(company_keys(names)),
            Rule::Copies {} => Test::Copies,
            Rule::HasAchievements {} => Test::HasAchievements,
            Rule::AchievementStatus { statuses } => Test::AchievementStatus(statuses),
            Rule::RetroAchievementsSupported {} => Test::RetroAchievementsSupported,
            Rule::Prefix { prefix } => Test::Prefix(prefix.as_str()),
        }
    }

    /// The answer for `game`, one copy of the entry at `ix`.
    fn test<Tz: TimeZone>(
        &self,
        f: &Facts<'_, Tz>,
        game: &GameInfo,
        ix: usize,
        s: &mut Scratch,
    ) -> Truth {
        let (lib, u, inp) = (f.library, f.user, f.inputs);
        let ach = &inp.achievements.games;
        Truth::from_bool(match self {
            Test::Unknown => return Truth::Unknown,
            Test::Store(stores) => stores.contains(&game.runner()),
            Test::Tags(w) => {
                !w.is_empty()
                    && (lib
                        .store_tags(game)
                        .iter()
                        .any(|t| s.matches_norm(t, true, w))
                        || game.genres.iter().any(|g| s.matches_norm(g, true, w)))
            }
            Test::Mode(modes) => lib.game_modes(game).iter().any(|m| modes.contains(m)),
            Test::Status(st) => st.contains(&u.effective_status(s.key_of(game))),
            Test::Age(limit, unrated) => {
                match irori_core::age_rating::strictest_age(lib.age_ratings(game)) {
                    Some(age) => age <= *limit,
                    None => *unrated,
                }
            }
            Test::Installed(installed) => game.is_installed == *installed,
            Test::Controller(full) => {
                use irori_core::ControllerSupport::{Full, Partial};
                lib.controller_support(game)
                    .is_some_and(|c| c.meets(if *full { Full } else { Partial }))
            }
            Test::Playtime(min, max) => within(
                u.playtime
                    .get(s.key_of(game))
                    .map_or(0, |r| r.total_minutes),
                *min,
                *max,
            ),
            Test::LastPlayed(min, max) => {
                let at = u
                    .playtime
                    .get(s.key_of(game))
                    .and_then(|r| r.last_played.as_deref());
                f.days_within(at, *min, *max)
            }
            Test::Hltb(min, max) => inp
                .hltb
                .hours
                .get(s.key_of(game))
                .is_some_and(|h| within(*h, *min, *max)),
            Test::System(sys) => game.system.as_ref().is_some_and(|x| sys.contains(x)),
            Test::ExoCollection(w) => game
                .exo_collection
                .as_ref()
                .is_some_and(|c| w.iter().any(|x| x.eq_ignore_ascii_case(c))),
            Test::Category(sets) => {
                let key = s.key_of(game);
                sets.iter().any(|m| m.contains(key))
            }
            Test::Query(q) => {
                let (parsed, text) = &**q;
                if !parsed.smart.is_empty()
                    || !parsed.collections.is_empty()
                    || !parsed.excluded_collections.is_empty()
                {
                    return Truth::Unknown;
                }
                parsed.modes_match(lib.game_modes(game))
                    && parsed.tags_match_with_genres(lib.store_tags(game), &game.genres)
                    && parsed.exo_match(game.exo_collection.as_deref())
                    && (parsed.categories.is_empty()
                        || parsed.categories_match(u, &[s.key_of(game).to_owned()]))
                    && text.as_ref().is_none_or(|t| {
                        lib.games
                            .get(ix)
                            .is_some_and(|e| lib.search().score(ix, t, e).is_some())
                    })
            }
            Test::Favourite => u.favourites.contains(s.key_of(game)),
            Test::Genre(w) => {
                !w.is_empty() && game.genres.iter().any(|g| s.matches_norm(g, false, w))
            }
            Test::DateAdded(min, max) => {
                let at = game
                    .date_added
                    .as_deref()
                    .or_else(|| u.first_seen.get(s.key_of(game)).map(String::as_str));
                f.days_within(at, *min, *max)
            }
            Test::ReleaseYear(min, max) => {
                release_year(lib, game).is_some_and(|y| within(y, *min, *max))
            }
            Test::Rating(min, max) => u
                .ratings
                .get(s.key_of(game))
                .is_some_and(|r| within(*r, *min, *max)),
            Test::Score(min, max) => lib.rating(game).is_some_and(|sc| within(sc, *min, *max)),
            Test::Size(min, max) => game
                .install
                .as_ref()
                .map(|i| i.install_size_bytes)
                .filter(|b| game.is_installed && *b > 0)
                .is_some_and(|b| within(b / GIB, min.map(u64::from), max.map(u64::from))),
            Test::Update => !inp.updates.is_empty() && inp.updates.contains(&game.id()),
            Test::Offline => game.can_run_offline,
            Test::TimesPlayed(min, max) => match inp.plays.get(s.key_of(game)) {
                Some(plays) => within(plays.count, *min, *max),
                None => return Truth::Unknown,
            },
            Test::AverageSession(min, max) => match inp.plays.get(s.key_of(game)) {
                Some(plays) => plays
                    .average_minutes()
                    .is_some_and(|m| within(m, *min, *max)),
                None => return Truth::Unknown,
            },
            Test::FirstPlayed(min, max) => {
                let at = u
                    .playtime
                    .get(s.key_of(game))
                    .and_then(|r| r.first_played.as_deref());
                f.days_within(at, *min, *max)
            }
            Test::HltbProgress(min, max) => {
                let key = s.key_of(game);
                let played = u.playtime.get(key).map_or(0, |r| r.total_minutes);
                inp.hltb
                    .hours
                    .get(key)
                    .filter(|h| **h > 0)
                    .is_some_and(|h| {
                        within(
                            played * 100 / (u64::from(*h) * 60),
                            min.map(u64::from),
                            max.map(u64::from),
                        )
                    })
            }
            Test::Hidden => u.hidden.contains(s.key_of(game)),
            Test::Notes => u
                .journal
                .get(s.key_of(game))
                .is_some_and(|days| days.values().any(|note| !note.is_empty())),
            Test::Developer(w) => company_matches(game.developer.as_deref(), w),
            Test::Publisher(w) => company_matches(game.publisher.as_deref(), w),
            Test::Copies => {
                lib.has_copy_groups()
                    && lib
                        .games
                        .get(ix)
                        .is_some_and(|e| lib.copies_of(&e.id()).len() > 1)
            }
            Test::HasAchievements => ach.get(s.key_of(game)).is_some_and(|g| g.total > 0),
            Test::AchievementStatus(st) => ach
                .get(s.key_of(game))
                .is_some_and(|g| st.iter().any(|x| x.matches(g))),
            Test::RetroAchievementsSupported => {
                game.runner() == Runner::Emulation
                    && game
                        .system
                        .as_deref()
                        .is_some_and(is_retroachievements_supported_system)
            }
            Test::Prefix(wanted) => inp
                .game_prefixes
                .get(&game.id())
                .is_some_and(|keys| keys.iter().any(|k| k == wanted)),
        })
    }
}

/// A smart category made ready to test many games.
struct Compiled<'a> {
    /// `None` when the whole entry or its match mode can't be read.
    all: Option<bool>,
    rules: Vec<Test<'a>>,
    leave_out: Vec<Test<'a>>,
    included_games: &'a BTreeSet<String>,
    excluded_games: &'a BTreeSet<String>,
    manual_only: bool,
}

impl<'a> Compiled<'a> {
    fn new(cat: &'a SmartCategory, user: &'a UserData) -> Self {
        let all = match (&cat.matching, cat.is_unreadable()) {
            (_, true) | (Match::Unknown(_), _) => None,
            (Match::All, false) => Some(true),
            (Match::Any, false) => Some(false),
        };
        let compile = |rows: &'a [super::Condition]| {
            rows.iter()
                .map(|c| Test::new(c.rule.as_ref(), user))
                .collect()
        };
        Self {
            all,
            rules: compile(&cat.rules),
            leave_out: compile(&cat.leave_out),
            included_games: &cat.included_games,
            excluded_games: &cat.excluded_games,
            manual_only: cat.manual_only,
        }
    }

    /// The dynamic-rules answer for one copy, ignoring manual inclusions and exclusions.
    fn test_rules<Tz: TimeZone>(
        &self,
        f: &Facts<'_, Tz>,
        g: &GameInfo,
        ix: usize,
        s: &mut Scratch,
    ) -> Truth {
        let Some(all) = self.all else {
            return Truth::Unknown;
        };
        let eval_or = |rows: &[Test<'_>], s: &mut Scratch| {
            rows.iter()
                .try_fold(Truth::No, |t, r| {
                    let n = t.or(r.test(f, g, ix, s));
                    (n != Truth::Yes).then_some(n)
                })
                .unwrap_or(Truth::Yes)
        };
        let kept = if self.rules.is_empty() {
            Truth::from_bool(!self.manual_only)
        } else if all {
            self.rules
                .iter()
                .try_fold(Truth::Yes, |t, r| {
                    let n = t.and(r.test(f, g, ix, s));
                    (n != Truth::No).then_some(n)
                })
                .unwrap_or(Truth::No)
        } else {
            eval_or(&self.rules, s)
        };
        if kept == Truth::No {
            Truth::No
        } else {
            kept.and(eval_or(&self.leave_out, s).not())
        }
    }

    fn members<Tz: TimeZone>(
        &self,
        f: &Facts<'_, Tz>,
        s: &mut Scratch,
    ) -> (HashSet<GameId>, usize) {
        if self.all.is_none() {
            return (HashSet::new(), 0);
        }
        let has_hidden = !f.user.hidden.is_empty();
        let any_in = |set: &BTreeSet<String>, slice: &[&Arc<GameInfo>], s: &mut Scratch| {
            !set.is_empty() && slice.iter().any(|c| set.contains(s.key_of(c)))
        };
        let (mut members, mut shown) = (HashSet::new(), 0);
        for (ix, entry) in f.library.games.iter().enumerate() {
            with_copies(f.library, entry, |slice| {
                if any_in(self.excluded_games, slice, s) {
                    return;
                }
                let matched = any_in(self.included_games, slice, s)
                    || slice
                        .iter()
                        .any(|c| self.test_rules(f, c, ix, s) == Truth::Yes);
                if matched {
                    members.extend(slice.iter().map(|c| c.id()));
                    if !has_hidden || !f.user.hidden.contains(s.key_of(entry)) {
                        shown += 1;
                    }
                }
            });
        }
        (members, shown)
    }
}

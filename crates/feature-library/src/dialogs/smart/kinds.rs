//! Rule kinds, groups, searchable kind select state, and text-field conversion
//! helpers for [`super::SmartEditor`].

use std::collections::BTreeSet;

use gpui_kit::component::select::{SearchableVec, SelectGroup, SelectItem, SelectState};
use gpui_kit::{AppContext as _, Context, Entity, SharedString, Window};
use irori_services::Rule;
use irori_ui::i18n::t;

use super::SmartEditor;

/// What a kind of rule reads, the sections of the kind list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Library,
    Play,
    Details,
    Yours,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Library, Group::Play, Group::Details, Group::Yours];

    pub fn label(self) -> SharedString {
        match self {
            Group::Library => t("library.smart.group.library"),
            Group::Play => t("library.smart.group.play"),
            Group::Details => t("library.smart.group.details"),
            Group::Yours => t("library.smart.group.yours"),
        }
    }
}

macro_rules! define_kinds {
    ($($v:ident => ($pat:pat, $lbl:expr, $init:expr)),+ $(,)?) => {
        /// The kinds of rule the editor offers, in its list's order.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Kind { $($v),+ }

        impl Kind {
            pub const ALL: [Kind; 36] = [$(Kind::$v),+];

            pub fn of(rule: &Rule) -> Kind {
                match rule { $($pat => Kind::$v),+ }
            }

            pub fn label(self) -> SharedString {
                match self { $(Kind::$v => $lbl),+ }
            }

            /// A new row of this kind, before the user picks its values.
            pub(crate) fn new_rule(self) -> Rule {
                match self { $(Kind::$v => $init),+ }
            }
        }
    };
}

define_kinds! {
    Store => (Rule::Store { .. }, t("library.smart.rule.store"), Rule::Store { stores: BTreeSet::new() }),
    Installed => (Rule::Installed { .. }, t("library.smart.rule.installed"), Rule::Installed { installed: true }),
    Update => (Rule::Update {}, t("library.smart.rule.update"), Rule::Update {}),
    Size => (Rule::Size { .. }, t("library.smart.rule.size"), Rule::Size { min_gib: None, max_gib: None }),
    Offline => (Rule::Offline {}, t("library.smart.rule.offline"), Rule::Offline {}),
    DateAdded => (Rule::DateAdded { .. }, t("library.smart.rule.date_added"), Rule::DateAdded { min_days: None, max_days: None }),
    Copies => (Rule::Copies {}, t("library.smart.rule.copies"), Rule::Copies {}),
    System => (Rule::System { .. }, t("library.smart.rule.system"), Rule::System { systems: BTreeSet::new() }),
    ExoCollection => (Rule::ExoCollection { .. }, t("library.smart.rule.exo_collection"), Rule::ExoCollection { collections: BTreeSet::new() }),
    RetroAchievementsSupported => (Rule::RetroAchievementsSupported {}, t("library.smart.rule.ra_supported"), Rule::RetroAchievementsSupported {}),
    Prefix => (Rule::Prefix { .. }, t("library.smart.rule.prefix"), Rule::Prefix { prefix: String::new() }),
    Query => (Rule::Query { .. }, t("library.smart.rule.query"), Rule::Query { query: String::new() }),
    Playtime => (Rule::Playtime { .. }, t("library.smart.rule.playtime"), Rule::Playtime { min_minutes: None, max_minutes: None }),
    TimesPlayed => (Rule::TimesPlayed { .. }, t("library.smart.rule.times_played"), Rule::TimesPlayed { min: None, max: None }),
    AverageSession => (Rule::AverageSession { .. }, t("library.smart.rule.average_session"), Rule::AverageSession { min_minutes: None, max_minutes: None }),
    LastPlayed => (Rule::LastPlayed { .. }, t("library.smart.rule.last_played"), Rule::LastPlayed { min_days: None, max_days: None }),
    FirstPlayed => (Rule::FirstPlayed { .. }, t("library.smart.rule.first_played"), Rule::FirstPlayed { min_days: None, max_days: None }),
    Hltb => (Rule::Hltb { .. }, t("library.smart.rule.hltb"), Rule::Hltb { min_hours: None, max_hours: None }),
    HltbProgress => (Rule::HltbProgress { .. }, t("library.smart.rule.hltb_progress"), Rule::HltbProgress { min_percent: None, max_percent: None }),
    HasAchievements => (Rule::HasAchievements {}, t("library.smart.rule.has_achievements"), Rule::HasAchievements {}),
    AchievementStatus => (Rule::AchievementStatus { .. }, t("library.smart.rule.achievement_status"), Rule::AchievementStatus { statuses: BTreeSet::new() }),
    ReleaseYear => (Rule::ReleaseYear { .. }, t("library.smart.rule.release_year"), Rule::ReleaseYear { min_year: None, max_year: None }),
    Score => (Rule::Score { .. }, t("library.smart.rule.score"), Rule::Score { min_score: None, max_score: None }),
    Genre => (Rule::Genre { .. }, t("library.smart.rule.genre"), Rule::Genre { genres: Vec::new() }),
    Tags => (Rule::Tags { .. }, t("library.smart.rule.tags"), Rule::Tags { tags: Vec::new() }),
    Mode => (Rule::Mode { .. }, t("library.smart.rule.mode"), Rule::Mode { modes: BTreeSet::new() }),
    AgeRating => (Rule::AgeRating { .. }, t("library.smart.rule.age_rating"), Rule::AgeRating { max_age: 12, include_unrated: false }),
    Developer => (Rule::Developer { .. }, t("library.smart.rule.developer"), Rule::Developer { names: Vec::new() }),
    Publisher => (Rule::Publisher { .. }, t("library.smart.rule.publisher"), Rule::Publisher { names: Vec::new() }),
    Controller => (Rule::Controller { .. }, t("library.smart.rule.controller"), Rule::Controller { full: false }),
    Status => (Rule::Status { .. }, t("library.smart.rule.status"), Rule::Status { statuses: BTreeSet::new() }),
    Favourite => (Rule::Favourite {}, t("library.smart.rule.favourite"), Rule::Favourite {}),
    Rating => (Rule::Rating { .. }, t("library.smart.rule.rating"), Rule::Rating { min_stars: None, max_stars: None }),
    Category => (Rule::Category { .. }, t("library.smart.rule.category"), Rule::Category { names: BTreeSet::new() }),
    Hidden => (Rule::Hidden {}, t("library.smart.rule.hidden"), Rule::Hidden {}),
    Notes => (Rule::Notes {}, t("library.smart.rule.notes"), Rule::Notes {}),
}

impl Kind {
    pub fn group(self) -> Group {
        if (self as usize) <= Self::Query as usize {
            Group::Library
        } else if (self as usize) <= Self::AchievementStatus as usize {
            Group::Play
        } else if (self as usize) <= Self::Controller as usize {
            Group::Details
        } else {
            Group::Yours
        }
    }

    /// Whether the row's values are a range of numbers (two fields).
    pub(crate) fn ranged(self) -> bool {
        self.unit_key().is_some() || self == Kind::ReleaseYear
    }

    /// Whether the row's values are entered in text inputs (ranges, search, or company lists).
    pub(crate) fn typed(self) -> bool {
        self.ranged() || matches!(self, Kind::Query | Kind::Developer | Kind::Publisher)
    }

    /// Whether adding this rule should immediately open the searchable multi-select popover.
    pub(crate) fn opens_multi_picker(self) -> bool {
        matches!(
            self,
            Kind::Tags
                | Kind::Genre
                | Kind::System
                | Kind::Category
                | Kind::Store
                | Kind::Status
                | Kind::Mode
                | Kind::AchievementStatus
                | Kind::ExoCollection
        )
    }

    fn unit_key(self) -> Option<&'static str> {
        Some(match self {
            Kind::LastPlayed | Kind::DateAdded | Kind::FirstPlayed => "library.smart.unit.days_ago",
            Kind::Playtime | Kind::Hltb => "library.smart.unit.hours",
            Kind::Rating => "library.smart.unit.stars",
            Kind::Score => "library.smart.unit.score",
            Kind::Size => "library.smart.unit.gib",
            Kind::TimesPlayed => "library.smart.unit.times",
            Kind::AverageSession => "library.smart.unit.minutes",
            Kind::HltbProgress => "library.smart.unit.percent",
            _ => return None,
        })
    }

    pub(crate) fn unit(self) -> Option<SharedString> {
        self.unit_key().map(t)
    }

    pub(crate) fn hint(self) -> Option<SharedString> {
        Some(match self {
            Kind::Favourite => t("library.smart.favourite_hint"),
            Kind::Update => t("library.smart.update_hint"),
            Kind::Offline => t("library.smart.offline_hint"),
            Kind::Hidden => t("library.smart.hidden_hint"),
            Kind::Notes => t("library.smart.notes_hint"),
            Kind::Copies => t("library.smart.copies_hint"),
            Kind::HasAchievements => t("library.smart.has_achievements_hint"),
            Kind::RetroAchievementsSupported => t("library.smart.ra_supported_hint"),
            _ => return None,
        })
    }
}

/// A kind in the searchable kind list.
#[derive(Debug, Clone)]
pub struct KindItem {
    kind: Kind,
    title: SharedString,
}

impl SelectItem for KindItem {
    type Value = Kind;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &Kind {
        &self.kind
    }
}

pub(super) type KindItems = SearchableVec<SelectGroup<KindItem>>;
pub(super) type KindSelect = SelectState<KindItems>;

/// Kinds grouped by [`Group`], hiding `ExoCollection` unless the library has
/// eXo packs or the row already holds that rule.
pub(super) fn kind_items(has_exo: bool, current: Option<Kind>) -> KindItems {
    SearchableVec::new(
        Group::ALL
            .into_iter()
            .map(|g| {
                SelectGroup::new(g.label()).items(
                    Kind::ALL
                        .into_iter()
                        .filter(|k| {
                            k.group() == g
                                && (*k != Kind::ExoCollection
                                    || has_exo
                                    || current == Some(Kind::ExoCollection))
                        })
                        .map(|kind| KindItem {
                            kind,
                            title: kind.label(),
                        }),
                )
            })
            .collect::<Vec<_>>(),
    )
}

/// A searchable kind list showing `kind`.
pub(super) fn kind_select(
    kind: Option<Kind>,
    has_exo: bool,
    window: &mut Window,
    cx: &mut Context<SmartEditor>,
) -> Entity<KindSelect> {
    cx.new(|cx| {
        let mut state =
            SelectState::new(kind_items(has_exo, kind), None, window, cx).searchable(true);
        if let Some(kind) = kind {
            state.set_selected_value(&kind, window, cx);
        }
        state
    })
}

/// The text fields of a typed rule: its text, or its range's low and high
/// end (playtime in hours).
pub fn texts_of(rule: &Rule) -> (String, String) {
    fn fmt<T: ToString>(a: Option<T>, b: Option<T>) -> (String, String) {
        (
            a.map(|v| v.to_string()).unwrap_or_default(),
            b.map(|v| v.to_string()).unwrap_or_default(),
        )
    }
    match rule {
        Rule::Playtime {
            min_minutes,
            max_minutes,
        } => fmt(min_minutes.map(|m| m / 60), max_minutes.map(|m| m / 60)),
        Rule::LastPlayed {
            min_days: a,
            max_days: b,
        }
        | Rule::Hltb {
            min_hours: a,
            max_hours: b,
        }
        | Rule::DateAdded {
            min_days: a,
            max_days: b,
        }
        | Rule::FirstPlayed {
            min_days: a,
            max_days: b,
        }
        | Rule::Size {
            min_gib: a,
            max_gib: b,
        }
        | Rule::TimesPlayed { min: a, max: b }
        | Rule::HltbProgress {
            min_percent: a,
            max_percent: b,
        } => fmt(*a, *b),
        Rule::ReleaseYear { min_year, max_year } => fmt(*min_year, *max_year),
        Rule::Rating {
            min_stars: a,
            max_stars: b,
        }
        | Rule::Score {
            min_score: a,
            max_score: b,
        } => fmt(*a, *b),
        Rule::AverageSession {
            min_minutes,
            max_minutes,
        } => fmt(*min_minutes, *max_minutes),
        Rule::Tags { tags: list }
        | Rule::Genre { genres: list }
        | Rule::Developer { names: list }
        | Rule::Publisher { names: list } => (list.join(", "), String::new()),
        Rule::Query { query } => (query.clone(), String::new()),
        Rule::Prefix { prefix } => (prefix.clone(), String::new()),
        _ => (String::new(), String::new()),
    }
}

/// `rule` with the typed fields' values; other kinds keep their values.
/// A number that doesn't read leaves its end of the range open.
pub fn with_texts(rule: &Rule, a: &str, b: &str) -> Rule {
    let u = |s: &str| s.trim().parse::<u32>().ok();
    let cap = |s: &str, top: u8| u(s).map(|n| n.min(u32::from(top)) as u8);
    let list = |s: &str| -> Vec<String> {
        s.split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (ua, ub) = (u(a), u(b));
    macro_rules! map_rules {
        ($($v:ident { $($f:ident : $e:expr),+ }),+ $(,)?) => {
            match rule {
                $(Rule::$v { .. } => Rule::$v { $($f: $e),+ },)+
                other => other.clone(),
            }
        };
    }
    map_rules! {
        Playtime { min_minutes: ua.map(|h| u64::from(h) * 60), max_minutes: ub.map(|h| u64::from(h) * 60 + 59) },
        LastPlayed { min_days: ua, max_days: ub },
        Hltb { min_hours: ua, max_hours: ub },
        DateAdded { min_days: ua, max_days: ub },
        FirstPlayed { min_days: ua, max_days: ub },
        ReleaseYear { min_year: a.trim().parse::<i32>().ok(), max_year: b.trim().parse::<i32>().ok() },
        Rating { min_stars: cap(a, irori_services::userdata::MAX_RATING), max_stars: cap(b, irori_services::userdata::MAX_RATING) },
        Score { min_score: cap(a, 100), max_score: cap(b, 100) },
        Size { min_gib: ua, max_gib: ub },
        TimesPlayed { min: ua, max: ub },
        AverageSession { min_minutes: ua.map(u64::from), max_minutes: ub.map(u64::from) },
        HltbProgress { min_percent: ua, max_percent: ub },
        Developer { names: list(a) },
        Publisher { names: list(a) },
        Tags { tags: list(a) },
        Genre { genres: list(a) },
        Query { query: a.trim().to_owned() },
        Prefix { prefix: a.trim().to_owned() },
    }
}

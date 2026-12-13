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
        t(match self {
            Group::Library => "library.smart.group.library",
            Group::Play => "library.smart.group.play",
            Group::Details => "library.smart.group.details",
            Group::Yours => "library.smart.group.yours",
        })
    }
}

/// The kinds of rule the editor offers, in its list's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Store,
    Installed,
    Update,
    Size,
    Offline,
    DateAdded,
    Copies,
    System,
    ExoCollection,
    RetroAchievementsSupported,
    Query,
    Playtime,
    TimesPlayed,
    AverageSession,
    LastPlayed,
    FirstPlayed,
    Hltb,
    HltbProgress,
    HasAchievements,
    AchievementStatus,
    ReleaseYear,
    Score,
    Genre,
    Tags,
    Mode,
    AgeRating,
    Developer,
    Publisher,
    Controller,
    Status,
    Favourite,
    Rating,
    Category,
    Hidden,
    Notes,
}

impl Kind {
    pub const ALL: [Kind; 35] = [
        Kind::Store,
        Kind::Installed,
        Kind::Update,
        Kind::Size,
        Kind::Offline,
        Kind::DateAdded,
        Kind::Copies,
        Kind::System,
        Kind::ExoCollection,
        Kind::RetroAchievementsSupported,
        Kind::Query,
        Kind::Playtime,
        Kind::TimesPlayed,
        Kind::AverageSession,
        Kind::LastPlayed,
        Kind::FirstPlayed,
        Kind::Hltb,
        Kind::HltbProgress,
        Kind::HasAchievements,
        Kind::AchievementStatus,
        Kind::ReleaseYear,
        Kind::Score,
        Kind::Genre,
        Kind::Tags,
        Kind::Mode,
        Kind::AgeRating,
        Kind::Developer,
        Kind::Publisher,
        Kind::Controller,
        Kind::Status,
        Kind::Favourite,
        Kind::Rating,
        Kind::Category,
        Kind::Hidden,
        Kind::Notes,
    ];

    pub fn group(self) -> Group {
        match self {
            Kind::Store
            | Kind::Installed
            | Kind::Update
            | Kind::Size
            | Kind::Offline
            | Kind::DateAdded
            | Kind::Copies
            | Kind::System
            | Kind::ExoCollection
            | Kind::RetroAchievementsSupported
            | Kind::Query => Group::Library,
            Kind::Playtime
            | Kind::TimesPlayed
            | Kind::AverageSession
            | Kind::LastPlayed
            | Kind::FirstPlayed
            | Kind::Hltb
            | Kind::HltbProgress
            | Kind::HasAchievements
            | Kind::AchievementStatus => Group::Play,
            Kind::ReleaseYear
            | Kind::Score
            | Kind::Genre
            | Kind::Tags
            | Kind::Mode
            | Kind::AgeRating
            | Kind::Developer
            | Kind::Publisher
            | Kind::Controller => Group::Details,
            Kind::Status
            | Kind::Favourite
            | Kind::Rating
            | Kind::Category
            | Kind::Hidden
            | Kind::Notes => Group::Yours,
        }
    }

    pub fn of(rule: &Rule) -> Kind {
        match rule {
            Rule::Store { .. } => Kind::Store,
            Rule::Installed { .. } => Kind::Installed,
            Rule::Status { .. } => Kind::Status,
            Rule::Playtime { .. } => Kind::Playtime,
            Rule::LastPlayed { .. } => Kind::LastPlayed,
            Rule::Hltb { .. } => Kind::Hltb,
            Rule::Mode { .. } => Kind::Mode,
            Rule::Tags { .. } => Kind::Tags,
            Rule::Genre { .. } => Kind::Genre,
            Rule::AgeRating { .. } => Kind::AgeRating,
            Rule::System { .. } => Kind::System,
            Rule::ExoCollection { .. } => Kind::ExoCollection,
            Rule::Category { .. } => Kind::Category,
            Rule::Favourite {} => Kind::Favourite,
            Rule::Query { .. } => Kind::Query,
            Rule::DateAdded { .. } => Kind::DateAdded,
            Rule::ReleaseYear { .. } => Kind::ReleaseYear,
            Rule::Rating { .. } => Kind::Rating,
            Rule::Score { .. } => Kind::Score,
            Rule::Size { .. } => Kind::Size,
            Rule::Update {} => Kind::Update,
            Rule::Offline {} => Kind::Offline,
            Rule::TimesPlayed { .. } => Kind::TimesPlayed,
            Rule::AverageSession { .. } => Kind::AverageSession,
            Rule::FirstPlayed { .. } => Kind::FirstPlayed,
            Rule::HltbProgress { .. } => Kind::HltbProgress,
            Rule::Hidden {} => Kind::Hidden,
            Rule::Notes {} => Kind::Notes,
            Rule::Developer { .. } => Kind::Developer,
            Rule::Publisher { .. } => Kind::Publisher,
            Rule::Copies {} => Kind::Copies,
            Rule::Controller { .. } => Kind::Controller,
            Rule::HasAchievements {} => Kind::HasAchievements,
            Rule::AchievementStatus { .. } => Kind::AchievementStatus,
            Rule::RetroAchievementsSupported {} => Kind::RetroAchievementsSupported,
        }
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Kind::Store => "library.smart.rule.store",
            Kind::Installed => "library.smart.rule.installed",
            Kind::Status => "library.smart.rule.status",
            Kind::Playtime => "library.smart.rule.playtime",
            Kind::LastPlayed => "library.smart.rule.last_played",
            Kind::Hltb => "library.smart.rule.hltb",
            Kind::Mode => "library.smart.rule.mode",
            Kind::Tags => "library.smart.rule.tags",
            Kind::Genre => "library.smart.rule.genre",
            Kind::AgeRating => "library.smart.rule.age_rating",
            Kind::System => "library.smart.rule.system",
            Kind::ExoCollection => "library.smart.rule.exo_collection",
            Kind::Category => "library.smart.rule.category",
            Kind::Favourite => "library.smart.rule.favourite",
            Kind::Query => "library.smart.rule.query",
            Kind::DateAdded => "library.smart.rule.date_added",
            Kind::ReleaseYear => "library.smart.rule.release_year",
            Kind::Rating => "library.smart.rule.rating",
            Kind::Score => "library.smart.rule.score",
            Kind::Size => "library.smart.rule.size",
            Kind::Update => "library.smart.rule.update",
            Kind::Offline => "library.smart.rule.offline",
            Kind::TimesPlayed => "library.smart.rule.times_played",
            Kind::AverageSession => "library.smart.rule.average_session",
            Kind::FirstPlayed => "library.smart.rule.first_played",
            Kind::HltbProgress => "library.smart.rule.hltb_progress",
            Kind::Hidden => "library.smart.rule.hidden",
            Kind::Notes => "library.smart.rule.notes",
            Kind::Developer => "library.smart.rule.developer",
            Kind::Publisher => "library.smart.rule.publisher",
            Kind::Copies => "library.smart.rule.copies",
            Kind::Controller => "library.smart.rule.controller",
            Kind::HasAchievements => "library.smart.rule.has_achievements",
            Kind::AchievementStatus => "library.smart.rule.achievement_status",
            Kind::RetroAchievementsSupported => "library.smart.rule.ra_supported",
        })
    }

    /// A new row of this kind, before the user picks its values.
    pub(crate) fn new_rule(self) -> Rule {
        match self {
            Kind::Store => Rule::Store {
                stores: BTreeSet::new(),
            },
            Kind::Installed => Rule::Installed { installed: true },
            Kind::Status => Rule::Status {
                statuses: BTreeSet::new(),
            },
            Kind::Playtime => Rule::Playtime {
                min_minutes: None,
                max_minutes: None,
            },
            Kind::LastPlayed => Rule::LastPlayed {
                min_days: None,
                max_days: None,
            },
            Kind::Hltb => Rule::Hltb {
                min_hours: None,
                max_hours: None,
            },
            Kind::Mode => Rule::Mode {
                modes: BTreeSet::new(),
            },
            Kind::Tags => Rule::Tags { tags: Vec::new() },
            Kind::Genre => Rule::Genre { genres: Vec::new() },
            Kind::AgeRating => Rule::AgeRating {
                max_age: 12,
                include_unrated: false,
            },
            Kind::System => Rule::System {
                systems: BTreeSet::new(),
            },
            Kind::ExoCollection => Rule::ExoCollection {
                collections: BTreeSet::new(),
            },
            Kind::Category => Rule::Category {
                names: BTreeSet::new(),
            },
            Kind::Favourite => Rule::Favourite {},
            Kind::Query => Rule::Query {
                query: String::new(),
            },
            Kind::DateAdded => Rule::DateAdded {
                min_days: None,
                max_days: None,
            },
            Kind::ReleaseYear => Rule::ReleaseYear {
                min_year: None,
                max_year: None,
            },
            Kind::Rating => Rule::Rating {
                min_stars: None,
                max_stars: None,
            },
            Kind::Score => Rule::Score {
                min_score: None,
                max_score: None,
            },
            Kind::Size => Rule::Size {
                min_gib: None,
                max_gib: None,
            },
            Kind::Update => Rule::Update {},
            Kind::Offline => Rule::Offline {},
            Kind::TimesPlayed => Rule::TimesPlayed {
                min: None,
                max: None,
            },
            Kind::AverageSession => Rule::AverageSession {
                min_minutes: None,
                max_minutes: None,
            },
            Kind::FirstPlayed => Rule::FirstPlayed {
                min_days: None,
                max_days: None,
            },
            Kind::HltbProgress => Rule::HltbProgress {
                min_percent: None,
                max_percent: None,
            },
            Kind::Hidden => Rule::Hidden {},
            Kind::Notes => Rule::Notes {},
            Kind::Developer => Rule::Developer { names: Vec::new() },
            Kind::Publisher => Rule::Publisher { names: Vec::new() },
            Kind::Copies => Rule::Copies {},
            Kind::Controller => Rule::Controller { full: false },
            Kind::HasAchievements => Rule::HasAchievements {},
            Kind::AchievementStatus => Rule::AchievementStatus {
                statuses: BTreeSet::new(),
            },
            Kind::RetroAchievementsSupported => Rule::RetroAchievementsSupported {},
        }
    }

    /// Whether the row's values are a range of numbers (two fields).
    pub(crate) fn ranged(self) -> bool {
        matches!(
            self,
            Kind::Playtime
                | Kind::LastPlayed
                | Kind::Hltb
                | Kind::DateAdded
                | Kind::ReleaseYear
                | Kind::Rating
                | Kind::Score
                | Kind::Size
                | Kind::TimesPlayed
                | Kind::AverageSession
                | Kind::FirstPlayed
                | Kind::HltbProgress
        )
    }

    /// Whether the row's values are entered in text inputs (ranges, search, or company lists).
    pub(crate) fn typed(self) -> bool {
        self.ranged() || matches!(self, Kind::Query | Kind::Developer | Kind::Publisher)
    }

    /// Whether adding this rule should immediately open the searchable multi-select popover.
    pub(crate) fn opens_multi_picker(self) -> bool {
        matches!(
            self,
            Kind::Tags | Kind::Genre | Kind::System | Kind::Category
        )
    }

    /// What a range counts in, after its fields.
    pub(crate) fn unit(self) -> Option<SharedString> {
        Some(t(match self {
            Kind::LastPlayed | Kind::DateAdded | Kind::FirstPlayed => "library.smart.unit.days_ago",
            Kind::Playtime | Kind::Hltb => "library.smart.unit.hours",
            Kind::Rating => "library.smart.unit.stars",
            Kind::Score => "library.smart.unit.score",
            Kind::Size => "library.smart.unit.gib",
            Kind::TimesPlayed => "library.smart.unit.times",
            Kind::AverageSession => "library.smart.unit.minutes",
            Kind::HltbProgress => "library.smart.unit.percent",
            _ => return None,
        }))
    }

    /// The hint shown in place of values for a rule that has none.
    pub(crate) fn hint(self) -> Option<SharedString> {
        Some(t(match self {
            Kind::Favourite => "library.smart.favourite_hint",
            Kind::Update => "library.smart.update_hint",
            Kind::Offline => "library.smart.offline_hint",
            Kind::Hidden => "library.smart.hidden_hint",
            Kind::Notes => "library.smart.notes_hint",
            Kind::Copies => "library.smart.copies_hint",
            Kind::HasAchievements => "library.smart.has_achievements_hint",
            Kind::RetroAchievementsSupported => "library.smart.ra_supported_hint",
            _ => return None,
        }))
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
    let n = |v: Option<u64>| v.map(|v| v.to_string()).unwrap_or_default();
    match rule {
        Rule::Playtime {
            min_minutes,
            max_minutes,
        } => (
            n(min_minutes.map(|m| m / 60)),
            n(max_minutes.map(|m| m / 60)),
        ),
        Rule::LastPlayed { min_days, max_days } => {
            (n(min_days.map(u64::from)), n(max_days.map(u64::from)))
        }
        Rule::Hltb {
            min_hours,
            max_hours,
        } => (n(min_hours.map(u64::from)), n(max_hours.map(u64::from))),
        Rule::DateAdded { min_days, max_days } | Rule::FirstPlayed { min_days, max_days } => {
            (n(min_days.map(u64::from)), n(max_days.map(u64::from)))
        }
        Rule::ReleaseYear { min_year, max_year } => {
            let y = |v: Option<i32>| v.map(|v| v.to_string()).unwrap_or_default();
            (y(*min_year), y(*max_year))
        }
        Rule::Rating {
            min_stars,
            max_stars,
        } => (n(min_stars.map(u64::from)), n(max_stars.map(u64::from))),
        Rule::Score {
            min_score,
            max_score,
        } => (n(min_score.map(u64::from)), n(max_score.map(u64::from))),
        Rule::Size { min_gib, max_gib } => (n(min_gib.map(u64::from)), n(max_gib.map(u64::from))),
        Rule::TimesPlayed { min, max } => (n(min.map(u64::from)), n(max.map(u64::from))),
        Rule::AverageSession {
            min_minutes,
            max_minutes,
        } => (n(*min_minutes), n(*max_minutes)),
        Rule::HltbProgress {
            min_percent,
            max_percent,
        } => (n(min_percent.map(u64::from)), n(max_percent.map(u64::from))),
        Rule::Tags { tags } => (tags.join(", "), String::new()),
        Rule::Genre { genres } => (genres.join(", "), String::new()),
        Rule::Developer { names } | Rule::Publisher { names } => (names.join(", "), String::new()),
        Rule::Query { query } => (query.clone(), String::new()),
        _ => (String::new(), String::new()),
    }
}

/// `rule` with the typed fields' values; other kinds keep their values.
/// A number that doesn't read leaves its end of the range open.
pub fn with_texts(rule: &Rule, a: &str, b: &str) -> Rule {
    let number = |s: &str| s.trim().parse::<u32>().ok();
    let small = |s: &str, top: u8| number(s).map(|n| n.min(u32::from(top)) as u8);
    let list = |s: &str| -> Vec<String> {
        s.split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect()
    };
    match rule {
        Rule::Playtime { .. } => Rule::Playtime {
            min_minutes: number(a).map(|h| u64::from(h) * 60),
            max_minutes: number(b).map(|h| u64::from(h) * 60 + 59),
        },
        Rule::LastPlayed { .. } => Rule::LastPlayed {
            min_days: number(a),
            max_days: number(b),
        },
        Rule::Hltb { .. } => Rule::Hltb {
            min_hours: number(a),
            max_hours: number(b),
        },
        Rule::DateAdded { .. } => Rule::DateAdded {
            min_days: number(a),
            max_days: number(b),
        },
        Rule::FirstPlayed { .. } => Rule::FirstPlayed {
            min_days: number(a),
            max_days: number(b),
        },
        Rule::ReleaseYear { .. } => {
            let year = |s: &str| s.trim().parse::<i32>().ok();
            Rule::ReleaseYear {
                min_year: year(a),
                max_year: year(b),
            }
        }
        Rule::Rating { .. } => Rule::Rating {
            min_stars: small(a, irori_services::userdata::MAX_RATING),
            max_stars: small(b, irori_services::userdata::MAX_RATING),
        },
        Rule::Score { .. } => Rule::Score {
            min_score: small(a, 100),
            max_score: small(b, 100),
        },
        Rule::Size { .. } => Rule::Size {
            min_gib: number(a),
            max_gib: number(b),
        },
        Rule::TimesPlayed { .. } => Rule::TimesPlayed {
            min: number(a),
            max: number(b),
        },
        Rule::AverageSession { .. } => Rule::AverageSession {
            min_minutes: number(a).map(u64::from),
            max_minutes: number(b).map(u64::from),
        },
        Rule::HltbProgress { .. } => Rule::HltbProgress {
            min_percent: number(a),
            max_percent: number(b),
        },
        Rule::Developer { .. } => Rule::Developer { names: list(a) },
        Rule::Publisher { .. } => Rule::Publisher { names: list(a) },
        Rule::Tags { .. } => Rule::Tags { tags: list(a) },
        Rule::Genre { .. } => Rule::Genre { genres: list(a) },
        Rule::Query { .. } => Rule::Query {
            query: a.trim().to_owned(),
        },
        other => other.clone(),
    }
}

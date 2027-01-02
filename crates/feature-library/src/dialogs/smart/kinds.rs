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
    CncDdrawSupported,
    Prefix,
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
    pub const ALL: [Kind; 37] = [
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
        Kind::CncDdrawSupported,
        Kind::Prefix,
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
            Rule::CncDdrawSupported {} => Kind::CncDdrawSupported,
            Rule::Prefix { .. } => Kind::Prefix,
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
            Kind::CncDdrawSupported => "library.smart.rule.cnc_ddraw_supported",
            Kind::Prefix => "library.smart.rule.prefix",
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
            Kind::CncDdrawSupported => Rule::CncDdrawSupported {},
            Kind::Prefix => Rule::Prefix {
                prefix: String::new(),
            },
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
        Some(t(match self {
            Kind::Favourite => "library.smart.favourite_hint",
            Kind::Update => "library.smart.update_hint",
            Kind::Offline => "library.smart.offline_hint",
            Kind::Hidden => "library.smart.hidden_hint",
            Kind::Notes => "library.smart.notes_hint",
            Kind::Copies => "library.smart.copies_hint",
            Kind::HasAchievements => "library.smart.has_achievements_hint",
            Kind::RetroAchievementsSupported => "library.smart.ra_supported_hint",
            Kind::CncDdrawSupported => "library.smart.cnc_ddraw_supported_hint",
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
    match rule {
        Rule::Playtime { .. } => Rule::Playtime {
            min_minutes: ua.map(|h| u64::from(h) * 60),
            max_minutes: ub.map(|h| u64::from(h) * 60 + 59),
        },
        Rule::LastPlayed { .. } => Rule::LastPlayed {
            min_days: ua,
            max_days: ub,
        },
        Rule::Hltb { .. } => Rule::Hltb {
            min_hours: ua,
            max_hours: ub,
        },
        Rule::DateAdded { .. } => Rule::DateAdded {
            min_days: ua,
            max_days: ub,
        },
        Rule::FirstPlayed { .. } => Rule::FirstPlayed {
            min_days: ua,
            max_days: ub,
        },
        Rule::ReleaseYear { .. } => Rule::ReleaseYear {
            min_year: a.trim().parse::<i32>().ok(),
            max_year: b.trim().parse::<i32>().ok(),
        },
        Rule::Rating { .. } => Rule::Rating {
            min_stars: cap(a, irori_services::userdata::MAX_RATING),
            max_stars: cap(b, irori_services::userdata::MAX_RATING),
        },
        Rule::Score { .. } => Rule::Score {
            min_score: cap(a, 100),
            max_score: cap(b, 100),
        },
        Rule::Size { .. } => Rule::Size {
            min_gib: ua,
            max_gib: ub,
        },
        Rule::TimesPlayed { .. } => Rule::TimesPlayed { min: ua, max: ub },
        Rule::AverageSession { .. } => Rule::AverageSession {
            min_minutes: ua.map(u64::from),
            max_minutes: ub.map(u64::from),
        },
        Rule::HltbProgress { .. } => Rule::HltbProgress {
            min_percent: ua,
            max_percent: ub,
        },
        Rule::Developer { .. } => Rule::Developer { names: list(a) },
        Rule::Publisher { .. } => Rule::Publisher { names: list(a) },
        Rule::Tags { .. } => Rule::Tags { tags: list(a) },
        Rule::Genre { .. } => Rule::Genre { genres: list(a) },
        Rule::Query { .. } => Rule::Query {
            query: a.trim().to_owned(),
        },
        Rule::Prefix { .. } => Rule::Prefix {
            prefix: a.trim().to_owned(),
        },
        other => other.clone(),
    }
}

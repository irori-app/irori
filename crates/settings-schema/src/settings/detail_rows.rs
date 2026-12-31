//! Pure schema and toggle logic for Game Page Details rows.
//!
//! Global defaults live in `UiPrefs::hidden_detail_rows` (`iroriUi.hiddenDetailRows`);
//! per-game overrides live in `GameSettings::hidden_detail_rows` (`iroriHiddenDetailRows`).
//! Unknown row ids written by newer versions of Irori are preserved untouched.

/// Per-game override key for [`crate::settings::GameSettings::hidden_detail_rows`].
pub const HIDDEN_DETAIL_ROWS_KEY: &str = "iroriHiddenDetailRows";

/// A kind of row in the game page's Details and Installation & setup panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailRow {
    Developer,
    Publisher,
    Series,
    Themes,
    Tags,
    SteamTags,
    LastPlayed,
    FirstPlayed,
    Account,
    Location,
    Platform,
    Version,
    Language,
    Wine,
    Prefix,
    CloudSaves,
    Offline,
    Launcher,
    HowLongToBeat,
    Steam,
    SteamReception,
    AgeRating,
    Links,
}

impl DetailRow {
    /// Live rows shown inside the `Details` inspector card.
    pub const DETAIL_GROUP: &'static [DetailRow] = &[
        DetailRow::Developer,
        DetailRow::Publisher,
        DetailRow::Series,
        DetailRow::Themes,
        DetailRow::Tags,
        DetailRow::SteamTags,
        DetailRow::Links,
        DetailRow::LastPlayed,
        DetailRow::FirstPlayed,
        DetailRow::Steam,
        DetailRow::SteamReception,
        DetailRow::AgeRating,
    ];

    /// Every kind, in the panel's order.
    pub const ALL: [DetailRow; 23] = [
        DetailRow::Developer,
        DetailRow::Publisher,
        DetailRow::Series,
        DetailRow::Themes,
        DetailRow::Tags,
        DetailRow::SteamTags,
        DetailRow::LastPlayed,
        DetailRow::FirstPlayed,
        DetailRow::Account,
        DetailRow::Location,
        DetailRow::Platform,
        DetailRow::Version,
        DetailRow::Language,
        DetailRow::Wine,
        DetailRow::Prefix,
        DetailRow::CloudSaves,
        DetailRow::Offline,
        DetailRow::Launcher,
        DetailRow::HowLongToBeat,
        DetailRow::Steam,
        DetailRow::SteamReception,
        DetailRow::AgeRating,
        DetailRow::Links,
    ];

    /// Live rows controlling the Bento HLTB card and `Installation & setup`.
    pub fn setup_group() -> Vec<DetailRow> {
        let mut rows = vec![
            DetailRow::HowLongToBeat,
            DetailRow::Location,
            DetailRow::Platform,
            DetailRow::Version,
            DetailRow::Language,
            DetailRow::CloudSaves,
            DetailRow::Offline,
            DetailRow::Account,
            DetailRow::Launcher,
        ];
        if !cfg!(target_os = "windows") {
            rows.push(DetailRow::Wine);
            rows.push(DetailRow::Prefix);
        }
        rows
    }

    /// The id kept in `hiddenDetailRows` / `iroriHiddenDetailRows`. Never change one: it is user data.
    pub const fn id(self) -> &'static str {
        match self {
            DetailRow::Developer => "developer",
            DetailRow::Publisher => "publisher",
            DetailRow::Series => "series",
            DetailRow::Themes => "themes",
            DetailRow::Tags => "tags",
            DetailRow::SteamTags => "steam_tags",
            DetailRow::LastPlayed => "last_played",
            DetailRow::FirstPlayed => "first_played",
            DetailRow::Account => "account",
            DetailRow::Location => "location",
            DetailRow::Platform => "platform",
            DetailRow::Version => "version",
            DetailRow::Language => "language",
            DetailRow::Wine => "wine",
            DetailRow::Prefix => "prefix",
            DetailRow::CloudSaves => "cloud_saves",
            DetailRow::Offline => "offline",
            DetailRow::Launcher => "launcher",
            DetailRow::HowLongToBeat => "hltb",
            DetailRow::Steam => "steam",
            DetailRow::SteamReception => "steam_reception",
            DetailRow::AgeRating => "age_rating",
            DetailRow::Links => "links",
        }
    }

    /// Rows surfaced elsewhere (Bento / About) or technical ids kept opt-in so
    /// the Details inspector stays concise by default.
    pub const fn hidden_by_default(self) -> bool {
        matches!(
            self,
            DetailRow::LastPlayed
                | DetailRow::FirstPlayed
                | DetailRow::Steam
                | DetailRow::SteamReception
                | DetailRow::AgeRating
        )
    }

    /// Whether the panel shows this kind, by the hidden/opt-in ids.
    pub fn shown_in(self, hidden: &[String]) -> bool {
        if self.hidden_by_default() {
            hidden
                .iter()
                .any(|h| h.strip_prefix('+') == Some(self.id()))
        } else {
            !hidden.iter().any(|h| h == self.id())
        }
    }
}

/// `hidden` with `row` left out (`shown` false) or shown again; other ids,
/// a later Irori's among them, stay as they were.
pub fn toggled_detail_rows(hidden: &[String], row: DetailRow, shown: bool) -> Vec<String> {
    let mut out: Vec<String> = hidden
        .iter()
        .filter(|h| h.as_str() != row.id() && h.strip_prefix('+') != Some(row.id()))
        .cloned()
        .collect();
    if row.hidden_by_default() {
        if shown {
            out.push(format!("+{}", row.id()));
        }
    } else if !shown {
        out.push(row.id().to_string());
    }
    out
}

/// Optional content sections displayed inside the Library Grid side drawer.
///
/// When [`super::UiPrefs::drawer_hidden_sections`] is `None`, drawer sections
/// stay live-synced with Game Page preferences (`hiddenDetailRows`, per-game
/// `iroriHiddenDetailRows`, and `showGamePageCompatBadges`). When `Some(ids)`,
/// the drawer uses its own explicit hidden-section list while preserving
/// unknown ids written by newer versions of Irori.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerSection {
    CompatBadges,
    Score,
    Rating,
    Stats,
    Achievements,
    HowLongToBeat,
    Notes,
    Screenshots,
    Overview,
    News,
    Related,
    Links,
}

impl DrawerSection {
    /// Every configurable Grid drawer section in display order.
    pub const ALL: [DrawerSection; 12] = [
        DrawerSection::CompatBadges,
        DrawerSection::Score,
        DrawerSection::Rating,
        DrawerSection::Stats,
        DrawerSection::Achievements,
        DrawerSection::HowLongToBeat,
        DrawerSection::Notes,
        DrawerSection::Screenshots,
        DrawerSection::Overview,
        DrawerSection::News,
        DrawerSection::Related,
        DrawerSection::Links,
    ];

    /// Stable persisted id in `iroriUi.drawerHiddenSections`. Never rename.
    pub const fn id(self) -> &'static str {
        match self {
            DrawerSection::CompatBadges => "compat_badges",
            DrawerSection::Score => "score",
            DrawerSection::Rating => "rating",
            DrawerSection::Stats => "stats",
            DrawerSection::Achievements => "achievements",
            DrawerSection::HowLongToBeat => "hltb",
            DrawerSection::Notes => "notes",
            DrawerSection::Screenshots => "screenshots",
            DrawerSection::Overview => "overview",
            DrawerSection::News => "news",
            DrawerSection::Related => "related",
            DrawerSection::Links => "links",
        }
    }

    /// Whether this section is visible for an explicit `hidden` id list.
    pub fn shown_in(self, hidden: &[String]) -> bool {
        !hidden.iter().any(|h| h == self.id())
    }

    /// Effective visibility when the Grid drawer is synced with Game Page
    /// settings (`drawer_hidden_sections == None`).
    pub fn synced_shown(self, ui: &super::UiPrefs, effective_detail_hidden: &[String]) -> bool {
        match self {
            DrawerSection::CompatBadges => ui.show_game_page_compat_badges,
            DrawerSection::HowLongToBeat => {
                DetailRow::HowLongToBeat.shown_in(effective_detail_hidden)
            }
            DrawerSection::Links => DetailRow::Links.shown_in(effective_detail_hidden),
            DrawerSection::Score
            | DrawerSection::Rating
            | DrawerSection::Stats
            | DrawerSection::Achievements
            | DrawerSection::Notes
            | DrawerSection::Screenshots
            | DrawerSection::Overview
            | DrawerSection::News
            | DrawerSection::Related => true,
        }
    }

    /// Snapshot current synced visibility into an explicit hidden-id list when
    /// switching from synced (`None`) to custom (`Some(...)`), preserving
    /// OS-dependent defaults and existing Game Page hides.
    pub fn snapshot_hidden(ui: &super::UiPrefs, effective_detail_hidden: &[String]) -> Vec<String> {
        Self::ALL
            .into_iter()
            .filter(|section| !section.synced_shown(ui, effective_detail_hidden))
            .map(|section| section.id().to_string())
            .collect()
    }
}

/// `hidden` with `section` left out (`shown` false) or shown again; unknown
/// ids written by newer versions of Irori stay untouched.
pub fn toggled_drawer_sections(
    hidden: &[String],
    section: DrawerSection,
    shown: bool,
) -> Vec<String> {
    let mut out: Vec<String> = hidden
        .iter()
        .filter(|h| h.as_str() != section.id())
        .cloned()
        .collect();
    if !shown {
        out.push(section.id().to_string());
    }
    out
}

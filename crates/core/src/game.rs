//! Shared read-only library record (`GameInfo`) and game metadata types.
//!
//! Stores return all owned entries including DLC; callers counting, listing, or
//! summing full games must filter `!game.is_dlc` (Epic mirrors base playtime
//! onto DLC records). Runtime-derived fields (`sort_title`, `program_icon`) are
//! skipped on serialization and recomputed by services on each library rebuild.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::runner::{GameId, GameKey, InstallPlatform, Runner};

/// Everything the launcher knows about one library entry. Built by a store and
/// shared read-only (`Arc<GameInfo>`) with the UI; mutations go through the
/// store, which publishes a fresh value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameInfo {
    pub runner: Option<Runner>,
    pub app_name: String,
    pub title: String,
    /// Sort key derived from the title (lowercase, articles stripped).
    #[serde(skip)]
    pub sort_title: String,
    /// Other names the game is known by, for search: the store's title
    /// when the user renamed it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alt_titles: Vec<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub namespace: Option<String>,
    pub store_url: Option<String>,
    /// Vertical cover (library tile).
    pub art_cover: Option<String>,
    /// Square art used when a square tile is shown or no cover exists.
    pub art_square: Option<String>,
    /// Wide/landscape cover (banner tiles, Steam headers, wide ROM boxes).
    pub art_wide: Option<String>,
    pub art_logo: Option<String>,
    /// Ordered candidate URLs or paths for transparent physical-media cutouts
    /// (cartridge or disc) shown behind `art_logo` for emulated games.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub art_media: Vec<String>,
    pub art_background: Option<String>,
    pub art_icon: Option<String>,
    /// True when `art_icon` came from the user's explicit override rather than
    /// the store, so shortcut icons prefer it over the program's `.exe` icon.
    #[serde(skip)]
    pub custom_art_icon: bool,
    /// `file://` URL of the icon of the game's own program, which covers
    /// show when the game has no cover art. Filled by services at each
    /// library rebuild, never stored by a store.
    #[serde(skip)]
    pub program_icon: Option<String>,
    pub is_installed: bool,
    pub install: Option<InstalledInfo>,
    /// False for entries that are owned but cannot be installed (e.g. browser-only).
    pub installable: bool,
    pub can_run_offline: bool,
    pub cloud_save_enabled: bool,
    /// Raw save folder template (store variables not expanded).
    pub save_folder: Option<String>,
    /// Save folder with variables expanded, once known.
    pub save_path: Option<String>,
    pub gog_save_locations: Vec<CloudSaveLocation>,
    pub folder_name: Option<String>,
    /// Stable Wine prefix folder name (under `default_wine_prefix_dir`) when a
    /// game's editable title has diverged from the prefix it was initialized in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix_name: Option<String>,
    /// Name of a third-party launcher the game requires (Ubisoft Connect, EA app…).
    pub third_party_managed_app: Option<String>,
    pub is_ea_managed: bool,
    pub is_ubisoft_managed: bool,
    pub is_linux_native: bool,
    pub is_mac_native: bool,
    /// Platforms the store offers builds for.
    pub platforms: Vec<InstallPlatform>,
    /// URL for browser games.
    pub browser_url: Option<String>,
    pub custom_user_agent: Option<String>,
    pub launch_full_screen: bool,
    /// Flatpak application ID for sideloaded Flatpak apps (Linux only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flatpak_app_id: Option<String>,
    /// Windows Application User Model ID (`<PackageFamilyName>!<AppId>`) for
    /// sideloaded Microsoft Store / UWP / MSIX apps (Windows only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms_store_aumid: Option<String>,
    /// Latest store version, compared with the installed version for updates.
    pub version: Option<String>,
    pub dlcs: Vec<DlcInfo>,
    /// True when this entry is itself a DLC (hidden from the library grid).
    pub is_dlc: bool,
    pub genres: Vec<String>,
    pub release_date: Option<String>,
    /// Aggregated review score, 0–100: GOG's GamesDB, else a critics'
    /// score learned from the store page (Steam's Metacritic, IGDB).
    pub rating: Option<u8>,
    /// Provider-specific critic review scores (Metacritic, OpenCritic, IGDB).
    #[serde(default, skip_serializing_if = "crate::ReviewScores::is_empty")]
    pub scores: crate::ReviewScores,
    /// Age ratings the store's library data carries (Amazon, Epic), plus
    /// those services learned from the game's store page.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub age_ratings: Vec<crate::AgeRating>,
    /// How the game is played, when known: from the store's data, what
    /// services learned from its store page or PCGamingWiki, or the user's
    /// own choice. Normalized ([`crate::game_mode::normalize`]).
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::game_mode::lenient"
    )]
    pub game_modes: Vec<crate::GameMode>,
    /// How a controller plays it, when a source says ([`crate::controller_support`]).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::controller_support::lenient"
    )]
    pub controller_support: Option<crate::ControllerSupport>,
    /// When the account got the game, as RFC 3339, when the store says.
    pub date_added: Option<String>,
    /// The store's own time of the latest activity with the game (played,
    /// installed, bought), as RFC 3339, when the store keeps one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_activity: Option<String>,
    /// The user hid the game on the store's own website.
    pub store_hidden: bool,
    pub extra: Option<ExtraInfo>,
    /// The console or platform of an emulated game (a systems catalog id
    /// such as `snes`).
    pub system: Option<String>,
    /// Local eXo pack identifier (`"eXoDOS"`, `"eXoWin9x"`, `"eXoDemoscene"`,
    /// `"RLP"`, etc.), kept separate from `system` and `store_tags`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exo_collection: Option<String>,
    /// Short labels shown as badges: a ROM's region and revision ("USA",
    /// "Rev 1").
    pub tags: Vec<String>,
    /// The store's user tags ("Puzzle", "Co-op"), strongest first, in the
    /// interface language: Steam's, for Steam games.
    #[serde(default)]
    pub store_tags: Vec<Arc<str>>,
    /// Whether the game supports Steam Workshop (from Steam library or store categories).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_workshop: bool,
    /// Whether the game uses Valve Anti-Cheat (Steam category 8).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_vac: bool,
}

impl GameInfo {
    /// Platform to install when the user picks no options: the native host
    /// build when the store offers one, else Windows.
    pub fn default_platform(&self) -> InstallPlatform {
        let native = crate::HostPlatform::current().native();
        if self.platforms.contains(&native)
            || (self.platforms.is_empty()
                && match native {
                    InstallPlatform::Linux => self.is_linux_native,
                    InstallPlatform::Mac => self.is_mac_native,
                    _ => false,
                })
        {
            native
        } else {
            InstallPlatform::Windows
        }
    }

    pub fn id(&self) -> GameId {
        GameId::new(
            self.runner.clone().unwrap_or(Runner::Sideload),
            self.app_name.as_str(),
        )
    }

    /// Borrowed runner without cloning `Runner::Extension`.
    pub fn runner_ref(&self) -> &Runner {
        self.runner.as_ref().unwrap_or(&Runner::Sideload)
    }

    /// Borrowable `runner:app_name` key without allocating a `GameId` or `String`.
    pub fn key_str(&self) -> GameKey {
        GameKey::from_parts(self.runner_ref(), &self.app_name)
    }

    pub fn runner(&self) -> Runner {
        self.runner.clone().unwrap_or(Runner::Sideload)
    }

    /// Best art for a vertical tile, falling back through the alternatives.
    pub fn cover_art(&self) -> Option<&str> {
        [
            self.art_cover.as_deref(),
            self.art_square.as_deref(),
            self.art_wide.as_deref(),
        ]
        .into_iter()
        .flatten()
        .find(|s| !s.is_empty())
    }

    /// Best art for a wide cover tile (banner or landscape view).
    pub fn wide_cover_art(&self) -> Option<&str> {
        [
            self.art_wide.as_deref(),
            self.art_background.as_deref(),
            self.art_square.as_deref(),
            self.art_cover.as_deref(),
        ]
        .into_iter()
        .flatten()
        .find(|s| !s.is_empty())
    }

    /// Best art for a wide hero banner.
    pub fn hero_art(&self) -> Option<&str> {
        [
            self.art_background.as_deref(),
            self.art_wide.as_deref(),
            self.art_square.as_deref(),
            self.art_cover.as_deref(),
        ]
        .into_iter()
        .flatten()
        .find(|s| !s.is_empty())
    }

    /// Art for the blur behind the hero banner: any other image than the
    /// banner's, wide first, so the banner stands out from it. The cover
    /// works too once blurred. Falls back to the banner's own image.
    pub fn backdrop_art(&self) -> Option<&str> {
        let banner = self.hero_art();
        [
            self.art_wide.as_deref(),
            self.art_background.as_deref(),
            self.art_square.as_deref(),
            self.art_cover.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .find(|s| Some(*s) != banner)
        .or(banner)
    }

    pub fn install_path(&self) -> Option<PathBuf> {
        self.install
            .as_ref()
            .and_then(|i| (!i.install_path.is_empty()).then(|| PathBuf::from(&i.install_path)))
    }

    pub fn installed_platform(&self) -> Option<InstallPlatform> {
        self.install.as_ref().map(|i| i.platform)
    }

    /// Fill derived fields. Stores call this once after building an entry.
    pub fn finalize(mut self) -> Self {
        self.sort_title = sort_key(&self.title);
        self
    }
}

/// Lowercase title with leading English articles removed, for natural
/// sorting: numbers compare by value ("Game 2" before "Game 10") and Roman
/// numerals after the first word count as their numbers ("Final Fantasy
/// IX" before "Final Fantasy X"). Plain text order of the keys is that
/// order.
pub fn sort_key(title: &str) -> String {
    let lower = title.trim().to_lowercase();
    let bare = ["the ", "a ", "an "]
        .iter()
        .find_map(|article| lower.strip_prefix(article))
        .unwrap_or(&lower);
    natural(bare)
}

/// Width numbers are padded to in sort keys; longer ones stay as they are.
const NUMBER_WIDTH: usize = 10;

/// `text` with each run of digits, and each Roman numeral word, written as
/// a number zero-padded to [`NUMBER_WIDTH`].
fn natural(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut word_index = 0;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_digit() {
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            let (digits, tail) = rest.split_at_checked(end).unwrap_or((rest, ""));
            push_number(&mut out, digits.trim_start_matches('0'));
            rest = tail;
            word_index += 1;
        } else if c.is_alphanumeric() {
            let end = rest
                .find(|c: char| !c.is_alphanumeric())
                .unwrap_or(rest.len());
            let (word, tail) = rest.split_at_checked(end).unwrap_or((rest, ""));
            match roman(word, word_index) {
                Some(n) => push_number(&mut out, &n.to_string()),
                None => out.push_str(word),
            }
            rest = tail;
            word_index += 1;
        } else {
            out.push(c);
            rest = rest.get(c.len_utf8()..).unwrap_or("");
        }
    }
    out
}

fn push_number(out: &mut String, digits: &str) {
    for _ in digits.len()..NUMBER_WIDTH {
        out.push('0');
    }
    out.push_str(digits);
}

/// The value of a Roman numeral word from II to XX, the numbering of game
/// series. A lone letter that starts the title is a word ("X-Men", "V
/// Rising"), and "I" alone is too often the pronoun.
fn roman(word: &str, word_index: usize) -> Option<u32> {
    const ROMAN: [&str; 21] = [
        "", "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii",
        "xiv", "xv", "xvi", "xvii", "xviii", "xix", "xx",
    ];
    let n = ROMAN.iter().position(|r| *r == word)?;
    if n < 2 || (word.len() == 1 && word_index == 0) {
        return None;
    }
    Some(n as u32)
}

/// State of an installed game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstalledInfo {
    pub install_path: String,
    pub executable: String,
    /// Where `executable` came from (manifest, engine layout, name match, best
    /// guess, or explicit user choice).
    #[serde(default, skip_serializing_if = "crate::ExecutableSource::is_unknown")]
    pub executable_source: crate::ExecutableSource,
    /// True when automatic detection found multiple close or weak candidates
    /// and the user has not yet confirmed one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable_ambiguous: bool,
    /// True when the user explicitly picked `executable` through Irori's
    /// chooser, so updates and folder moves preserve it while it still exists.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable_user_chosen: bool,
    /// Human readable size ("12.4 GiB") as reported by the store.
    pub install_size: String,
    pub install_size_bytes: u64,
    pub version: String,
    pub platform: InstallPlatform,
    pub is_dlc: bool,
    pub installed_dlcs: Vec<String>,
    pub installed_with_dlcs: bool,
    pub language: Option<String>,
    pub version_etag: Option<String>,
    pub build_id: Option<String>,
    pub branch: Option<String>,
    /// Skip update checks (GOG version rollback).
    pub pinned_version: bool,
    pub is_dosbox: bool,
    pub sdl: Vec<String>,
    /// The Wine prefix another launcher installed the game in (a game
    /// imported from the Epic Games Launcher's prefix), where its saves and
    /// configuration are. The game's default prefix; a prefix the user chose
    /// wins.
    pub store_prefix: Option<String>,
    /// Configured ScummVM target or game id for ScummVM entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scummvm_target: Option<String>,
    /// Path or command reported by another computer over Library Sync, shown
    /// as a hint until a local program is chosen. Never executed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_path_hint: Option<String>,
}

/// A DLC entry of a base game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DlcInfo {
    pub app_name: String,
    pub title: String,
    pub is_installed: bool,
    /// Owned but stored separately (installable through the base game).
    pub owned: bool,
}

/// GOG cloud-save location.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudSaveLocation {
    pub name: String,
    pub location: String,
}

/// What a save folder Irori worked out itself was worked out for: the
/// store's default is a path inside the game's Wine prefix, so it is only
/// right for the prefix (and its layout: Proton keeps `drive_c` in `pfx/`)
/// it was found in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavesPathFound {
    /// The prefix the folder was found in.
    pub prefix: String,
    /// Whether that prefix was Proton's.
    pub proton: bool,
    /// The `savesPath` it found, so a folder the user typed over it since
    /// is recognised as theirs.
    pub path: String,
    /// The GOG locations (`gogSaves`) it found, likewise.
    pub gog_saves: Vec<CloudSaveLocation>,
}

impl SavesPathFound {
    /// Whether the folders are still the ones Irori found.
    pub fn is_current(&self, saves_path: &str, gog_saves: &[CloudSaveLocation]) -> bool {
        self.path == saves_path && self.gog_saves == gog_saves
    }

    /// Whether the folders are still the ones Irori found, but the game's
    /// prefix (or its layout) is no longer the one they were found in, so
    /// the store's default must be worked out again.
    pub fn is_stale(
        &self,
        saves_path: &str,
        gog_saves: &[CloudSaveLocation],
        prefix: &str,
        proton: bool,
    ) -> bool {
        self.is_current(saves_path, gog_saves) && (self.prefix != prefix || self.proton != proton)
    }
}

#[cfg(test)]
mod saves_path_found_tests {
    use super::*;

    #[test]
    fn only_a_found_folder_of_another_prefix_is_stale() {
        let found = SavesPathFound {
            prefix: "/p/a".into(),
            proton: false,
            path: "/p/a/drive_c/saves".into(),
            gog_saves: Vec::new(),
        };
        let path = "/p/a/drive_c/saves";
        assert!(!found.is_stale(path, &[], "/p/a", false));
        assert!(found.is_stale(path, &[], "/p/b", false));
        // Proton keeps drive_c in pfx/, so the layout counts too.
        assert!(found.is_stale(path, &[], "/p/a", true));
        // A folder typed over the found one is the user's.
        assert!(!found.is_stale("/mine", &[], "/p/b", false));
        let gog = [CloudSaveLocation {
            name: "saves".into(),
            location: "/mine".into(),
        }];
        assert!(!found.is_stale(path, &gog, "/p/b", false));
    }
}

/// Store-side details that are fetched lazily for the game page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtraInfo {
    pub description: Option<String>,
    pub short_description: Option<String>,
    pub requirements: Vec<Requirement>,
    pub release_date: Option<String>,
    pub store_url: Option<String>,
    pub changelog: Option<String>,
    pub genres: Vec<String>,
    /// Full-size screenshot URLs from the store page.
    pub screenshots: Vec<String>,
    /// Trailers from the store page (Steam), the store's pick first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub videos: Vec<Video>,
    /// Age ratings from the store page (Steam, GOG).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub age_ratings: Vec<crate::AgeRating>,
    /// Game modes from the store page (Steam's categories, GOG's features).
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::game_mode::lenient"
    )]
    pub game_modes: Vec<crate::GameMode>,
    /// Developers named by a source that filled the store page's gaps
    /// (VNDB, IGDB, GameDB, LaunchBox), for games whose library entry names none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub developers: Vec<String>,
    /// Publishers named by a fallback metadata source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub publishers: Vec<String>,
    /// Franchise or series name from IGDB, GameDB, or LaunchBox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    /// Thematic tags from IGDB or GameDB, separate from genres.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<String>,
    /// Discovered fallback artwork URLs for empty library slots (never overwrite store art).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_cover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_square: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_wide: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_icon: Option<String>,
    /// Whether the game has Steam Workshop support (Steam category 30).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_workshop: bool,
    /// Whether the game uses Valve Anti-Cheat (Steam category 8).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_vac: bool,
    /// How a controller plays it, when a source says ([`crate::controller_support`]).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::controller_support::lenient"
    )]
    pub controller_support: Option<crate::ControllerSupport>,
    /// The sources that filled what the store page lacked (`"IGDB"`, or
    /// several joined by `", "`: `"IGDB, VNDB"`), named on the game page;
    /// `None` when everything is the store's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details_from: Option<String>,
    /// A critics' score the store page or a source filling it gives
    /// (Steam's Metacritic, IGDB's critics' rating).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<CriticScore>,
    /// Provider-specific critic review scores collected from store pages or IGDB.
    #[serde(default, skip_serializing_if = "crate::ReviewScores::is_empty")]
    pub scores: crate::ReviewScores,
    /// Operating systems the store page lists builds for (Steam `platforms`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supported_platforms: Vec<InstallPlatform>,
}

/// A critics' score, 0–100, and who gives it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CriticScore {
    /// Shown as it is (`"Metacritic"`, `"IGDB"`); never translated.
    pub source: String,
    pub score: u8,
}

impl CriticScore {
    /// A score of `source`, when `score` is one (1–100).
    pub fn new(source: &str, score: f64) -> Option<Self> {
        let score = score.round();
        (1.0..=100.0).contains(&score).then(|| Self {
            source: source.to_string(),
            score: score as u8,
        })
    }
}

/// A trailer on a store page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Video {
    pub name: String,
    /// A still of it, shown before it plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    /// What plays: an `https` file or stream address.
    pub url: String,
}

impl ExtraInfo {
    /// Whether `source` filled any of the page.
    pub fn filled_by(&self, source: &str) -> bool {
        self.details_from
            .as_deref()
            .is_some_and(|from| from.split(", ").any(|s| s == source))
    }

    /// Note that `source` filled some of the page, after any source noted
    /// before it.
    pub fn note_source(&mut self, source: &str) {
        if self.filled_by(source) {
            return;
        }
        self.details_from = Some(match self.details_from.take() {
            Some(from) if !from.is_empty() => format!("{from}, {source}"),
            _ => source.to_string(),
        });
    }
}

/// One row of system requirements.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Requirement {
    pub title: String,
    pub minimum: String,
    pub recommended: String,
}

/// An alternative way to launch a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LaunchOption {
    /// Extra parameters appended to the launch command.
    #[serde(alias = "basic")]
    Basic { name: String, parameters: String },
    /// Run a different executable.
    AltExe { executable: String },
    /// Launch a DLC that ships as its own game.
    Dlc {
        #[serde(rename = "dlcAppName")]
        dlc_app_name: String,
        #[serde(rename = "dlcTitle")]
        dlc_title: String,
    },
}

impl LaunchOption {
    pub fn label(&self) -> String {
        match self {
            LaunchOption::Basic { name, .. } => name.clone(),
            LaunchOption::AltExe { executable } => executable.clone(),
            LaunchOption::Dlc { dlc_title, .. } => dlc_title.clone(),
        }
    }
}

mod achievements;
pub use achievements::{
    Achievement, AchievementGameCandidate, AchievementGroup, AchievementKind, AchievementSource,
    AchievementSummary,
};

/// User account of a store.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserInfo {
    pub account_id: String,
    pub display_name: String,
}

/// Canonical artwork slot identifier for explicit per-slot tombstones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtSlotKind {
    Cover,
    Square,
    Wide,
    Background,
    Logo,
    Icon,
}

impl ArtSlotKind {
    /// All six artwork slots in canonical display order.
    pub const ALL: [Self; 6] = [
        Self::Cover,
        Self::Square,
        Self::Wide,
        Self::Background,
        Self::Logo,
        Self::Icon,
    ];
}

/// Per-game metadata kept by the launcher itself (not the store).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameOverrides {
    pub title: Option<String>,
    pub art_cover: Option<String>,
    pub art_square: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art_wide: Option<String>,
    pub art_background: Option<String>,
    pub art_logo: Option<String>,
    /// Optional physical-media cutout override for emulated games:
    /// `Some("")` hides automatic cartridge/disc art, `Some(url_or_path)` replaces it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_media: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art_icon: Option<String>,
    /// Slots the user explicitly cleared, preventing automatic or bulk artwork
    /// fill (and learned `StoreFacts` gaps) from repopulating them until the
    /// user chooses new art or resets artwork overrides.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub cleared_art: BTreeSet<ArtSlotKind>,
    /// The game's modes as the user set them, replacing what stores and
    /// wikis say (an empty list says the game has none of them).
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::game_mode::lenient_option"
    )]
    pub game_modes: Option<Vec<crate::GameMode>>,
    /// How this copy joins other stores' copies of the game in one library
    /// entry, as the user decided: `Some(key)` joins the game with that
    /// `GameId::key()`, `Some("")` keeps it apart from copies Irori would
    /// match by itself, `None` lets Irori match it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy_of: Option<String>,
    /// The user picked this copy as the one its entry plays and installs
    /// (an installed copy still goes first).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub default_copy: bool,
    /// Web pages the user keeps with the game (a wiki, a mod site, a
    /// guide), in their order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<GameLink>,
    /// The developer as the user wrote it, replacing the store's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    /// The publisher as the user wrote it, replacing the store's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    /// The genres as the user listed them, replacing the store's and the
    /// store page's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genres: Option<Vec<String>>,
    /// Local preview video chosen by the user (never synced across devices).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_video: Option<String>,
    /// Local theme music chosen by the user (never synced across devices).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_audio: Option<String>,
    /// When true, leave the game off Big Picture's Home shelves while keeping
    /// it visible and searchable in Library.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_from_home: bool,
}

/// A change of several games' details at once ("Edit details…"): each part
/// `None` leaves that detail as it is, `Some(None)` gives it back to the
/// store, `Some(Some(_))` sets it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetadataEdit {
    pub developer: Option<Option<String>>,
    pub publisher: Option<Option<String>>,
    pub genres: Option<Option<Vec<String>>>,
}

impl MetadataEdit {
    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Apply it to one game's overrides.
    pub fn apply(&self, o: &mut GameOverrides) {
        let text = |v: &Option<String>| {
            v.as_ref()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        if let Some(v) = &self.developer {
            o.developer = text(v);
        }
        if let Some(v) = &self.publisher {
            o.publisher = text(v);
        }
        if let Some(v) = &self.genres {
            o.genres = v.as_ref().map(|list| {
                let mut out: Vec<String> = Vec::new();
                for g in list.iter().map(|g| g.trim()).filter(|g| !g.is_empty()) {
                    if !out.iter().any(|o| o.eq_ignore_ascii_case(g)) {
                        out.push(g.to_string());
                    }
                }
                out
            });
        }
    }
}

impl GameOverrides {
    /// Whether the user explicitly cleared `slot` so automatic or bulk artwork
    /// fill will not repopulate it.
    pub fn is_art_cleared(&self, slot: ArtSlotKind) -> bool {
        self.cleared_art.contains(&slot)
    }

    /// Whether display fields (title or art overrides) would change `game`.
    pub fn would_change_display(&self, game: &GameInfo) -> bool {
        self.title.as_deref().is_some_and(|t| t != game.title)
            || self
                .art_cover
                .as_deref()
                .is_some_and(|c| game.art_cover.as_deref() != Some(c))
            || self
                .art_square
                .as_deref()
                .is_some_and(|s| game.art_square.as_deref() != Some(s))
            || self
                .art_wide
                .as_deref()
                .is_some_and(|w| game.art_wide.as_deref() != Some(w))
            || self
                .art_background
                .as_deref()
                .is_some_and(|b| game.art_background.as_deref() != Some(b))
            || self
                .art_logo
                .as_deref()
                .is_some_and(|l| game.art_logo.as_deref() != Some(l))
            || self
                .art_icon
                .as_deref()
                .is_some_and(|i| game.art_icon.as_deref() != Some(i) || !game.custom_art_icon)
            || self.art_media.as_deref().is_some_and(|m| {
                let trimmed = m.trim();
                if trimmed.is_empty() {
                    !game.art_media.is_empty()
                } else {
                    game.art_media.len() != 1
                        || game.art_media.first().map(String::as_str) != Some(trimmed)
                }
            })
    }

    /// Whether [`Self::apply_metadata`] would modify `game`.
    pub fn would_change_metadata(&self, game: &GameInfo) -> bool {
        self.developer
            .as_deref()
            .is_some_and(|d| game.developer.as_deref() != Some(d))
            || self
                .publisher
                .as_deref()
                .is_some_and(|p| game.publisher.as_deref() != Some(p))
            || self.genres.as_ref().is_some_and(|g| *g != game.genres)
    }

    /// Lay the user's details over `game`'s: developer, publisher, genres.
    pub fn apply_metadata(&self, game: &mut GameInfo) {
        if let Some(d) = &self.developer {
            game.developer = Some(d.clone());
        }
        if let Some(p) = &self.publisher {
            game.publisher = Some(p.clone());
        }
        if let Some(g) = &self.genres {
            game.genres = g.clone();
        }
    }
}

/// A web page the user keeps with a game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct GameLink {
    /// What the user calls it; empty shows the page's host.
    pub name: String,
    /// An `https://` or `http://` address.
    pub url: String,
}

impl GameLink {
    /// A link to `url` named `name`, when `url` is a web address (a bare
    /// host gets `https://`). Names and addresses are trimmed.
    pub fn new(name: &str, url: &str) -> Option<Self> {
        let url = url.trim();
        let url = if url.contains("://") {
            url.to_owned()
        } else {
            format!("https://{url}")
        };
        let lower = url.to_ascii_lowercase();
        let rest = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))?;
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        let valid = host.contains('.')
            && !host.starts_with('.')
            && !url.chars().any(|c| c.is_whitespace() || c.is_control());
        valid.then(|| Self {
            name: name.trim().to_owned(),
            url,
        })
    }

    /// The name to show: the user's, else the page's host without `www.`.
    pub fn label(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        let rest = self
            .url
            .split_once("://")
            .map_or(self.url.as_str(), |(_, r)| r);
        let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
        host.strip_prefix("www.").unwrap_or(host).to_owned()
    }
}

impl GameOverrides {
    /// Whether any field replaces the store's value.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Playtime record of one game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaytimeRecord {
    /// Total minutes played.
    pub total_minutes: u64,
    /// Seconds played beyond `total_minutes` (carried to the next session).
    pub extra_seconds: u64,
    /// RFC 3339 timestamp of the last session start.
    pub last_played: Option<String>,
    /// RFC 3339 timestamp of the first session start.
    pub first_played: Option<String>,
    /// Number of times the game was launched, when reported by the store (PSN).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_count: Option<u32>,
}

pub type PlaytimeMap = BTreeMap<String, PlaytimeRecord>;

#[cfg(test)]
mod tests;

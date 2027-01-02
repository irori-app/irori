//! Tolerant schema and title-grouping logic for `pc-catalog.json`.

pub(crate) mod de;
mod ops;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use ops::{parse_bytes, parse_reader};

use de::{
    bool_lenient, de_arc_entries, enum_lenient, lenient_string_map, lenient_struct_map,
    lenient_struct_vec, lenient_vec_string_map, opt_enum_lenient, opt_string_lenient,
    opt_struct_lenient, opt_u32_lenient, opt_u64_lenient, ser_arc_entries, string_lenient,
    u32_lenient, vec_string_lenient,
};

/// Community catalog feed providing a recompilation entry or build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogSource {
    RecompLauncher,
    Quiver,
}

impl CatalogSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::RecompLauncher => "RecompLauncher",
            Self::Quiver => "Quiver",
        }
    }
}

/// Quiver-specific metadata attached to a catalog entry (standalone or merged).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuiverInfo {
    pub catalog_id: String,
    pub slug: String,
    pub version: Option<String>,
    pub pinned: bool,
    pub released_at: Option<i64>,
    pub recommended: u64,
    pub installable_systems: Vec<String>,
    pub preferred_executables: BTreeMap<String, Vec<String>>,
}

impl QuiverInfo {
    pub fn has_installable_build(&self, system: &str) -> bool {
        self.pinned
            && self
                .version
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
            && self
                .installable_systems
                .iter()
                .any(|s| s.eq_ignore_ascii_case(system))
    }
}

/// Editorial spotlight metadata attached to entries in `banner` / `banners`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BannerInfo {
    #[serde(deserialize_with = "opt_string_lenient")]
    pub tag: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub kind: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub at: Option<String>,
    #[serde(deserialize_with = "opt_u32_lenient")]
    pub rank: Option<u32>,
}

/// Version-gated app bucket emitted under `apps_min` in `pc-catalog.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AppsMinBucket {
    #[serde(deserialize_with = "string_lenient")]
    pub(crate) min: String,
    #[serde(
        deserialize_with = "de_arc_entries",
        serialize_with = "ser_arc_entries"
    )]
    pub(crate) apps: Vec<Arc<CatalogEntry>>,
}

/// Top-level PC recompilation catalog.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Catalog {
    #[serde(rename = "catalogVersion", deserialize_with = "u32_lenient")]
    pub catalog_version: u32,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub platform: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub updated: Option<String>,
    #[serde(
        deserialize_with = "de_arc_entries",
        serialize_with = "ser_arc_entries"
    )]
    pub apps: Vec<Arc<CatalogEntry>>,
    #[serde(deserialize_with = "lenient_struct_vec")]
    pub origins: Vec<Origin>,
    #[serde(deserialize_with = "lenient_struct_vec")]
    pub titles: Vec<TitleGroup>,
    /// Legacy or renamed app ids redirected to their current canonical id.
    #[serde(deserialize_with = "lenient_string_map")]
    pub replaced: BTreeMap<String, String>,
    /// Cross-OS ordered list of spotlight banner app ids.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "vec_string_lenient"
    )]
    pub banner: Vec<String>,
    /// Per-OS 6-game spotlight banner app id lists (`linux`, `windows`, `macos`).
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "lenient_vec_string_map"
    )]
    pub banners: BTreeMap<String, Vec<String>>,
    /// Per-app spotlight tag metadata (`bannerInfo`).
    #[serde(
        default,
        rename = "bannerInfo",
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "lenient_struct_map"
    )]
    pub banner_info: BTreeMap<String, BannerInfo>,
    /// Version-gated upstream app buckets absorbed during parsing when supported.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "lenient_struct_vec"
    )]
    pub(crate) apps_min: Vec<AppsMinBucket>,
}

/// A console or platform origin listed in the catalog (`n64`, `x360`, `ps2`…).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Origin {
    #[serde(deserialize_with = "string_lenient")]
    pub id: String,
    #[serde(deserialize_with = "string_lenient")]
    pub name: String,
}

/// Grouping of multiple competing recompilations for the same underlying game.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TitleGroup {
    #[serde(deserialize_with = "string_lenient")]
    pub id: String,
    #[serde(deserialize_with = "string_lenient")]
    pub name: String,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub origin: Option<String>,
    /// Recommended pick, typically prefixed with `"pc:"` (e.g. `"pc:shipwright"`).
    #[serde(deserialize_with = "opt_string_lenient")]
    pub pick: Option<String>,
    /// Short human-readable reason explaining why `pick` is recommended.
    #[serde(deserialize_with = "opt_string_lenient")]
    pub why: Option<String>,
    #[serde(deserialize_with = "vec_string_lenient")]
    pub pc: Vec<String>,
}

impl TitleGroup {
    /// App id of the recommended PC pick, stripped of any leading `"pc:"` prefix.
    pub fn pick_id(&self) -> Option<&str> {
        let raw = self.pick.as_deref()?.trim();
        let stripped = raw.strip_prefix("pc:").unwrap_or(raw);
        (!stripped.is_empty()).then_some(stripped)
    }
}

/// Integrity metadata for a single platform release file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileDigest {
    #[serde(deserialize_with = "opt_string_lenient")]
    pub name: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub sha256: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub scan: Option<String>,
    #[serde(deserialize_with = "bool_lenient")]
    pub reviewed: bool,
}

impl FileDigest {
    /// Whether the catalog explicitly verified this file (`scan == "green"` or
    /// manually `reviewed`).
    pub fn is_verified(&self) -> bool {
        self.reviewed
            || self
                .scan
                .as_deref()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("green"))
    }

    /// Whether the catalog reports a non-green scan verdict without manual
    /// review (e.g. `pending`, `yellow`, `red`). Entries omitting `scan`
    /// altogether are not blocked so custom/minimal catalogs keep working.
    pub fn is_blocked_unverified(&self) -> bool {
        !self.reviewed
            && self
                .scan
                .as_deref()
                .map(str::trim)
                .is_some_and(|s| !s.is_empty() && !s.eq_ignore_ascii_case("green"))
    }
}

/// Structured launcher-support summary attached to a catalog entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SupportInfo {
    #[serde(deserialize_with = "opt_string_lenient")]
    pub sdk: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub easy_setup: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub settings: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub verified: Option<String>,
}

/// Structured game-level metadata (IGDB summary, developer, release year,
/// genres, modes, rating, series, and external URL).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AboutInfo {
    #[serde(deserialize_with = "opt_string_lenient")]
    pub summary: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub developer: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub publisher: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub released: Option<String>,
    #[serde(deserialize_with = "vec_string_lenient")]
    pub genres: Vec<String>,
    #[serde(deserialize_with = "vec_string_lenient")]
    pub modes: Vec<String>,
    #[serde(deserialize_with = "opt_u64_lenient")]
    pub rating: Option<u64>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub series: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub url: Option<String>,
}

/// Community handheld compatibility summary attached to a catalog entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HandheldInfo {
    #[serde(deserialize_with = "bool_lenient")]
    pub ok: bool,
    #[serde(deserialize_with = "vec_string_lenient")]
    pub devices: Vec<String>,
    #[serde(rename = "n", deserialize_with = "opt_u64_lenient")]
    pub reports: Option<u64>,
}

/// One recompilation project entry in the catalog.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogEntry {
    #[serde(deserialize_with = "string_lenient")]
    pub id: String,
    #[serde(deserialize_with = "string_lenient")]
    pub name: String,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub game: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub title: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub origin: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub repo: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub host: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub gitlab: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub server: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub version: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub tag: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub linux_tag: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub windows_tag: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub macos_tag: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub released: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub released_at: Option<String>,
    #[serde(deserialize_with = "opt_u64_lenient")]
    pub size: Option<u64>,
    #[serde(deserialize_with = "opt_u64_lenient")]
    pub downloads: Option<u64>,
    #[serde(deserialize_with = "opt_u64_lenient")]
    pub players: Option<u64>,
    #[serde(deserialize_with = "opt_u64_lenient")]
    pub stars: Option<u64>,
    #[serde(deserialize_with = "bool_lenient")]
    pub archived: bool,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub status: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub blurb: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub adds: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub description: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub needs: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub author: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub icon: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub cover: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub hero: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub logo: Option<String>,
    #[serde(deserialize_with = "vec_string_lenient")]
    pub systems: Vec<String>,
    #[serde(deserialize_with = "lenient_string_map")]
    pub assets: BTreeMap<String, String>,
    #[serde(deserialize_with = "lenient_struct_map")]
    pub files: BTreeMap<String, FileDigest>,
    #[serde(deserialize_with = "vec_string_lenient")]
    pub features: Vec<String>,
    #[serde(deserialize_with = "vec_string_lenient")]
    pub tags: Vec<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub license: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub genre: Option<String>,
    #[serde(deserialize_with = "bool_lenient")]
    pub soon: bool,
    #[serde(deserialize_with = "opt_struct_lenient")]
    pub boot: Option<BootSpec>,
    #[serde(deserialize_with = "opt_struct_lenient")]
    pub support: Option<SupportInfo>,
    #[serde(deserialize_with = "opt_struct_lenient")]
    pub about: Option<AboutInfo>,
    #[serde(deserialize_with = "opt_struct_lenient")]
    pub handheld: Option<HandheldInfo>,
    /// Catalog feeds that list this entry (populated during merging).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<CatalogSource>,
    /// Quiver-specific verified release and executable metadata, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiver: Option<QuiverInfo>,
}

/// Structured startup and BYOD file instructions from `pc-catalog.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BootSpec {
    #[serde(deserialize_with = "enum_lenient")]
    pub kind: BootKind,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub start: Option<String>,
    #[serde(deserialize_with = "opt_enum_lenient")]
    pub start_is: Option<StartIs>,
    #[serde(deserialize_with = "opt_struct_lenient")]
    pub files: Option<BootFiles>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub player_note: Option<String>,
}

/// High-level package category for a catalog entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BootKind {
    Portable,
    Installer,
    SingleExe,
    NotAGame,
    Source,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Whether `boot.start` launches the game directly or opens a helper launcher.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartIs {
    Game,
    Launcher,
    Script,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Declarative instructions for supplying the player's own game copy (BYOD).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BootFiles {
    #[serde(deserialize_with = "enum_lenient")]
    pub how: FileMode,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub folder: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub flag: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub env: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub accepts: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub what: Option<String>,
}

/// How the player's own ROM, ISO, or game folder is handed to the port.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileMode {
    None,
    #[serde(rename = "self")]
    SelfManaged,
    Folder,
    Flag,
    Env,
    Setup,
    #[default]
    #[serde(other)]
    Unknown,
}

/// A title card in the storefront: one recommended entry plus any alternatives.
#[derive(Debug, Clone)]
pub struct GroupedEntry {
    pub primary: Arc<CatalogEntry>,
    /// Display title of the group when multiple ports exist.
    pub group_name: String,
    /// Reason why `primary` is recommended (when supplied by `catalog.titles`).
    pub why: Option<String>,
    /// Competing ports of the same game (excluding `primary`).
    pub alternatives: Vec<Arc<CatalogEntry>>,
}

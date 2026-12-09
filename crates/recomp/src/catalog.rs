//! Tolerant schema and title-grouping logic for `pc-catalog.json`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::MAX_CATALOG_BYTES;

/// Top-level PC recompilation catalog.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Catalog {
    #[serde(rename = "catalogVersion")]
    pub catalog_version: u32,
    pub platform: Option<String>,
    pub updated: Option<String>,
    #[serde(
        deserialize_with = "de_arc_entries",
        serialize_with = "ser_arc_entries"
    )]
    pub apps: Vec<Arc<CatalogEntry>>,
    pub origins: Vec<Origin>,
    pub titles: Vec<TitleGroup>,
}

/// A console or platform origin listed in the catalog (`n64`, `x360`, `ps2`…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub id: String,
    pub name: String,
}

/// Grouping of multiple competing recompilations for the same underlying game.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TitleGroup {
    pub id: String,
    pub name: String,
    pub origin: Option<String>,
    /// Recommended pick, typically prefixed with `"pc:"` (e.g. `"pc:shipwright"`).
    pub pick: Option<String>,
    /// Short human-readable reason explaining why `pick` is recommended.
    pub why: Option<String>,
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
    pub name: Option<String>,
    pub sha256: Option<String>,
    pub scan: Option<String>,
}

/// Structured launcher-support summary attached to a catalog entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SupportInfo {
    pub sdk: Option<String>,
    pub easy_setup: Option<String>,
    pub settings: Option<String>,
    pub verified: Option<String>,
}

/// Structured game-level metadata (IGDB summary, developer, release year,
/// genres, modes, rating, series, and external URL).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AboutInfo {
    pub summary: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub released: Option<String>,
    pub genres: Vec<String>,
    pub modes: Vec<String>,
    #[serde(deserialize_with = "opt_u64_lenient")]
    pub rating: Option<u64>,
    pub series: Option<String>,
    pub url: Option<String>,
}

/// Community handheld compatibility summary attached to a catalog entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HandheldInfo {
    pub ok: bool,
    pub devices: Vec<String>,
    #[serde(rename = "n", deserialize_with = "opt_u64_lenient")]
    pub reports: Option<u64>,
}

/// One recompilation project entry in the catalog.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub game: Option<String>,
    pub title: Option<String>,
    pub origin: Option<String>,
    pub repo: Option<String>,
    pub gitlab: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub server: Option<String>,
    pub version: Option<String>,
    pub tag: Option<String>,
    pub released: Option<String>,
    #[serde(deserialize_with = "opt_u64_lenient")]
    pub size: Option<u64>,
    #[serde(deserialize_with = "opt_u64_lenient")]
    pub downloads: Option<u64>,
    #[serde(deserialize_with = "opt_u64_lenient")]
    pub stars: Option<u64>,
    pub blurb: Option<String>,
    pub adds: Option<String>,
    pub description: Option<String>,
    pub needs: Option<String>,
    pub author: Option<String>,
    pub icon: Option<String>,
    pub cover: Option<String>,
    pub hero: Option<String>,
    pub logo: Option<String>,
    pub systems: Vec<String>,
    #[serde(deserialize_with = "lenient_string_map")]
    pub assets: BTreeMap<String, String>,
    #[serde(deserialize_with = "lenient_digest_map")]
    pub files: BTreeMap<String, FileDigest>,
    pub features: Vec<String>,
    pub tags: Vec<String>,
    pub license: Option<String>,
    pub genre: Option<String>,
    pub soon: bool,
    pub boot: Option<BootSpec>,
    pub support: Option<SupportInfo>,
    pub about: Option<AboutInfo>,
    pub handheld: Option<HandheldInfo>,
}

/// Structured startup and BYOD file instructions from `pc-catalog.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BootSpec {
    pub kind: BootKind,
    pub start: Option<String>,
    pub start_is: Option<StartIs>,
    pub files: Option<BootFiles>,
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
    pub how: FileMode,
    pub folder: Option<String>,
    pub flag: Option<String>,
    pub env: Option<String>,
    pub accepts: Option<String>,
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

impl CatalogEntry {
    /// Whether this entry is hidden from the default storefront (tool, source-only,
    /// or upcoming placeholder).
    pub fn is_hidden_non_game(&self) -> bool {
        self.soon
            || self
                .boot
                .as_ref()
                .is_some_and(|b| matches!(b.kind, BootKind::NotAGame | BootKind::Source))
    }

    /// Parse `"owner/name"` for GitHub-hosted projects.
    pub fn github_repo(&self) -> Option<(&str, &str)> {
        if self.gitlab.is_some() || self.server.is_some() {
            return None;
        }
        let raw = self.repo.as_deref()?.trim();
        let trimmed = raw
            .strip_prefix("https://github.com/")
            .or_else(|| raw.strip_prefix("http://github.com/"))
            .unwrap_or(raw)
            .trim_end_matches('/');
        let (owner, name) = trimmed.split_once('/')?;
        if owner.is_empty() || name.is_empty() || name.contains('/') {
            return None;
        }
        Some((owner, name))
    }

    /// Canonical web URL of the upstream repository.
    pub fn repo_url(&self) -> Option<String> {
        if let Some(gl) = self
            .gitlab
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(format!("https://gitlab.com/{}", gl.trim_start_matches('/')));
        }
        if let (Some(server), Some(repo)) = (
            self.server
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            self.repo
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        ) {
            let host = server
                .strip_prefix("https://")
                .or_else(|| server.strip_prefix("http://"))
                .unwrap_or(server)
                .trim_end_matches('/');
            return Some(format!("https://{host}/{}", repo.trim_start_matches('/')));
        }
        let (owner, name) = self.github_repo()?;
        Some(format!("https://github.com/{owner}/{name}"))
    }

    /// Whether the catalog lists a build for `system` (`"linux"`, `"windows"`, `"macos"`).
    pub fn supports_system(&self, system: &str) -> bool {
        self.systems.iter().any(|s| s.eq_ignore_ascii_case(system))
            || self.assets.keys().any(|k| k.eq_ignore_ascii_case(system))
    }

    /// Whether the catalog marks this port as supporting Easy Setup.
    pub fn is_easy_setup(&self) -> bool {
        self.support
            .as_ref()
            .and_then(|s| s.easy_setup.as_deref())
            .is_some_and(|v| !v.is_empty() && !v.eq_ignore_ascii_case("none"))
            || self
                .boot
                .as_ref()
                .and_then(|b| b.files.as_ref())
                .is_some_and(|f| {
                    matches!(
                        f.how,
                        FileMode::Folder | FileMode::Flag | FileMode::Env | FileMode::None
                    )
                })
    }

    /// Expected BYOD file mode from `boot.files`, if present.
    pub fn file_mode(&self) -> FileMode {
        self.boot
            .as_ref()
            .and_then(|b| b.files.as_ref())
            .map(|f| f.how)
            .unwrap_or(FileMode::Unknown)
    }

    /// Best non-empty description for this port (`description` -> `blurb` -> `about.summary`).
    pub fn best_description(&self) -> Option<&str> {
        non_empty(self.description.as_deref())
            .or_else(|| non_empty(self.blurb.as_deref()))
            .or_else(|| non_empty(self.about.as_ref().and_then(|a| a.summary.as_deref())))
    }

    /// Best non-empty short blurb for cards (`blurb` -> `description` -> `about.summary`).
    pub fn best_blurb(&self) -> Option<&str> {
        non_empty(self.blurb.as_deref())
            .or_else(|| non_empty(self.description.as_deref()))
            .or_else(|| non_empty(self.about.as_ref().and_then(|a| a.summary.as_deref())))
    }

    /// Best human-readable description of what original game copy is required.
    pub fn requirement_text(&self) -> Option<&str> {
        self.boot
            .as_ref()
            .and_then(|b| b.files.as_ref())
            .and_then(|f| f.what.as_deref())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.needs.as_deref().filter(|s| !s.trim().is_empty()))
    }

    /// Whether community handheld reports confirm Steam Deck support.
    pub fn supports_steam_deck(&self) -> bool {
        self.handheld.as_ref().is_some_and(|h| {
            h.ok && h
                .devices
                .iter()
                .any(|d| d.eq_ignore_ascii_case("steam deck"))
        })
    }
}

impl Catalog {
    /// Group competing ports of the same game using `catalog.titles`, selecting
    /// each group's recommended `pick` as the primary card.
    pub fn grouped_entries(&self, include_non_games: bool) -> Vec<GroupedEntry> {
        let mut by_id: HashMap<&str, &Arc<CatalogEntry>> = HashMap::with_capacity(self.apps.len());
        for app in &self.apps {
            if !app.id.is_empty() && (include_non_games || !app.is_hidden_non_game()) {
                by_id.insert(app.id.as_str(), app);
            }
        }

        let mut consumed: HashSet<&str> = HashSet::new();
        let mut out: Vec<GroupedEntry> = Vec::with_capacity(self.apps.len());

        // Map `title_id` -> `TitleGroup` so entries keep catalog order while
        // still merging siblings under their first appearance.
        let mut groups_by_id: HashMap<&str, &TitleGroup> =
            HashMap::with_capacity(self.titles.len());
        for group in &self.titles {
            if !group.id.is_empty() {
                groups_by_id.insert(group.id.as_str(), group);
            }
        }

        for app in &self.apps {
            if app.id.is_empty() || consumed.contains(app.id.as_str()) {
                continue;
            }
            if !include_non_games && app.is_hidden_non_game() {
                continue;
            }
            if let Some(title_id) = app.title.as_deref()
                && let Some(group) = groups_by_id.get(title_id)
            {
                let mut members: Vec<&Arc<CatalogEntry>> = group
                    .pc
                    .iter()
                    .filter_map(|id| by_id.get(id.as_str()).copied())
                    .filter(|entry| !consumed.contains(entry.id.as_str()))
                    .collect();
                if !members.iter().any(|m| m.id == app.id) {
                    members.push(app);
                }
                if members.len() > 1 {
                    let pick_id = group.pick_id();
                    let primary_idx = pick_id
                        .and_then(|pid| members.iter().position(|m| m.id == pid))
                        .unwrap_or_else(|| {
                            members
                                .iter()
                                .enumerate()
                                .max_by_key(|(_, m)| {
                                    (
                                        m.is_easy_setup(),
                                        m.downloads.unwrap_or(0),
                                        m.stars.unwrap_or(0),
                                    )
                                })
                                .map(|(i, _)| i)
                                .unwrap_or(0)
                        });
                    let primary = Arc::clone(members.remove(primary_idx));
                    consumed.insert(
                        by_id
                            .get(primary.id.as_str())
                            .map(|e| e.id.as_str())
                            .unwrap_or(""),
                    );
                    let mut alternatives = Vec::with_capacity(members.len());
                    for alt in members {
                        consumed.insert(alt.id.as_str());
                        alternatives.push(Arc::clone(alt));
                    }
                    let group_name = if group.name.trim().is_empty() {
                        primary.name.clone()
                    } else {
                        group.name.clone()
                    };
                    out.push(GroupedEntry {
                        primary,
                        group_name,
                        why: group.why.clone(),
                        alternatives,
                    });
                    continue;
                }
            }

            consumed.insert(app.id.as_str());
            out.push(GroupedEntry {
                group_name: app.name.clone(),
                primary: Arc::clone(app),
                why: None,
                alternatives: Vec::new(),
            });
        }

        out
    }

    /// Find an entry by id (case-sensitive match).
    pub fn find(&self, id: &str) -> Option<&CatalogEntry> {
        self.apps.iter().find(|a| a.id == id).map(Arc::as_ref)
    }

    /// Look up the display name for an origin id (`"n64"` -> `"Nintendo 64"`).
    pub fn origin_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.origins
            .iter()
            .find(|o| o.id.eq_ignore_ascii_case(id))
            .map(|o| o.name.as_str())
            .unwrap_or(id)
    }
}

fn non_empty(opt: Option<&str>) -> Option<&str> {
    opt.map(str::trim).filter(|s| !s.is_empty())
}

/// Parse a catalog JSON buffer, enforcing [`MAX_CATALOG_BYTES`].
pub fn parse_bytes(bytes: &[u8]) -> Result<Catalog> {
    if bytes.len() > MAX_CATALOG_BYTES {
        bail!(
            "Recomp catalog exceeds the {} MiB safety limit",
            MAX_CATALOG_BYTES / (1024 * 1024)
        );
    }
    serde_json::from_slice(bytes).context("could not parse the Recomp catalog JSON")
}

/// Deserialize `apps` directly into `Arc<CatalogEntry>` via a streaming
/// `SeqAccess` visitor so large catalogs avoid building an intermediate
/// `Vec<CatalogEntry>` alongside the raw JSON bytes and target `Vec<Arc<_>>`.
fn de_arc_entries<'de, D>(deserializer: D) -> std::result::Result<Vec<Arc<CatalogEntry>>, D::Error>
where
    D: Deserializer<'de>,
{
    struct ArcEntriesVisitor;

    impl<'de> serde::de::Visitor<'de> for ArcEntriesVisitor {
        type Value = Vec<Arc<CatalogEntry>>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a sequence of recomp catalog entries")
        }

        fn visit_seq<A>(self, mut seq: A) -> std::result::Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
            while let Some(entry) = seq.next_element::<CatalogEntry>()? {
                out.push(Arc::new(entry));
            }
            Ok(out)
        }
    }

    deserializer.deserialize_seq(ArcEntriesVisitor)
}

fn ser_arc_entries<S>(
    entries: &[Arc<CatalogEntry>],
    serializer: S,
) -> std::result::Result<S::Ok, S::Error>
where
    S: Serializer,
{
    use serde::ser::SerializeSeq as _;
    let mut seq = serializer.serialize_seq(Some(entries.len()))?;
    for entry in entries {
        seq.serialize_element(entry.as_ref())?;
    }
    seq.end()
}

/// Deserializer that tolerates integer, stringified integer, or null numbers.
fn opt_u64_lenient<'de, D>(deserializer: D) -> std::result::Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumOrStr {
        Num(u64),
        Float(f64),
        Str(String),
    }

    let value: Option<NumOrStr> = Option::deserialize(deserializer)?;
    Ok(match value {
        None => None,
        Some(NumOrStr::Num(n)) => Some(n),
        Some(NumOrStr::Float(f)) if f.is_finite() && f >= 0.0 => Some(f as u64),
        Some(NumOrStr::Float(_)) => None,
        Some(NumOrStr::Str(s)) => s.trim().parse::<u64>().ok(),
    })
}

/// Deserializer that keeps strings and drops any other JSON type to `None`,
/// so one entry with a stray boolean or number cannot fail the whole catalog.
fn opt_string_lenient<'de, D>(deserializer: D) -> std::result::Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(s) => Some(s),
        _ => None,
    })
}

/// Deserializer for `assets` that accepts a JSON object or PHP's `[]` empty array.
fn lenient_string_map<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, String>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    let mut out = BTreeMap::new();
    if let serde_json::Value::Object(map) = val {
        for (k, v) in map {
            if let serde_json::Value::String(s) = v {
                out.insert(k, s);
            }
        }
    }
    Ok(out)
}

/// Deserializer for `files` that accepts a JSON object or PHP's `[]` empty
/// array and skips non-object metadata fields inside `files`.
fn lenient_digest_map<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, FileDigest>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    let mut out = BTreeMap::new();
    if let serde_json::Value::Object(map) = val {
        for (k, v) in map {
            if v.is_object()
                && let Ok(digest) = serde_json::from_value::<FileDigest>(v)
            {
                out.insert(k, digest);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_competing_recomps_and_hides_non_games() {
        let json = br#"{
            "origins": [{"id": "n64", "name": "Nintendo 64"}],
            "titles": [
                {
                    "id": "oot",
                    "name": "Ocarina of Time",
                    "origin": "n64",
                    "pick": "pc:shipwright",
                    "why": "Easy Setup",
                    "pc": ["oot-alt", "shipwright"]
                }
            ],
            "apps": [
                {"id": "oot-alt", "name": "OoT Alt", "title": "oot", "origin": "n64", "repo": "a/b", "systems": ["windows"]},
                {"id": "shipwright", "name": "Ship of Harkinian", "title": "oot", "origin": "n64", "repo": "HarbourMasters/Shipwright", "systems": ["linux", "windows"]},
                {"id": "tool", "name": "Helper Tool", "origin": "n64", "repo": "c/d", "boot": {"kind": "not-a-game"}},
                {"id": "src", "name": "Source Only", "origin": "n64", "repo": "e/f", "boot": {"kind": "source"}}
            ]
        }"#;
        let catalog = parse_bytes(json).unwrap();
        let grouped = catalog.grouped_entries(false);
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].primary.id, "shipwright");
        assert_eq!(grouped[0].group_name, "Ocarina of Time");
        assert_eq!(grouped[0].why.as_deref(), Some("Easy Setup"));
        assert_eq!(grouped[0].alternatives.len(), 1);
        assert_eq!(grouped[0].alternatives[0].id, "oot-alt");
        assert_eq!(catalog.origin_name("n64"), "Nintendo 64");

        let with_non_games = catalog.grouped_entries(true);
        assert_eq!(with_non_games.len(), 3);
    }

    #[test]
    fn tolerates_non_string_server_field() {
        let json = br#"{
            "apps": [
                {"id": "flagged", "name": "Flagged", "repo": "a/b", "server": true},
                {"id": "hosted", "name": "Hosted", "repo": "c/d", "server": "codeberg.org"}
            ]
        }"#;
        let catalog = parse_bytes(json).unwrap();
        assert_eq!(catalog.apps[0].server, None);
        assert_eq!(catalog.apps[0].github_repo(), Some(("a", "b")));
        assert_eq!(catalog.apps[1].server.as_deref(), Some("codeberg.org"));
    }

    #[test]
    fn parses_github_and_gitlab_repos() {
        let gh = CatalogEntry {
            repo: Some("Zelda64Recomp/Zelda64Recomp".into()),
            ..Default::default()
        };
        assert_eq!(gh.github_repo(), Some(("Zelda64Recomp", "Zelda64Recomp")));
        assert_eq!(
            gh.repo_url().as_deref(),
            Some("https://github.com/Zelda64Recomp/Zelda64Recomp")
        );

        let gl = CatalogEntry {
            gitlab: Some("team/port".into()),
            ..Default::default()
        };
        assert_eq!(gl.github_repo(), None);
        assert_eq!(
            gl.repo_url().as_deref(),
            Some("https://gitlab.com/team/port")
        );
    }

    #[test]
    fn tolerates_php_empty_arrays_and_mixed_files_entries() {
        let json = br#"{
            "origins": [{"id": "wii", "name": "Wii"}],
            "apps": [
                {
                    "id": "soon-game",
                    "name": "Upcoming Port",
                    "origin": "wii",
                    "soon": true,
                    "assets": [],
                    "files": []
                },
                {
                    "id": "real-game",
                    "name": "Real Port",
                    "origin": "wii",
                    "size": "45 MB",
                    "assets": {"linux": "real-*.AppImage"},
                    "files": {
                        "linux": {"name": "real-1.0.AppImage", "sha256": "abc", "scan": "green"},
                        "count": 1,
                        "extra": ["ignored"]
                    }
                }
            ]
        }"#;
        let catalog = parse_bytes(json).unwrap();
        assert_eq!(catalog.apps.len(), 2);
        let grouped = catalog.grouped_entries(false);
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].primary.id, "real-game");
        assert!(
            Arc::ptr_eq(&grouped[0].primary, &catalog.apps[1]),
            "grouped_entries must share Arc<CatalogEntry> without deep-cloning"
        );
        assert_eq!(
            grouped[0].primary.files["linux"].sha256.as_deref(),
            Some("abc")
        );
    }

    #[test]
    fn de_arc_entries_streams_empty_and_multiple_entries_with_roundtrip() {
        let empty = parse_bytes(br#"{"apps": []}"#).unwrap();
        assert!(empty.apps.is_empty());

        let json = br#"{
            "catalogVersion": 1,
            "apps": [
                {"id": "a", "name": "Alpha", "origin": "n64"},
                {"id": "b", "name": "Beta", "origin": "ps2", "stars": 42}
            ]
        }"#;
        let parsed = parse_bytes(json).unwrap();
        assert_eq!(parsed.apps.len(), 2);
        assert_eq!(parsed.apps[0].id, "a");
        assert_eq!(parsed.apps[1].id, "b");
        assert_eq!(parsed.apps[1].stars, Some(42));

        let encoded = serde_json::to_vec(&parsed).unwrap();
        let reparsed = parse_bytes(&encoded).unwrap();
        assert_eq!(reparsed.apps.len(), 2);
        assert_eq!(reparsed.apps[0].name, "Alpha");
        assert_eq!(reparsed.apps[1].name, "Beta");
    }
}

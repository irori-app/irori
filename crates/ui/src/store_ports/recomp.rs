//! Narrow PC Recompilations capability port (catalog, BYOD setup, copy
//! detection, and executable picker).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameInfo, InstallPlatform, Runner};

/// Default catalog URL for PC recompilations.
pub const DEFAULT_CATALOG_URL: &str = "https://recomplauncher.com/pc-catalog.json";

/// Community catalog feed providing a recompilation entry or build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogWarning {
    pub source: CatalogSource,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogBuildOption {
    pub source: CatalogSource,
    pub platform: InstallPlatform,
    pub version: String,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalRecomp {
    pub key: String,
    pub launcher: CatalogSource,
    pub title: String,
    pub version: String,
    pub folder: PathBuf,
    pub played_secs: u64,
    pub dismissed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedExternalRecomp {
    pub app_name: String,
    pub title: String,
    pub platform: InstallPlatform,
    pub prefix: Option<PathBuf>,
    pub played_secs: u64,
    pub last_played: i64,
    pub sessions: Vec<(i64, u64)>,
}

/// Format a host filesystem path for either native execution or Wine (`Z:\...`).
pub fn format_path_for_target(path: &Path, uses_wine: bool) -> String {
    let raw = path.to_string_lossy();
    if uses_wine && !cfg!(windows) {
        format!("Z:{}", raw.replace('/', "\\"))
    } else {
        raw.into_owned()
    }
}

/// How the player's own ROM, ISO, or game folder is handed to the port.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileMode {
    None,
    SelfManaged,
    Folder,
    Flag,
    Env,
    Setup,
    #[default]
    Unknown,
}

/// Typed launch error classification from `RecompStore::launch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecompLaunchError {
    FilesMissing,
    ExecutableMissing,
}

/// BYOD setup state for an installed recompilation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ByodState {
    #[default]
    NotNeeded,
    Pending,
    Linked {
        source: String,
        relative_target: Option<String>,
    },
}

/// Summary of a port's BYOD, first-run, and catalog status for UI views.
#[derive(Debug, Clone)]
pub struct RecompStatus {
    pub app_name: String,
    pub title: String,
    pub game_name: Option<String>,
    pub origin: Option<String>,
    pub port_author: Option<String>,
    pub license: Option<String>,
    pub series: Option<String>,
    pub stars: Option<u64>,
    pub downloads: Option<u64>,
    pub repo_url: Option<String>,
    pub igdb_score: Option<(u8, Option<String>)>,
    pub steam_deck_supported: bool,
    pub handheld_reports: Option<u64>,
    pub install_path: String,
    pub file_mode: FileMode,
    pub accepts: Option<String>,
    pub requirement: Option<String>,
    pub player_note: Option<String>,
    pub byod: ByodState,
    pub first_run_shown: bool,
    pub uses_wine: bool,
    pub has_executable: bool,
}

/// One candidate ROM, ISO, or game folder found in local folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomCandidate {
    pub path: PathBuf,
    pub label: String,
    pub from_emulation: bool,
    pub exact_match: bool,
}

/// Query describing one catalog entry during local copy detection.
#[derive(Debug, Clone)]
pub struct CopyScanQuery {
    pub id: String,
    pub origin: Option<String>,
    pub title: String,
    pub game: Option<String>,
}

/// Compact snapshot of an installed PC game used to match PC source ports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPcGame {
    pub runner: Runner,
    pub title: String,
    pub alt_titles: Vec<String>,
    pub install_path: PathBuf,
}

impl InstalledPcGame {
    pub fn from_game_info(game: &GameInfo) -> Option<Self> {
        let runner = game.runner();
        let install = game.install.as_ref()?;
        let raw_path = install.install_path.trim();
        if !game.is_installed
            || game.is_dlc
            || install.is_dlc
            || raw_path.is_empty()
            || matches!(runner, Runner::Recomp | Runner::Emulation | Runner::Psn)
        {
            return None;
        }
        Some(Self {
            runner,
            title: game.title.clone(),
            alt_titles: game.alt_titles.clone(),
            install_path: PathBuf::from(raw_path),
        })
    }

    pub fn collect_from_library<'a>(
        games: impl IntoIterator<Item = &'a Arc<GameInfo>>,
    ) -> Vec<Self> {
        games
            .into_iter()
            .filter_map(|g| Self::from_game_info(g))
            .collect()
    }
}

/// Concrete origin of a locally detected game copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectedSource {
    RomFile(String),
    RomDump,
    StoreInstall(Runner),
}

impl DetectedSource {
    pub fn short_label(&self) -> String {
        match self {
            Self::RomFile(e) if e.is_empty() => "ROM".into(),
            Self::RomFile(e) => e.to_ascii_uppercase(),
            Self::RomDump => "Dump".into(),
            Self::StoreInstall(runner) => match runner {
                Runner::Steam => "Steam".to_owned(),
                Runner::Gog => "GOG".to_owned(),
                Runner::Legendary => "Epic".to_owned(),
                Runner::Nile => "Amazon".to_owned(),
                Runner::Zoom => "ZOOM".to_owned(),
                Runner::Itch => "itch.io".to_owned(),
                Runner::GameJolt => "Game Jolt".to_owned(),
                Runner::Xbox => "Xbox".to_owned(),
                Runner::BattleNet => "Battle.net".to_owned(),
                Runner::Sideload
                | Runner::Launchers
                | Runner::Emulation
                | Runner::Recomp
                | Runner::Psn => "Local".to_owned(),
                Runner::Extension(_) => runner.short_name().to_owned(),
            },
        }
    }
}

/// Locally detected copy of a game required by a Recomp catalog entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedCopy {
    pub source: DetectedSource,
    pub path: PathBuf,
}

impl DetectedCopy {
    pub fn source_badge(&self) -> String {
        self.source.short_label()
    }
}

/// Console or platform origin listed in the Recomp catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin {
    pub id: String,
    pub name: String,
}

/// Structured game-level metadata attached to a catalog entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AboutInfo {
    pub summary: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub released: Option<String>,
    pub genres: Vec<String>,
    pub modes: Vec<String>,
    pub rating: Option<u64>,
    pub series: Option<String>,
    pub url: Option<String>,
}

/// Community handheld compatibility summary attached to a catalog entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandheldInfo {
    pub ok: bool,
    pub devices: Vec<String>,
    pub reports: Option<u64>,
}

/// One recompilation project entry in the catalog.
#[derive(Debug, Clone, Default)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub game: Option<String>,
    pub title: Option<String>,
    pub origin: Option<String>,
    pub repo: Option<String>,
    pub gitlab: Option<String>,
    pub server: Option<String>,
    pub version: Option<String>,
    pub tag: Option<String>,
    pub released: Option<String>,
    pub size: Option<u64>,
    pub downloads: Option<u64>,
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
    pub assets: BTreeMap<String, String>,
    pub features: Vec<String>,
    pub tags: Vec<String>,
    pub license: Option<String>,
    pub genre: Option<String>,
    pub soon: bool,
    pub about: Option<AboutInfo>,
    pub handheld: Option<HandheldInfo>,
    pub file_mode: FileMode,
    pub easy_setup: bool,
    pub requirement_text: Option<String>,
    pub player_note: Option<String>,
    pub repo_url: Option<String>,
    pub builds: Vec<CatalogBuildOption>,
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

impl CatalogEntry {
    pub fn repo_url(&self) -> Option<String> {
        if let Some(url) = non_empty(self.repo_url.as_deref()) {
            return Some(url.to_owned());
        }
        if let Some(gl) = non_empty(self.gitlab.as_deref()) {
            return Some(format!("https://gitlab.com/{}", gl.trim_start_matches('/')));
        }
        if let (Some(server), Some(repo)) = (
            non_empty(self.server.as_deref()),
            non_empty(self.repo.as_deref()),
        ) {
            let host = server
                .strip_prefix("https://")
                .or_else(|| server.strip_prefix("http://"))
                .unwrap_or(server)
                .trim_end_matches('/');
            return Some(format!("https://{host}/{}", repo.trim_start_matches('/')));
        }
        if self.gitlab.is_some() || self.server.is_some() {
            return None;
        }
        let raw = non_empty(self.repo.as_deref())?;
        let trimmed = raw
            .strip_prefix("https://github.com/")
            .or_else(|| raw.strip_prefix("http://github.com/"))
            .unwrap_or(raw)
            .trim_end_matches('/');
        let (owner, name) = trimmed.split_once('/')?;
        if owner.is_empty() || name.is_empty() || name.contains('/') {
            return None;
        }
        Some(format!("https://github.com/{owner}/{name}"))
    }

    pub fn supports_system(&self, system: &str) -> bool {
        self.systems.iter().any(|s| s.eq_ignore_ascii_case(system))
            || self.assets.keys().any(|k| k.eq_ignore_ascii_case(system))
    }

    pub fn is_easy_setup(&self) -> bool {
        self.easy_setup
            || matches!(
                self.file_mode,
                FileMode::Folder | FileMode::Flag | FileMode::Env | FileMode::None
            )
    }

    pub fn file_mode(&self) -> FileMode {
        self.file_mode
    }

    pub fn best_description(&self) -> Option<&str> {
        non_empty(self.description.as_deref())
            .or_else(|| non_empty(self.blurb.as_deref()))
            .or_else(|| non_empty(self.about.as_ref().and_then(|a| a.summary.as_deref())))
    }

    pub fn best_blurb(&self) -> Option<&str> {
        non_empty(self.blurb.as_deref())
            .or_else(|| non_empty(self.description.as_deref()))
            .or_else(|| non_empty(self.about.as_ref().and_then(|a| a.summary.as_deref())))
    }

    pub fn requirement_text(&self) -> Option<&str> {
        non_empty(self.requirement_text.as_deref()).or_else(|| non_empty(self.needs.as_deref()))
    }

    pub fn supports_steam_deck(&self) -> bool {
        self.handheld.as_ref().is_some_and(|h| {
            h.ok && h
                .devices
                .iter()
                .any(|d| d.eq_ignore_ascii_case("steam deck"))
        })
    }
}

/// A title card in the storefront: one recommended entry plus alternatives.
#[derive(Debug, Clone)]
pub struct GroupedEntry {
    pub primary: Arc<CatalogEntry>,
    pub group_name: String,
    pub why: Option<String>,
    pub alternatives: Vec<Arc<CatalogEntry>>,
}

/// Pre-grouped catalog snapshot handed to the Recomp storefront UI.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub origins: Vec<Origin>,
    pub grouped_games: Vec<GroupedEntry>,
    pub coming_soon: Vec<GroupedEntry>,
    pub warnings: Vec<CatalogWarning>,
}

impl Catalog {
    pub fn grouped_entries(&self) -> Vec<GroupedEntry> {
        self.grouped_games.clone()
    }

    pub fn coming_soon_entries(&self) -> Vec<GroupedEntry> {
        self.coming_soon.clone()
    }
}

/// Capability trait exposing PC recompilations catalog, BYOD setup, and local
/// copy scanning without depending on `irori-recomp` or `irori-recomp-api`.
#[irori_core::async_trait]
pub trait RecompPort: Send + Sync {
    fn catalog_snapshot(&self) -> Option<Arc<Catalog>>;
    fn clear_catalog_cache(&self);
    async fn refresh_catalog(&self, force: bool) -> Result<Arc<Catalog>>;
    fn set_preferred_source(&self, app: &str, source: CatalogSource);

    fn recomp_status(&self, app: &str) -> Option<RecompStatus>;
    fn pending_setup_apps(&self) -> HashSet<String>;
    fn install_dir(&self, app: &str) -> Option<PathBuf>;
    fn classify_launch_error(&self, err: &anyhow::Error) -> Option<RecompLaunchError>;

    async fn configure_byod(&self, app: &str, source: PathBuf) -> Result<ByodState>;
    async fn mark_first_run_shown(&self, app: &str) -> Result<()>;
    async fn list_installed_executables(&self, app: &str) -> Vec<PathBuf>;
    async fn set_executable(&self, app: &str, executable: String) -> Result<()>;
    async fn suggest_copies(&self, app: &str, pc_games: Vec<InstalledPcGame>) -> Vec<RomCandidate>;
    async fn discover_unlinked_rom_folders(&self) -> Vec<PathBuf>;
    async fn scan_detected_copies(
        &self,
        queries: Vec<CopyScanQuery>,
        pc_games: Vec<InstalledPcGame>,
    ) -> HashMap<String, DetectedCopy>;
    async fn discover_external_recomps(&self) -> Vec<ExternalRecomp>;
    async fn import_external_recomp(&self, key: &str) -> Result<ImportedExternalRecomp>;
    async fn dismiss_external_recomps(&self, keys: Vec<String>) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_url_matches_recomp_api_precedence_and_empty_host_guard() {
        let gh = CatalogEntry {
            repo: Some("owner/project".into()),
            ..Default::default()
        };
        assert_eq!(
            gh.repo_url().as_deref(),
            Some("https://github.com/owner/project")
        );

        let gl = CatalogEntry {
            gitlab: Some("/group/proj".into()),
            repo: Some("ignored/repo".into()),
            ..Default::default()
        };
        assert_eq!(
            gl.repo_url().as_deref(),
            Some("https://gitlab.com/group/proj")
        );

        let custom = CatalogEntry {
            server: Some("https://codeberg.org/".into()),
            repo: Some("/owner/proj".into()),
            ..Default::default()
        };
        assert_eq!(
            custom.repo_url().as_deref(),
            Some("https://codeberg.org/owner/proj")
        );

        // Regression test: an empty gitlab/server must not fabricate a GitHub URL.
        let empty_gitlab = CatalogEntry {
            gitlab: Some("   ".into()),
            repo: Some("owner/project".into()),
            ..Default::default()
        };
        assert_eq!(empty_gitlab.repo_url(), None);

        let empty_server = CatalogEntry {
            server: Some(String::new()),
            repo: Some("owner/project".into()),
            ..Default::default()
        };
        assert_eq!(empty_server.repo_url(), None);

        // Regression test: whitespace-only precomputed `repo_url` must fall through cleanly.
        let blank_precomputed = CatalogEntry {
            repo_url: Some("   ".into()),
            repo: Some("owner/project".into()),
            ..Default::default()
        };
        assert_eq!(
            blank_precomputed.repo_url().as_deref(),
            Some("https://github.com/owner/project")
        );
    }

    #[test]
    fn format_path_for_target_and_source_badges() {
        let p = Path::new("/games/mario.z64");
        assert_eq!(format_path_for_target(p, false), "/games/mario.z64");
        if cfg!(windows) {
            assert_eq!(format_path_for_target(p, true), "/games/mario.z64");
        } else {
            assert_eq!(format_path_for_target(p, true), r"Z:\games\mario.z64");
        }

        assert_eq!(DetectedSource::RomFile("z64".into()).short_label(), "Z64");
        assert_eq!(DetectedSource::RomFile(String::new()).short_label(), "ROM");
        assert_eq!(DetectedSource::RomDump.short_label(), "Dump");
        assert_eq!(
            DetectedSource::StoreInstall(Runner::Steam).short_label(),
            "Steam"
        );
    }
}

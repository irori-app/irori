//! Persistent state, filesystem layout, and `GameInfo` conversions for `RecompStore`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use irori_core::{GameInfo, InstallPlatform, InstalledInfo, Paths, Runner};
use irori_recomp_api::{BootSpec, CatalogEntry, CatalogSource, FileMode, StartIs};
use serde::{Deserialize, Serialize};

use crate::metadata;

/// Filesystem and endpoint layout (customizable for offline tests).
#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub config: PathBuf,
    pub cache: PathBuf,
    pub data: PathBuf,
    /// Optional RecompLauncher catalog URL override for tests.
    pub catalog_url: Option<String>,
    /// Optional Quiver API base URL override for tests (`Some("")` disables Quiver).
    pub quiver_api_url: Option<String>,
    /// Optional GitHub API base override (e.g. `http://127.0.0.1:PORT`) for tests.
    pub github_api_base: Option<String>,
    /// Optional external launcher data directories override for tests.
    pub external_launcher_dirs: Option<Vec<(CatalogSource, PathBuf)>>,
}

impl Layout {
    pub fn default_paths() -> Self {
        let paths = Paths::get();
        Self {
            config: paths.store_config_dir(&Runner::Recomp),
            cache: paths.store_cache_dir(&Runner::Recomp),
            data: paths.data.join("recomp-data"),
            catalog_url: None,
            quiver_api_url: None,
            github_api_base: None,
            external_launcher_dirs: None,
        }
    }

    pub fn installed_file(&self) -> PathBuf {
        self.config.join("installed.json")
    }

    pub fn dismissed_imports_file(&self) -> PathBuf {
        self.config.join("dismissed-imports.json")
    }

    pub fn manifest_file(&self, app: &str) -> PathBuf {
        irori_core_io::store_helpers::sanitized_file(&self.config.join("manifests"), app, "json")
    }

    pub fn catalog_file(&self) -> PathBuf {
        self.cache.join("catalog.json")
    }

    pub fn catalog_tag_file(&self) -> PathBuf {
        self.cache.join("catalog.tag.json")
    }

    pub fn quiver_catalog_file(&self) -> PathBuf {
        self.cache.join("quiver-catalog.json")
    }

    pub fn quiver_release_cache_file(&self, slug: &str) -> PathBuf {
        let key = irori_core::paths::sanitize(slug);
        self.cache
            .join("quiver-releases")
            .join(format!("{key}.json"))
    }

    pub fn release_cache_file(&self, owner: &str, repo: &str) -> PathBuf {
        let key = irori_core::paths::sanitize(&format!("{owner}__{repo}"));
        self.cache.join("releases").join(format!("{key}.json"))
    }

    pub fn github_state_file(&self) -> PathBuf {
        self.cache.join("github-rate.json")
    }

    /// Persistent per-port data directory (`<data>/recomp-data/<app>`), kept
    /// outside the volatile release folder so saves/mods survive updates and
    /// default uninstalls.
    pub fn app_data_dir(&self, app: &str) -> PathBuf {
        self.data.join(irori_core::paths::sanitize(app))
    }

    pub fn preserved_dir(&self, app: &str) -> PathBuf {
        self.app_data_dir(app).join("preserved")
    }
}

/// Mechanism used to bind a player's original ROM, ISO, or game folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Symlink,
    HardLink,
    Junction,
    Copy,
    FlagOrEnv,
}

/// BYOD setup state for an installed recompilation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ByodState {
    #[default]
    NotNeeded,
    Pending,
    Linked {
        /// User's original ROM, ISO, or folder path (never modified or deleted).
        source: String,
        /// Relative path inside `install_path` when placed in-folder.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relative_target: Option<String>,
        link_kind: LinkKind,
    },
}

/// List of relative paths installed from a release archive together with their
/// original SHA-256 hashes (or symlink targets) so updates and uninstalls can
/// preserve both player-created files and shipped defaults edited by the user.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReleaseManifest {
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub file_hashes: BTreeMap<String, String>,
}

/// Metadata tracking an installation imported from RecompLauncher or Quiver Launcher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BroughtRecord {
    pub launcher: CatalogSource,
    pub data_dir: PathBuf,
    pub external_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<PathBuf>,
    /// True once Irori has updated this folder in-place and taken over ownership.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub handed_over: bool,
}

impl Default for BroughtRecord {
    fn default() -> Self {
        Self {
            launcher: CatalogSource::RecompLauncher,
            data_dir: PathBuf::new(),
            external_id: String::new(),
            prefix: None,
            handed_over: false,
        }
    }
}

fn default_true() -> bool {
    true
}

/// One installed (or kept-uninstalled) recompilation persisted in `installed.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct InstalledRecord {
    /// Whether the port is currently installed on disk (`false` when kept in
    /// the library as uninstalled after uninstalling).
    #[serde(default = "default_true")]
    pub installed: bool,
    pub title: String,
    pub origin: Option<String>,
    pub repo: Option<String>,
    pub store_url: Option<String>,
    pub version: String,
    pub tag: String,
    pub asset_name: String,
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_source: Option<CatalogSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiver_slug: Option<String>,
    /// Version advertised by the catalog at install time (when Quiver served a
    /// newer verified release than the cached catalog snapshot).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brought: Option<BroughtRecord>,
    pub platform: InstallPlatform,
    pub install_path: String,
    pub executable: String,
    #[serde(
        default,
        skip_serializing_if = "irori_core::ExecutableSource::is_unknown"
    )]
    pub executable_source: irori_core::ExecutableSource,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable_ambiguous: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable_user_chosen: bool,
    pub size: u64,
    pub art_cover: Option<String>,
    pub art_background: Option<String>,
    pub art_logo: Option<String>,
    pub needs: Option<String>,
    pub player_note: Option<String>,
    pub boot: Option<BootSpec>,
    pub byod: ByodState,
    pub first_run_shown: bool,
    pub pinned_version: bool,
}

impl Default for InstalledRecord {
    fn default() -> Self {
        Self {
            installed: true,
            title: String::new(),
            origin: None,
            repo: None,
            store_url: None,
            version: String::new(),
            tag: String::new(),
            asset_name: String::new(),
            sha256: None,
            catalog_source: None,
            quiver_slug: None,
            listed_version: None,
            brought: None,
            platform: InstallPlatform::default(),
            install_path: String::new(),
            executable: String::new(),
            executable_source: irori_core::ExecutableSource::default(),
            executable_ambiguous: false,
            executable_user_chosen: false,
            size: 0,
            art_cover: None,
            art_background: None,
            art_logo: None,
            needs: None,
            player_note: None,
            boot: None,
            byod: ByodState::default(),
            first_run_shown: false,
            pinned_version: false,
        }
    }
}

impl InstalledRecord {
    /// Whether this installation is still managed by an external launcher
    /// (RecompLauncher or Quiver) and has not yet been handed over to Irori.
    pub fn kept_by_external(&self) -> Option<&BroughtRecord> {
        self.brought.as_ref().filter(|b| !b.handed_over)
    }

    pub fn effective_source(&self) -> CatalogSource {
        self.catalog_source.unwrap_or_else(|| {
            if self.quiver_slug.is_some() {
                CatalogSource::Quiver
            } else {
                CatalogSource::RecompLauncher
            }
        })
    }

    pub fn resolved_store_prefix(&self) -> Option<String> {
        if let Some(prefix) = self
            .kept_by_external()
            .and_then(|b| b.prefix.as_deref())
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty())
        {
            return Some(prefix);
        }
        if let ByodState::Linked { source, .. } = &self.byod
            && let Some(prefix) = steam_prefix_for_path(Path::new(source))
        {
            return Some(prefix.to_string_lossy().into_owned());
        }
        if self.platform == InstallPlatform::Windows
            && !self.install_path.trim().is_empty()
            && let Some(prefix) = steam_prefix_for_path(Path::new(&self.install_path))
        {
            return Some(prefix.to_string_lossy().into_owned());
        }
        None
    }

    pub fn to_installed_info(&self) -> InstalledInfo {
        InstalledInfo {
            install_path: self.install_path.clone(),
            executable: self.executable.clone(),
            executable_source: self.executable_source,
            executable_ambiguous: self.executable_ambiguous,
            executable_user_chosen: self.executable_user_chosen,
            version: self.version.clone(),
            platform: self.platform,
            install_size: if self.size > 0 {
                irori_core::util::format_bytes(self.size)
            } else {
                String::new()
            },
            install_size_bytes: self.size,
            pinned_version: self.pinned_version,
            store_prefix: self.resolved_store_prefix(),
            ..Default::default()
        }
    }

    pub fn resolve(&self, rel: &str) -> PathBuf {
        irori_core_io::store_helpers::resolve_in_install(&self.install_path, rel)
            .unwrap_or_else(|| Path::new(&self.install_path).join(rel))
    }

    pub fn executable_path(&self) -> Option<PathBuf> {
        irori_core_io::store_helpers::resolve_in_install(&self.install_path, &self.executable)
    }

    pub fn needs_handoff(&self) -> bool {
        self.boot
            .as_ref()
            .and_then(|b| b.start_is)
            .is_some_and(|s| s == StartIs::Launcher)
    }

    pub fn file_mode(&self) -> FileMode {
        self.boot
            .as_ref()
            .and_then(|b| b.files.as_ref())
            .map(|f| f.how)
            .unwrap_or(FileMode::Unknown)
    }

    pub fn requirement_text(&self) -> Option<&str> {
        self.boot
            .as_ref()
            .and_then(|b| b.files.as_ref())
            .and_then(|f| f.what.as_deref())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.needs.as_deref().filter(|s| !s.trim().is_empty()))
    }

    pub fn to_game_info(&self, app_name: &str, entry: Option<&CatalogEntry>) -> GameInfo {
        let genres = entry.map(metadata::entry_genres).unwrap_or_default();
        let tags = entry
            .map(|e| metadata::entry_tags(e, &genres))
            .unwrap_or_default();
        let platforms = entry
            .map(|e| metadata::entry_platforms(e, Some(self.platform)))
            .unwrap_or_else(|| vec![self.platform]);
        let latest = entry
            .and_then(|e| metadata::clean_opt(&e.tag).or_else(|| metadata::clean_opt(&e.version)));
        GameInfo {
            runner: Some(Runner::Recomp),
            app_name: app_name.to_string(),
            title: self.title.clone(),
            alt_titles: entry
                .map(|e| metadata::entry_alt_titles(&self.title, e))
                .unwrap_or_default(),
            developer: entry.and_then(metadata::entry_developer),
            publisher: entry.and_then(metadata::entry_publisher),
            description: entry.and_then(|e| e.best_blurb().map(str::to_owned)),
            store_url: self
                .store_url
                .clone()
                .or_else(|| entry.and_then(CatalogEntry::repo_url)),
            art_cover: self
                .art_cover
                .clone()
                .or_else(|| entry.and_then(|e| metadata::clean_opt(&e.cover))),
            art_background: self
                .art_background
                .clone()
                .or_else(|| entry.and_then(|e| metadata::clean_opt(&e.hero))),
            art_logo: self
                .art_logo
                .clone()
                .or_else(|| entry.and_then(|e| metadata::clean_opt(&e.logo))),
            art_icon: entry.and_then(|e| metadata::clean_opt(&e.icon)),
            is_installed: self.installed,
            install: self.installed.then(|| self.to_installed_info()),
            installable: true,
            can_run_offline: true,
            is_linux_native: self.platform == InstallPlatform::Linux
                || entry.is_some_and(|e| e.supports_system("linux")),
            is_mac_native: self.platform == InstallPlatform::Mac
                || entry.is_some_and(|e| e.supports_system("macos")),
            platforms,
            version: latest.or_else(|| Some(self.version.clone())),
            genres,
            release_date: entry.and_then(metadata::entry_release_date),
            rating: entry.and_then(metadata::entry_rating),
            game_modes: entry.map(metadata::entry_game_modes).unwrap_or_default(),
            system: self
                .origin
                .clone()
                .or_else(|| entry.and_then(|e| metadata::clean_opt(&e.origin))),
            tags,
            ..Default::default()
        }
        .finalize()
    }
}

/// Convert a catalog entry into a `GameInfo` so `Backend::game(&id)` and
/// `InstallSheet` can work directly on uninstalled catalog items without
/// placing them in the user's library grid.
pub fn catalog_game_info(entry: &CatalogEntry, installed: Option<&InstalledRecord>) -> GameInfo {
    let platforms = metadata::entry_platforms(entry, installed.map(|r| r.platform));
    let title = if entry.name.trim().is_empty() {
        entry.id.clone()
    } else {
        entry.name.clone()
    };
    let genres = metadata::entry_genres(entry);
    let tags = metadata::entry_tags(entry, &genres);
    let active = installed.filter(|r| r.installed);
    GameInfo {
        runner: Some(Runner::Recomp),
        app_name: entry.id.clone(),
        alt_titles: metadata::entry_alt_titles(&title, entry),
        title,
        developer: metadata::entry_developer(entry),
        publisher: metadata::entry_publisher(entry),
        description: entry.best_blurb().map(str::to_owned),
        store_url: entry.repo_url(),
        art_cover: metadata::clean_opt(&entry.cover),
        art_background: metadata::clean_opt(&entry.hero),
        art_logo: metadata::clean_opt(&entry.logo),
        art_icon: metadata::clean_opt(&entry.icon),
        is_installed: active.is_some(),
        install: active.map(InstalledRecord::to_installed_info),
        installable: !platforms.is_empty()
            && (entry.github_repo().is_some()
                || entry
                    .quiver
                    .as_ref()
                    .is_some_and(|q| !q.installable_systems.is_empty())),
        can_run_offline: true,
        is_linux_native: entry.supports_system("linux"),
        is_mac_native: entry.supports_system("macos"),
        platforms,
        version: metadata::clean_opt(&entry.tag).or_else(|| metadata::clean_opt(&entry.version)),
        genres,
        release_date: metadata::entry_release_date(entry),
        rating: metadata::entry_rating(entry),
        game_modes: metadata::entry_game_modes(entry),
        system: metadata::clean_opt(&entry.origin),
        tags,
        ..Default::default()
    }
    .finalize()
}

pub type InstalledMap = BTreeMap<String, InstalledRecord>;

fn is_appmanifest_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("appmanifest_") && lower.ends_with(".acf")
}

fn has_any_appmanifest(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries
        .flatten()
        .any(|e| e.file_name().to_str().is_some_and(is_appmanifest_filename))
}

fn is_steamapps_dir(dir: &Path) -> bool {
    dir.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("steamapps"))
        || (dir.join("compatdata").is_dir() && has_any_appmanifest(dir))
}

/// Walk ancestors of `path` to locate `<steamapps>/common/<installdir>`.
fn find_steam_common_install(path: &Path) -> Option<(&Path, &str)> {
    for ancestor in path.ancestors() {
        let Some(install_dir) = ancestor
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(common_dir) = ancestor.parent() else {
            continue;
        };
        let is_common = common_dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("common"));
        if !is_common {
            continue;
        }
        let Some(steamapps_dir) = common_dir.parent() else {
            continue;
        };
        if is_steamapps_dir(steamapps_dir) {
            return Some((steamapps_dir, install_dir));
        }
    }
    None
}

fn find_steam_appid_for_installdir(steamapps_dir: &Path, install_dir: &str) -> Option<String> {
    let entries = std::fs::read_dir(steamapps_dir).ok()?;
    let mut manifests: Vec<PathBuf> = entries
        .flatten()
        .filter_map(|entry| {
            let is_manifest = entry
                .file_name()
                .to_str()
                .is_some_and(is_appmanifest_filename);
            is_manifest.then(|| entry.path())
        })
        .collect();
    irori_core::util::sort_by_key(&mut manifests, |p| {
        p.file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
    });

    for manifest_path in manifests {
        let Ok(text) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        let doc = irori_runtime::vdf::parse(&text);
        let Some(state) = doc.get("AppState") else {
            continue;
        };
        let Some(manifest_dir) = state
            .get("installdir")
            .and_then(irori_runtime::vdf::Vdf::as_str)
            .map(str::trim)
            .filter(|d| !d.is_empty())
        else {
            continue;
        };
        if !manifest_dir.eq_ignore_ascii_case(install_dir) {
            continue;
        }
        let app_id = state
            .get("appid")
            .and_then(irori_runtime::vdf::Vdf::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
            .map(str::to_owned)
            .or_else(|| {
                let lower = manifest_path.file_name()?.to_str()?.to_ascii_lowercase();
                let digits = lower.strip_prefix("appmanifest_")?.strip_suffix(".acf")?;
                (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
                    .then(|| digits.to_owned())
            });
        if let Some(id) = app_id {
            return Some(id);
        }
    }
    None
}

/// Resolve the existing Steam Proton/Wine prefix (`<steamapps>/compatdata/<appid>/pfx`,
/// falling back to `<steamapps>/compatdata/<appid>`) when `path` resides under
/// `<steamapps>/common/<installdir>` and a matching `appmanifest_*.acf` exists.
pub(crate) fn steam_prefix_for_path(path: &Path) -> Option<PathBuf> {
    let (steamapps_dir, install_dir) = find_steam_common_install(path)?;
    let app_id = find_steam_appid_for_installdir(steamapps_dir, install_dir)?;
    let compat_dir = steamapps_dir.join("compatdata").join(&app_id);
    let pfx_dir = compat_dir.join("pfx");
    if pfx_dir.is_dir() {
        Some(pfx_dir)
    } else if compat_dir.is_dir() {
        Some(compat_dir)
    } else {
        None
    }
}

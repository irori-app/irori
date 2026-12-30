//! Persistence and discovery of custom Aurelia Steam library roots outside
//! Steam's `libraryfolders.vdf`, plus recovery of legacy v1.6.8 Aurelia
//! installs under `defaultInstallPath/steamapps`.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use irori_core_io::json_store;
use irori_runtime::vdf;
use irori_settings_schema::AppSettings;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

use crate::SteamStore;

const CUSTOM_LIBRARIES_FILE: &str = "aurelia-libraries.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AureliaLibrariesFile {
    libraries: Vec<PathBuf>,
}

/// Synchronized state for custom Aurelia library roots persisted in
/// `aurelia-libraries.json`.
#[derive(Default)]
pub(crate) struct AureliaLibraries {
    /// Serializes read-modify-write operations on `aurelia-libraries.json`
    /// together with updates to `cached`, preventing lost updates when a
    /// background scan overlaps with an Aurelia install.
    file_lock: Mutex<()>,
    /// Memory cache of sanitized custom library roots for lock-free/disk-free
    /// snapshots.
    cached: RwLock<Vec<PathBuf>>,
}

impl AureliaLibraries {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Return a memory-only snapshot of known custom Aurelia library roots.
    pub(crate) fn snapshot(&self) -> Vec<PathBuf> {
        self.cached.read().clone()
    }

    /// Load persisted custom Aurelia library roots from
    /// `<config_root>/aurelia-libraries.json`, rejecting empty, relative, or
    /// `..` paths immediately.
    pub(crate) fn load(&self, config_root: &Path) {
        let _guard = self.file_lock.lock();
        let raw =
            json_store::read_or_default::<AureliaLibrariesFile>(&file_path(config_root)).libraries;
        let safe: Vec<PathBuf> = raw
            .into_iter()
            .filter(|p| is_safe_absolute_root(p))
            .collect();
        *self.cached.write() = safe;
    }

    /// Reload `aurelia-libraries.json` under `file_lock`, sanitize and prune
    /// stale or duplicate entries against `steam_libraries`, persist if
    /// changed, and update the memory cache.
    pub(crate) fn prune_and_save(
        &self,
        config_root: &Path,
        steam_libraries: &[PathBuf],
    ) -> Vec<PathBuf> {
        let _guard = self.file_lock.lock();
        let path = file_path(config_root);
        let raw = json_store::read_or_default::<AureliaLibrariesFile>(&path).libraries;
        let pruned = dedup_valid(raw.iter().cloned(), steam_libraries);
        if pruned != raw
            && let Err(e) = json_store::write(
                &path,
                &AureliaLibrariesFile {
                    libraries: pruned.clone(),
                },
            )
        {
            tracing::warn!("saving pruned Aurelia libraries: {e:#}");
        }
        *self.cached.write() = pruned.clone();
        pruned
    }

    /// Reload `aurelia-libraries.json` under `file_lock`, add sanitized
    /// `candidate` when it holds a valid `steamapps/` outside
    /// `steam_libraries`, persist if changed, and update the memory cache.
    pub(crate) fn record_custom_library(
        &self,
        config_root: &Path,
        steam_libraries: &[PathBuf],
        candidate: &Path,
    ) -> Vec<PathBuf> {
        let _guard = self.file_lock.lock();
        let path = file_path(config_root);
        let raw = json_store::read_or_default::<AureliaLibrariesFile>(&path).libraries;
        let Some(sanitized) = sanitize_library_root(candidate) else {
            let pruned = dedup_valid(raw.iter().cloned(), steam_libraries);
            *self.cached.write() = pruned.clone();
            return pruned;
        };
        let updated = dedup_valid(
            raw.iter().cloned().chain(std::iter::once(sanitized)),
            steam_libraries,
        );
        if updated != raw
            && let Err(e) = json_store::write(
                &path,
                &AureliaLibrariesFile {
                    libraries: updated.clone(),
                },
            )
        {
            tracing::warn!(
                "saving Aurelia custom library {}: {e:#}",
                candidate.display()
            );
        }
        *self.cached.write() = updated.clone();
        updated
    }
}

fn file_path(config_root: &Path) -> PathBuf {
    config_root.join(CUSTOM_LIBRARIES_FILE)
}

fn is_safe_absolute_root(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path.is_absolute()
        && !path.components().any(|c| matches!(c, Component::ParentDir))
}

fn normalize_canonical(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str()
            && let Some(rest) = s.strip_prefix(r"\\?\")
            && !rest.starts_with("UNC\\")
        {
            return PathBuf::from(rest);
        }
    }
    path
}

/// Validate and canonicalize a candidate Steam library root.
///
/// Rejects empty paths, relative paths, paths containing `..` (`ParentDir`),
/// missing `steamapps/` directories, and symlinked `steamapps/` directories
/// that escape outside the library root.
pub(crate) fn sanitize_library_root(path: &Path) -> Option<PathBuf> {
    if !is_safe_absolute_root(path) {
        return None;
    }
    let steamapps = path.join("steamapps");
    let meta = std::fs::symlink_metadata(&steamapps).ok()?;
    if !meta.file_type().is_dir() && !steamapps.is_dir() {
        return None;
    }
    let root_canon = std::fs::canonicalize(path).ok()?;
    let sa_canon = std::fs::canonicalize(&steamapps).ok()?;
    if !sa_canon.starts_with(&root_canon) || sa_canon == root_canon {
        return None;
    }
    Some(normalize_canonical(root_canon))
}

fn dedup_valid(paths: impl IntoIterator<Item = PathBuf>, exclude: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen: HashSet<_> = exclude.iter().map(|p| vdf::library_dedup_key(p)).collect();
    paths
        .into_iter()
        .filter_map(|p| sanitize_library_root(&p))
        .filter(|p| seen.insert(vdf::library_dedup_key(p)))
        .collect()
}

/// When Aurelia is enabled, include `defaultInstallPath` in local scans if
/// `<defaultInstallPath>/steamapps` already exists (recovers v1.6.8 installs).
pub(crate) fn recovery_library(app: &AppSettings) -> Option<PathBuf> {
    if !app.steam_use_aurelia {
        return None;
    }
    let trimmed = app.default_install_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let dir = irori_core::paths::expand_home(trimmed);
    sanitize_library_root(&dir)
}

/// Merge Steam's configured libraries with persisted custom Aurelia libraries
/// and the optional v1.6.8 recovery library, deduplicating by canonical key.
pub(crate) fn merge_scan_libraries(
    steam_libraries: &[PathBuf],
    custom_libraries: &[PathBuf],
    recovery: Option<PathBuf>,
) -> Vec<PathBuf> {
    let mut out = steam_libraries.to_vec();
    out.extend(dedup_valid(
        custom_libraries.iter().cloned().chain(recovery),
        steam_libraries,
    ));
    out
}

impl SteamStore {
    /// Persist `candidate` as a custom Aurelia library when it holds a valid
    /// `steamapps/` outside Steam's `libraryfolders.vdf`.
    pub(crate) async fn record_aurelia_library(&self, candidate: PathBuf) {
        if candidate.as_os_str().is_empty() {
            return;
        }
        let config_root = self.files.config_root.clone();
        let installs = self.steam_installs();
        let state = self.aurelia_libraries.clone();
        if let Err(e) = irori_core::task::spawn_blocking(move || {
            let steam_libraries = crate::scan::libraries(&installs);
            state.record_custom_library(&config_root, &steam_libraries, &candidate);
        })
        .await
        {
            tracing::warn!("recording Aurelia custom library failed: {e}");
        }
    }

    /// Extra Aurelia library roots (persisted custom libraries plus the v1.6.8
    /// recovery directory when present) whose `steamapps/` should be watched.
    pub(crate) fn extra_watch_libraries(&self) -> Vec<PathBuf> {
        let mut libs = self.aurelia_libraries.snapshot();
        if let Some(recovery) = recovery_library(&(self.settings)()) {
            libs.push(recovery);
        }
        libs
    }
}

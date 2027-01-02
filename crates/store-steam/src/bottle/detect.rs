//! Auto-detection of existing macOS Windows Steam bottles across CrossOver,
//! Whisky, and Irori's managed Wine prefix (`<prefixes>/Steam`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use irori_core::WineKind;
use irori_core_io::json_store;
use irori_settings_schema::{AppSettings, MacSteamBottleConfig, MacSteamBottleKind};
use serde::{Deserialize, Serialize};

use super::{steam_dir_in_bottle, steam_exe_in_bottle};

/// Per-prefix metadata recording the chosen Wine binary for an Irori-managed
/// Steam bottle so multiple side-by-side managed prefixes remember their runtime.
pub(crate) const MANAGED_META_FILE: &str = ".irori-steam-bottle.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedBottleMeta {
    #[serde(default)]
    pub wine_bin: Option<PathBuf>,
}

pub(crate) fn read_managed_meta(prefix: &Path) -> Option<ManagedBottleMeta> {
    let bytes = std::fs::read(prefix.join(MANAGED_META_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn write_managed_meta(prefix: &Path, wine_bin: &Path) -> anyhow::Result<()> {
    let meta = ManagedBottleMeta {
        wine_bin: Some(wine_bin.to_path_buf()),
    };
    json_store::write(&prefix.join(MANAGED_META_FILE), &meta)
}

/// A detected Windows Steam bottle on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedBottle {
    pub kind: MacSteamBottleKind,
    pub name: String,
    pub prefix_path: PathBuf,
    pub steam_dir: PathBuf,
    pub steam_exe: PathBuf,
    pub wine_bin: Option<PathBuf>,
    pub installed_games: usize,
}

impl DetectedBottle {
    /// Convert this detected bottle into a persisted [`MacSteamBottleConfig`].
    pub fn to_config(&self) -> MacSteamBottleConfig {
        MacSteamBottleConfig {
            kind: self.kind,
            bottle_name: Some(self.name.clone()),
            prefix_path: self.prefix_path.clone(),
            wine_bin: self.wine_bin.clone(),
            enabled: true,
        }
    }
}

/// Filesystem roots scanned for macOS Windows Steam bottles. Built from
/// [`AppSettings`] in production; constructed directly in offline unit tests.
#[derive(Debug, Clone)]
pub struct BottleScanRoots {
    pub crossover_bottles_dir: PathBuf,
    pub whisky_bottles_dirs: Vec<PathBuf>,
    pub managed_prefix: PathBuf,
    pub crossover_wine: Option<PathBuf>,
    pub whisky_wine: Option<PathBuf>,
    pub managed_wine: Option<PathBuf>,
}

impl BottleScanRoots {
    /// Resolve the standard macOS bottle roots for `app`.
    pub fn for_settings(app: &AppSettings) -> Self {
        let home = irori_runtime::locations::home();
        let mac_wines = irori_runtime::discovery::mac_installations(app);
        let crossover_wine = mac_wines
            .iter()
            .find(|w| w.installation.kind == WineKind::Crossover)
            .map(|w| PathBuf::from(irori_runtime::discovery::unquote(&w.installation.bin)));
        let whisky_wine = mac_wines
            .iter()
            .find(|w| w.installation.name.to_ascii_lowercase().contains("whisky"))
            .map(|w| PathBuf::from(irori_runtime::discovery::unquote(&w.installation.bin)));
        let managed_wine = super::ops::select_best_mac_runtime(app, None)
            .map(|w| PathBuf::from(irori_runtime::discovery::unquote(&w.bin)));
        Self {
            crossover_bottles_dir: irori_runtime::locations::crossover_bottles_dir(app),
            whisky_bottles_dirs: whisky_bottles_dirs(&home),
            managed_prefix: app.wine_prefixes_root().join("Steam"),
            crossover_wine,
            whisky_wine,
            managed_wine,
        }
    }
}

/// Folders where Whisky keeps its bottles: the archived original
/// (`com.isaacmarovitz.Whisky`), the maintained fork (`com.franke.Whisky`),
/// and the `CFBundleIdentifier` of an installed `Whisky.app` under `home` or
/// `/Applications`, so a renamed or future fork is still detected.
pub(super) fn whisky_bottles_dirs(home: &Path) -> Vec<PathBuf> {
    let mut ids = vec![
        "com.isaacmarovitz.Whisky".to_string(),
        "com.franke.Whisky".to_string(),
    ];
    for app in [
        home.join("Applications/Whisky.app"),
        PathBuf::from("/Applications/Whisky.app"),
    ] {
        let id = plist::Value::from_file(app.join("Contents/Info.plist"))
            .ok()
            .and_then(|v| {
                let id = v.as_dictionary()?.get("CFBundleIdentifier")?.as_string()?;
                let id = id.trim();
                (!id.is_empty()).then(|| id.to_owned())
            });
        if let Some(id) = id.filter(|id| !ids.contains(id)) {
            ids.push(id);
        }
    }
    ids.into_iter()
        .flat_map(|id| {
            [
                home.join(format!("Library/Containers/{id}/Bottles")),
                home.join(format!("Library/Application Support/{id}/Bottles")),
            ]
        })
        .collect()
}

/// Auto-detect existing Windows Steam bottles on this system. Blocking
/// filesystem work; call inside `spawn_blocking`.
pub fn detect_bottles(app: &AppSettings) -> Vec<DetectedBottle> {
    detect_bottles_in(&BottleScanRoots::for_settings(app))
}

/// Pure, offline-testable bottle discovery across `roots`.
pub fn detect_bottles_in(roots: &BottleScanRoots) -> Vec<DetectedBottle> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    let managed_wine_for = |prefix: &Path| {
        read_managed_meta(prefix)
            .and_then(|m| m.wine_bin)
            .filter(|p| !p.as_os_str().is_empty())
            .or_else(|| roots.managed_wine.clone())
    };

    if let Some(bottle) = probe_bottle(
        MacSteamBottleKind::Managed,
        "Steam".to_string(),
        &roots.managed_prefix,
        managed_wine_for(&roots.managed_prefix),
        &mut seen,
    ) {
        out.push(bottle);
    }

    if let Some(prefixes_root) = roots.managed_prefix.parent() {
        for (dir_name, dir_path) in sorted_subdirs(prefixes_root) {
            let is_managed_steam = dir_path.join(MANAGED_META_FILE).is_file()
                || dir_name.to_ascii_lowercase().starts_with("steam");
            if !is_managed_steam {
                continue;
            }
            if let Some(bottle) = probe_bottle(
                MacSteamBottleKind::Managed,
                dir_name,
                &dir_path,
                managed_wine_for(&dir_path),
                &mut seen,
            ) {
                out.push(bottle);
            }
        }
    }

    for (dir_name, dir_path) in sorted_subdirs(&roots.crossover_bottles_dir) {
        if !dir_path.join("cxbottle.conf").is_file() {
            continue;
        }
        if let Some(bottle) = probe_bottle(
            MacSteamBottleKind::CrossOver,
            dir_name,
            &dir_path,
            roots.crossover_wine.clone(),
            &mut seen,
        ) {
            out.push(bottle);
        }
    }

    for whisky_root in &roots.whisky_bottles_dirs {
        for (dir_name, dir_path) in sorted_subdirs(whisky_root) {
            let metadata = dir_path.join("Metadata.plist");
            let name = irori_runtime::locations::whisky_bottle_name(&metadata).unwrap_or(dir_name);
            let wine_bin = roots
                .managed_wine
                .clone()
                .or_else(|| roots.whisky_wine.clone());
            if let Some(bottle) = probe_bottle(
                MacSteamBottleKind::Whisky,
                name,
                &dir_path,
                wine_bin,
                &mut seen,
            ) {
                out.push(bottle);
            }
        }
    }

    irori_core::util::sort_by(&mut out, |a, b| {
        kind_order(a.kind).cmp(&kind_order(b.kind)).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    out
}

fn kind_order(kind: MacSteamBottleKind) -> u8 {
    match kind {
        MacSteamBottleKind::Managed => 0,
        MacSteamBottleKind::CrossOver => 1,
        MacSteamBottleKind::Whisky => 2,
        MacSteamBottleKind::Custom => 3,
    }
}

fn probe_bottle(
    kind: MacSteamBottleKind,
    name: String,
    prefix_path: &Path,
    wine_bin: Option<PathBuf>,
    seen: &mut HashSet<PathBuf>,
) -> Option<DetectedBottle> {
    if !prefix_path.is_dir() {
        return None;
    }
    let steam_dir = steam_dir_in_bottle(prefix_path)?;
    let steam_exe = steam_exe_in_bottle(prefix_path)?;
    let canonical =
        std::fs::canonicalize(prefix_path).unwrap_or_else(|_| prefix_path.to_path_buf());
    if !seen.insert(canonical) {
        return None;
    }
    let installed_games = crate::scan::installed_apps_in_bottle(prefix_path).len();
    Some(DetectedBottle {
        kind,
        name,
        prefix_path: prefix_path.to_path_buf(),
        steam_dir,
        steam_exe,
        wine_bin,
        installed_games,
    })
}

fn sorted_subdirs(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    irori_core::util::sort_by(&mut dirs, |a, b| a.0.cmp(&b.0));
    dirs
}

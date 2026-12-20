//! Read-only discovery and planning for importing games configured in ScummVM's
//! own `scummvm.ini` (or macOS `ScummVM Preferences`).

mod parse;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

pub use parse::{MAX_INI_BYTES, parse_description, parse_ini, resolve_custom};

/// Where a ScummVM config file was discovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScummvmConfigSource {
    System,
    Flatpak,
    Custom,
}

/// A discovered ScummVM configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScummvmConfigLocation {
    pub source: ScummvmConfigSource,
    pub path: PathBuf,
}

/// One game section read from `scummvm.ini`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScummvmPlannedGame {
    pub target: String,
    pub title: String,
    pub tags: Vec<String>,
    pub stem: String,
    pub path: PathBuf,
    pub path_exists: bool,
    pub game_id: Option<String>,
    pub engine_id: Option<String>,
    pub config_path: PathBuf,
    pub source: ScummvmConfigSource,
}

/// Result of reading one or more ScummVM config files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScummvmPlan {
    pub configs: Vec<ScummvmConfigLocation>,
    pub games: Vec<ScummvmPlannedGame>,
    pub warnings: Vec<String>,
}

/// Discover ScummVM configuration files at standard OS locations.
/// Blocking; call off the UI thread.
pub fn discover_configs() -> Vec<ScummvmConfigLocation> {
    discover_in_env(
        dirs::home_dir().as_deref(),
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .as_deref(),
        std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .as_deref(),
    )
}

pub(crate) fn discover_in_env(
    home: Option<&Path>,
    xdg_config: Option<&Path>,
    appdata: Option<&Path>,
) -> Vec<ScummvmConfigLocation> {
    let candidates = platform_candidates(home, xdg_config, appdata);

    let mut seen: HashSet<PathBuf> = HashSet::new();
    candidates
        .into_iter()
        .filter(|loc| loc.path.is_file())
        .filter(|loc| {
            let key = std::fs::canonicalize(&loc.path).unwrap_or_else(|_| loc.path.clone());
            seen.insert(key)
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn platform_candidates(
    home: Option<&Path>,
    xdg_config: Option<&Path>,
    _appdata: Option<&Path>,
) -> Vec<ScummvmConfigLocation> {
    let mut out = Vec::new();
    if let Some(xdg) = xdg_config {
        out.push(ScummvmConfigLocation {
            source: ScummvmConfigSource::System,
            path: xdg.join("scummvm/scummvm.ini"),
        });
    } else if let Some(h) = home {
        out.push(ScummvmConfigLocation {
            source: ScummvmConfigSource::System,
            path: h.join(".config/scummvm/scummvm.ini"),
        });
    }
    if let Some(h) = home {
        out.push(ScummvmConfigLocation {
            source: ScummvmConfigSource::Flatpak,
            path: h.join(".var/app/org.scummvm.ScummVM/config/scummvm/scummvm.ini"),
        });
    }
    out
}

#[cfg(target_os = "windows")]
fn platform_candidates(
    _home: Option<&Path>,
    _xdg_config: Option<&Path>,
    appdata: Option<&Path>,
) -> Vec<ScummvmConfigLocation> {
    appdata
        .map(|ad| {
            vec![ScummvmConfigLocation {
                source: ScummvmConfigSource::System,
                path: ad.join("ScummVM").join("scummvm.ini"),
            }]
        })
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
fn platform_candidates(
    home: Option<&Path>,
    _xdg_config: Option<&Path>,
    _appdata: Option<&Path>,
) -> Vec<ScummvmConfigLocation> {
    home.map(|h| {
        vec![ScummvmConfigLocation {
            source: ScummvmConfigSource::System,
            path: h.join("Library/Preferences/ScummVM Preferences"),
        }]
    })
    .unwrap_or_default()
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn platform_candidates(
    _home: Option<&Path>,
    _xdg_config: Option<&Path>,
    _appdata: Option<&Path>,
) -> Vec<ScummvmConfigLocation> {
    Vec::new()
}

/// Discover ScummVM configuration files, preferring `custom` when set.
/// Blocking; call off the UI thread.
pub fn discover_with(custom: Option<&Path>) -> Vec<ScummvmConfigLocation> {
    if let Some(custom_path) = custom {
        return resolve_custom(custom_path)
            .map(|path| {
                vec![ScummvmConfigLocation {
                    source: ScummvmConfigSource::Custom,
                    path,
                }]
            })
            .unwrap_or_default();
    }
    discover_configs()
}

/// Read and parse `configs` into a [`ScummvmPlan`]. Blocking; call off the UI
/// thread (or use [`plan_async`]).
pub fn plan(configs: &[ScummvmConfigLocation]) -> Result<ScummvmPlan> {
    if configs.is_empty() {
        bail!("No ScummVM configuration file found");
    }
    let mut out = ScummvmPlan {
        configs: configs.to_vec(),
        games: Vec::new(),
        warnings: Vec::new(),
    };
    let mut seen_targets: HashSet<String> = HashSet::new();
    for loc in configs {
        let content = match parse::read_bounded_utf8(&loc.path, MAX_INI_BYTES) {
            Ok(text) => text,
            Err(warning) => {
                out.warnings.push(warning);
                continue;
            }
        };
        for entry in parse_ini(&content, &loc.path, loc.source) {
            if seen_targets.insert(entry.target.clone()) {
                out.games.push(entry);
            }
        }
    }
    Ok(out)
}

/// Discover configs (honouring `custom` if set) and build a [`ScummvmPlan`].
pub fn plan_from(custom: Option<&Path>) -> Result<ScummvmPlan> {
    let configs = discover_with(custom);
    plan(&configs)
}

/// [`plan_from`] on a blocking thread.
pub async fn plan_async(custom: Option<PathBuf>) -> Result<ScummvmPlan> {
    tokio::task::spawn_blocking(move || plan_from(custom.as_deref()))
        .await
        .context("ScummVM import task failed")?
}

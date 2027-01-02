//! macOS Windows Steam bottle runtime selection, version probing (with
//! bounded LRU cache), and compatibility checks (CrossOver, Sikarugir, Wine 9+).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result, bail};
use irori_core::{WineKind, cmd_spec::CommandSpec};
use irori_runtime::discovery::{self, DiscoveredWine, WineSource};
use irori_settings_schema::{
    AppSettings, MacSteamBottleConfig, MacSteamBottleKind, WineInstallation,
};
use parking_lot::Mutex;

/// Maximum number of `<bin> --version` probe entries retained in memory.
const WINE_VERSION_CACHE_CAP: usize = 64;

/// Maximum time to wait for `<bin> --version` before giving up.
const WINE_VERSION_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct WineVersionCache {
    tick: u64,
    entries: HashMap<(PathBuf, Option<SystemTime>), (u64, Option<String>)>,
}

impl WineVersionCache {
    fn get(&mut self, key: &(PathBuf, Option<SystemTime>)) -> Option<Option<String>> {
        let entry = self.entries.get_mut(key)?;
        self.tick = self.tick.wrapping_add(1);
        entry.0 = self.tick;
        Some(entry.1.clone())
    }

    fn insert(&mut self, key: (PathBuf, Option<SystemTime>), value: Option<String>) {
        if !self.entries.contains_key(&key) && self.entries.len() >= WINE_VERSION_CACHE_CAP {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                self.entries.remove(&oldest);
            }
        }
        self.tick = self.tick.wrapping_add(1);
        self.entries.insert(key, (self.tick, value));
    }
}

static WINE_VERSION_CACHE: LazyLock<Mutex<WineVersionCache>> = LazyLock::new(Mutex::default);

/// Pick the best available macOS CrossOver/Sikarugir/Wine runtime for
/// `preferred_kind` from discovered macOS installations. Never auto-selects
/// `WineKind::Toolkit` (Apple Game Porting Toolkit / Whisky Wine 7.7) for
/// managed or custom Steam bottles.
pub fn select_best_mac_runtime(
    app: &AppSettings,
    preferred_kind: Option<MacSteamBottleKind>,
) -> Option<WineInstallation> {
    let found = discovery::mac_installations(app);
    pick_best_mac_runtime(&found, preferred_kind)
}

fn is_sikarugir_runtime(lower_name: &str, lower_bin: &str) -> bool {
    lower_name.contains("sikarugir")
        || lower_name.contains("ws12")
        || lower_bin.contains("sikarugir")
        || lower_bin.contains("ws12")
}

fn is_wine_crossover_foss(lower_name: &str, lower_bin: &str) -> bool {
    lower_name.contains("wine-crossover")
        || lower_bin.contains("wine-crossover")
        || (lower_name.contains("crossover")
            && !lower_bin.contains(".app/contents/sharedsupport/crossover/"))
}

/// Parse `(major, minor)` from `<wine> --version` output (e.g. `"wine-9.0"`,
/// `"wine-10.12 (Staging)"`, `"wine-8.0.1"`, `"wine-7.7"`).
pub(crate) fn parse_wine_version(output: &str) -> Option<(u32, u32)> {
    let line = output.lines().map(str::trim).find(|l| !l.is_empty())?;
    let rest = if let Some(idx) = line.to_ascii_lowercase().find("wine-") {
        line.get(idx + 5..)?
    } else {
        line
    };
    parse_version_digits(rest)
}

/// Parse `(major, minor)` from a discovered Wine build's display name (e.g.
/// `"Wine-Staging-macOS-10.0"`, `"Wine-Staging-latest (10.2)"`, `"Wine-GE-8-26"`).
fn parse_wine_name_version(name: &str) -> Option<(u32, u32)> {
    for token in name.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '/'))
    {
        if token.is_empty() {
            continue;
        }
        // Prefer dotted versions like `10.0` or `8.0.1`.
        for part in token.split('-') {
            if part.contains('.')
                && let Some(ver) = parse_version_digits(part)
            {
                return Some(ver);
            }
        }
        let lower = token.to_ascii_lowercase();
        for prefix in ["wine-ge-", "wine-"] {
            if let Some(rest) = lower.strip_prefix(prefix)
                && let Some(ver) = parse_version_digits(rest)
            {
                return Some(ver);
            }
        }
    }
    None
}

fn parse_version_digits(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.split(|c: char| !c.is_ascii_digit());
    let first = parts.next().filter(|s| !s.is_empty())?;
    let major: u32 = first.parse().ok()?;
    let minor: u32 = parts
        .next()
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    Some((major, minor))
}

/// Pure runtime selection over discovered macOS builds (testable offline).
pub(crate) fn pick_best_mac_runtime(
    found: &[DiscoveredWine],
    preferred_kind: Option<MacSteamBottleKind>,
) -> Option<WineInstallation> {
    let score = |item: &DiscoveredWine| -> Option<u8> {
        let lower_name = item.installation.name.to_ascii_lowercase();
        let lower_bin = item.installation.bin.to_ascii_lowercase();
        let kind = item.installation.kind;
        match preferred_kind {
            Some(MacSteamBottleKind::CrossOver) => match kind {
                WineKind::Crossover => Some(0),
                _ => None,
            },
            Some(
                MacSteamBottleKind::Whisky
                | MacSteamBottleKind::Managed
                | MacSteamBottleKind::Custom,
            )
            | None => {
                // Non-CrossOver prefixes use WINEPREFIX directly, so skip
                // commercial CrossOver (named bottles), Linux Proton, and
                // WineKind::Toolkit (Wine 7.7 cannot run modern Steam).
                if kind != WineKind::Wine {
                    return None;
                }
                if is_sikarugir_runtime(&lower_name, &lower_bin) {
                    return Some(0);
                }
                if is_wine_crossover_foss(&lower_name, &lower_bin) {
                    return Some(4);
                }
                let parsed_ver = parse_wine_name_version(&item.installation.name);
                if matches!(item.source, WineSource::Irori | WineSource::Heroic) {
                    return match parsed_ver {
                        Some((major, _)) if major < 9 => Some(4),
                        _ => Some(1),
                    };
                }
                match parsed_ver {
                    Some((major, _)) if major < 9 => Some(4),
                    _ => Some(2),
                }
            }
        }
    };

    found
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| score(item).map(|s| (s, idx, &item.installation)))
        .min_by_key(|(s, idx, _)| (*s, *idx))
        .map(|(_, _, inst)| inst.clone())
}

/// Probe `<bin> --version` off the UI thread with a 5-second timeout and a
/// bounded LRU cache keyed by `(PathBuf, Option<SystemTime>)`.
pub(crate) async fn probe_wine_version(bin: &Path) -> Option<String> {
    let bin_owned = bin.to_path_buf();
    let probe_key = irori_core::task::spawn_blocking(move || {
        if !bin_owned.is_file() {
            return None;
        }
        let mtime = std::fs::metadata(&bin_owned)
            .and_then(|m| m.modified())
            .ok();
        let key = (bin_owned, mtime);
        let cached = WINE_VERSION_CACHE.lock().get(&key);
        Some((key, cached))
    })
    .await
    .ok()
    .flatten()?;

    let (key, cached) = probe_key;
    if let Some(hit) = cached {
        return hit;
    }

    let spec = CommandSpec::new(&key.0).arg("--version");
    let version = discovery::run_with_timeout(&spec, WINE_VERSION_PROBE_TIMEOUT)
        .await
        .and_then(|res| {
            res.stdout
                .lines()
                .chain(res.stderr.lines())
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(str::to_string)
        });
    WINE_VERSION_CACHE.lock().insert(key, version.clone());
    version
}

/// Validate that `runtime` can run modern Windows `steam.exe` inside `config`.
/// Rejects `WineKind::Toolkit` builds older than Wine 9 (Apple Game Porting
/// Toolkit / Whisky Wine 7.7) and incompatible Wine 7.x/8.x builds (including
/// `Wine-Crossover` 23.7.1) while permitting commercial CrossOver, Sikarugir,
/// Wine 9+, and modern Toolkit-based builds (the maintained Whisky fork ships
/// Wine 11.x and its bottles are run with it).
pub(crate) fn check_bottle_runtime_compatibility(
    config: &MacSteamBottleConfig,
    runtime: &WineInstallation,
    probed_version: Option<&str>,
) -> Result<()> {
    if config.kind == MacSteamBottleKind::CrossOver || runtime.kind == WineKind::Crossover {
        return Ok(());
    }
    let lower_name = runtime.name.to_ascii_lowercase();
    let lower_bin = runtime.bin.to_ascii_lowercase();
    let fallback_label = if runtime.name.is_empty() {
        runtime.bin.as_str()
    } else {
        runtime.name.as_str()
    };
    let label = probed_version
        .filter(|v| !v.is_empty())
        .unwrap_or(fallback_label);
    let guidance = "Select CrossOver, Sikarugir, or Wine-Staging 9 or newer in Settings.";

    if is_wine_crossover_foss(&lower_name, &lower_bin) {
        bail!("This Wine runtime ({label}) cannot run Windows Steam. {guidance}");
    }
    let version = probed_version
        .and_then(parse_wine_version)
        .or_else(|| parse_wine_name_version(&runtime.name));
    match version {
        Some((major, _)) if major < 9 => {
            bail!("Wine {major}.x ({label}) is too old for Windows Steam. {guidance}");
        }
        Some(_) => {}
        None => {
            if runtime.kind == WineKind::Toolkit
                || lower_bin.contains("whisky")
                || lower_bin.contains("game-porting-toolkit")
                || lower_bin.contains("gptk")
                || lower_bin.contains("wine-crossover")
                || lower_name.contains("game-porting-toolkit")
                || lower_name.contains("gptk")
                || lower_name.contains("wine-crossover")
                || (lower_name.contains("whisky") && config.kind != MacSteamBottleKind::Whisky)
            {
                bail!("This Wine runtime ({label}) cannot run Windows Steam. {guidance}");
            }
        }
    }
    Ok(())
}

/// Async validation that probes `<bin> --version` off the UI thread (cached)
/// before rejecting incompatible Wine builds for creating or launching `steam.exe`.
pub(crate) async fn validate_bottle_runtime(
    config: &MacSteamBottleConfig,
    runtime: &WineInstallation,
) -> Result<()> {
    if config.kind == MacSteamBottleKind::CrossOver || runtime.kind == WineKind::Crossover {
        return Ok(());
    }
    let bin = PathBuf::from(discovery::unquote(&runtime.bin));
    let probed = probe_wine_version(&bin).await;
    check_bottle_runtime_compatibility(config, runtime, probed.as_deref())
}

/// Resolve the [`WineInstallation`] to run commands inside `config`.
pub fn select_runtime_for_bottle(
    app: &AppSettings,
    config: &MacSteamBottleConfig,
) -> Result<WineInstallation> {
    if let Some(bin) = config.expanded_wine_bin()
        && bin.is_file()
    {
        return Ok(wine_installation_from_bin(&bin, config.kind));
    }
    select_best_mac_runtime(app, Some(config.kind)).with_context(|| match config.kind {
        MacSteamBottleKind::CrossOver => {
            "CrossOver was not found in /Applications or ~/Applications. Install CrossOver or choose a custom Wine binary."
        }
        MacSteamBottleKind::Whisky => {
            "No compatible macOS Wine runtime was found for this Whisky bottle. Install Sikarugir, Wine-Staging 9 or newer, or CrossOver."
        }
        MacSteamBottleKind::Managed | MacSteamBottleKind::Custom => {
            "No compatible macOS Wine or Sikarugir runtime was found. Install Sikarugir, Wine-Staging 9 or newer, or CrossOver."
        }
    })
}

/// Resolve the [`WineInstallation`] for `config` off the async worker thread.
pub(crate) async fn select_runtime_for_bottle_async(
    app: &AppSettings,
    config: &MacSteamBottleConfig,
) -> Result<WineInstallation> {
    let app_owned = app.clone();
    let cfg_owned = config.clone();
    irori_core::task::spawn_blocking(move || select_runtime_for_bottle(&app_owned, &cfg_owned))
        .await
        .context("runtime discovery failed")?
}

/// List compatible macOS Wine/Sikarugir runtimes for creating or running a
/// managed Windows Steam prefix, ordered from best to fallback (Sikarugir/WS12
/// first, then Irori/Heroic Wine 9+, then system Wine 9+).
pub fn list_mac_bottle_runtimes(app: &AppSettings) -> Vec<WineInstallation> {
    let found = discovery::mac_installations(app);
    pick_mac_bottle_runtimes(&found)
}

/// Pure ranked list of compatible macOS Wine builds for managed Steam prefixes
/// (testable offline).
pub(crate) fn pick_mac_bottle_runtimes(found: &[DiscoveredWine]) -> Vec<WineInstallation> {
    let probe_cfg = MacSteamBottleConfig {
        kind: MacSteamBottleKind::Managed,
        ..Default::default()
    };
    let mut ranked: Vec<(u8, usize, &WineInstallation)> = found
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| {
            if item.installation.kind != WineKind::Wine {
                return None;
            }
            if check_bottle_runtime_compatibility(&probe_cfg, &item.installation, None).is_err() {
                return None;
            }
            let lower_name = item.installation.name.to_ascii_lowercase();
            let lower_bin = item.installation.bin.to_ascii_lowercase();
            let score = if is_sikarugir_runtime(&lower_name, &lower_bin) {
                0
            } else if matches!(item.source, WineSource::Irori | WineSource::Heroic) {
                1
            } else {
                2
            };
            Some((score, idx, &item.installation))
        })
        .collect();
    irori_core::util::sort_by_key(&mut ranked, |(s, idx, _)| (*s, *idx));

    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(ranked.len());
    for (_, _, inst) in ranked {
        let key = discovery::unquote(&inst.bin).to_ascii_lowercase();
        if !key.is_empty() && seen.insert(key) {
            out.push(inst.clone());
        }
    }
    out
}

/// Infer a human-readable Wine build name from a `bin/wine` path (e.g.
/// `WS12WineSikarugir11.0_1`, `Wine-Staging-macOS-11.21`, `Wine Staging`).
pub fn runtime_display_name(bin: &Path) -> Option<String> {
    for ancestor in bin.parent()?.ancestors().take(6) {
        let name = ancestor.file_name()?.to_string_lossy();
        let trimmed = name.strip_suffix(".app").unwrap_or(&name);
        if trimmed.is_empty() {
            continue;
        }
        if matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "bin"
                | "wine"
                | "resources"
                | "contents"
                | "sharedsupport"
                | "crossover"
                | "wswine.bundle"
                | "usr"
                | "local"
                | "opt"
                | "homebrew"
                | "applications"
                | "tools"
        ) {
            continue;
        }
        return Some(trimmed.to_string());
    }
    None
}

fn wine_installation_from_bin(bin: &Path, bottle_kind: MacSteamBottleKind) -> WineInstallation {
    let lower = bin.to_string_lossy().to_ascii_lowercase();
    let kind = if bottle_kind == MacSteamBottleKind::CrossOver
        || lower.contains(".app/contents/sharedsupport/crossover/")
    {
        WineKind::Crossover
    } else if lower.contains("whisky") || lower.contains("game-porting-toolkit") {
        WineKind::Toolkit
    } else {
        WineKind::Wine
    };
    WineInstallation {
        bin: bin.to_string_lossy().into_owned(),
        name: runtime_display_name(bin).unwrap_or_else(|| bottle_kind.label().to_string()),
        kind,
        wineserver: discovery::wineserver_for(bin).map(|p| p.to_string_lossy().into_owned()),
        ..Default::default()
    }
}

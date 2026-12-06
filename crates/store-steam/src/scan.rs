//! Reading Steam's own files: the library folders it knows, the app
//! manifests (`appmanifest_<id>.acf`) of what it installed in them, and the
//! playtime it recorded per user (`localconfig.vdf`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use irori_core::HostPlatform;
use irori_runtime::vdf::{self, Vdf};

use crate::compat::mapping;

/// An app the Steam client installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstalledApp {
    pub app_id: String,
    pub name: String,
    /// `<library>/steamapps/common/<installdir>`.
    pub install_path: PathBuf,
    pub size_on_disk: u64,
    pub build_id: String,
    /// Unix time of the last update.
    pub last_updated: Option<u64>,
    /// The `appmanifest_<id>.acf` it was read from.
    pub manifest: PathBuf,
    /// Steam runs the app's Windows build through Proton on this system.
    pub windows_build: bool,
}

/// Bits of a manifest's `StateFlags` (Steam's `EAppState`).
pub(crate) mod state {
    /// Set once an app is fully installed. It stays set while an update
    /// downloads, so those games remain playable.
    pub const FULLY_INSTALLED: u64 = 1 << 2;
    pub const APP_RUNNING: u64 = 1 << 6;
    pub const UPDATE_RUNNING: u64 = 1 << 8;
    pub const UPDATE_STARTED: u64 = 1 << 10;
    pub const VALIDATING: u64 = 1 << 14;

    /// States that only occur while Steam prepares or runs a launch. A
    /// pending or paused update is a library state and doesn't count.
    pub const LAUNCHING_OR_RUNNING: u64 =
        APP_RUNNING | UPDATE_RUNNING | UPDATE_STARTED | VALIDATING;
}

/// `StateFlags` of the manifest at `path`, read afresh.
pub(crate) fn manifest_flags(path: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(path).ok()?;
    let doc = vdf::parse(&text);
    doc.get("AppState")?
        .get("StateFlags")?
        .as_str()?
        .trim()
        .parse()
        .ok()
}

/// Steam tools that are installed like games but are not games: Proton
/// builds, the Steam Linux Runtime containers, the shared redistributables
/// and SteamVR.
const TOOL_APP_IDS: [&str; 6] = [
    "228980",  // Steamworks Common Redistributables
    "250820",  // SteamVR
    "1070560", // Steam Linux Runtime 1.0 (scout)
    "1391110", // Steam Linux Runtime 2.0 (soldier)
    "1628350", // Steam Linux Runtime 3.0 (sniper)
    "1826330", // Proton EasyAntiCheat Runtime
];

/// Name prefixes of tools Valve adds with each release (every Proton
/// version has its own app ID).
const TOOL_NAME_PREFIXES: [&str; 4] = [
    "Proton ",
    "Steam Linux Runtime",
    "Steamworks Common Redistributables",
    "SteamVR",
];

fn is_tool(app_id: &str, name: &str) -> bool {
    TOOL_APP_IDS.contains(&app_id) || TOOL_NAME_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// Parse one `appmanifest_<id>.acf` found in `library`. `None` for tools,
/// apps that are not fully installed and unreadable manifests.
#[cfg(test)]
pub(crate) fn parse_manifest(text: &str, library: &Path) -> Option<InstalledApp> {
    parse_manifest_for(text, library, HostPlatform::current(), &HashMap::new(), &[])
}

/// Parse one `appmanifest_<id>.acf` found in `library` for `host`, consulting
/// `compat_tools` (from `config/config.vdf`) and `compatdata_roots` (primary
/// Steam install folders in addition to `library`) when detecting Proton
/// Windows builds on Linux.
pub(crate) fn parse_manifest_for(
    text: &str,
    library: &Path,
    host: HostPlatform,
    compat_tools: &HashMap<String, String>,
    compatdata_roots: &[PathBuf],
) -> Option<InstalledApp> {
    let doc = vdf::parse(text);
    let state = doc.get("AppState")?;
    let field = |key: &str| state.get(key).and_then(Vdf::as_str).map(str::trim);
    let app_id = field("appid").filter(|id| id.chars().all(|c| c.is_ascii_digit()))?;
    let name = field("name").filter(|n| !n.is_empty())?;
    let install_dir = field("installdir").filter(|d| !d.is_empty())?;
    let flags: u64 = field("StateFlags")?.parse().ok()?;
    if flags & state::FULLY_INSTALLED == 0 || is_tool(app_id, name) {
        return None;
    }
    let install_path = library.join("steamapps").join("common").join(install_dir);
    let compat_tool = compat_tools.get(app_id).map(String::as_str);
    let windows_build = runs_windows_build(
        host,
        state,
        library,
        app_id,
        &install_path,
        compat_tool,
        compatdata_roots,
    );
    Some(InstalledApp {
        app_id: app_id.to_string(),
        name: name.to_string(),
        install_path,
        size_on_disk: field("SizeOnDisk")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        build_id: field("buildid").unwrap_or_default().to_string(),
        last_updated: field("LastUpdated")
            .and_then(|s| s.parse().ok())
            .filter(|t| *t > 0),
        manifest: library
            .join("steamapps")
            .join(format!("appmanifest_{app_id}.acf")),
        windows_build,
    })
}

/// Steamworks Common Redistributables app ID, referenced under `SharedDepots`
/// exclusively by Windows builds.
const WINDOWS_REDIST_APP_ID: &str = "228980";

/// Prefix of Steam's native Linux runtime compatibility tools (not Proton).
const LINUX_RUNTIME_TOOL_PREFIX: &str = "steamlinuxruntime";

/// Bounds for the shallow fallback scan of an install directory when no
/// manifest or Proton prefix signal is present yet (e.g. a newly installed
/// Windows-only game that has not been launched).
const DETECT_MAX_DEPTH: usize = 2;
const DETECT_MAX_ENTRIES: usize = 64;

fn is_linux_runtime_tool(name: &str) -> bool {
    name.get(..LINUX_RUNTIME_TOOL_PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(LINUX_RUNTIME_TOOL_PREFIX))
}

/// Whether a manifest's app runs its Windows build through Proton on Linux.
///
/// Only runs on Linux: on Windows every Steam build is already Windows, and
/// Steam on macOS has no Proton compatibility layer.
///
/// Steam writes `platform_override_source = "windows"` only when the user
/// forces Proton on an app that also ships a Linux build; Windows-only games
/// running through default Proton omit that key. Check cheapest signals first:
/// 1. `UserConfig` / `MountedConfig` `platform_override_source == "windows"`.
/// 2. `config/config.vdf` `CompatToolMapping/<app_id>` forced to a non-empty
///    tool other than `SteamLinuxRuntime*`.
/// 3. `SharedDepots` referencing Steamworks Common Redistributables (`228980`).
/// 4. An initialized Proton prefix (`steamapps/compatdata/<id>/pfx`) under
///    `library` or any Steam install root in `compatdata_roots`.
/// 5. A bounded shallow scan of `install_path` finding `.exe` binaries without
///    native Linux executables or launch scripts.
fn runs_windows_build(
    host: HostPlatform,
    state: &Vdf,
    library: &Path,
    app_id: &str,
    install_path: &Path,
    compat_tool: Option<&str>,
    compatdata_roots: &[PathBuf],
) -> bool {
    if host != HostPlatform::Linux {
        return false;
    }

    let has_override = ["UserConfig", "MountedConfig"].iter().any(|section| {
        state
            .get(section)
            .and_then(|c| c.get("platform_override_source"))
            .and_then(Vdf::as_str)
            .is_some_and(|p| p.trim().eq_ignore_ascii_case("windows"))
    });
    if has_override {
        return true;
    }

    if let Some(tool) = compat_tool.map(str::trim).filter(|t| !t.is_empty())
        && !is_linux_runtime_tool(tool)
    {
        return true;
    }

    let has_windows_redist = state.get("SharedDepots").is_some_and(|depots| {
        depots.entries().iter().any(|(_, target)| {
            target
                .as_str()
                .is_some_and(|v| v.trim() == WINDOWS_REDIST_APP_ID)
        })
    });
    if has_windows_redist {
        return true;
    }

    let has_pfx = |root: &Path| {
        root.join("steamapps")
            .join("compatdata")
            .join(app_id)
            .join("pfx")
            .is_dir()
    };
    if has_pfx(library)
        || compatdata_roots
            .iter()
            .any(|root| root != library && has_pfx(root))
    {
        return true;
    }

    install_dir_looks_windows_only(install_path)
}

fn install_dir_looks_windows_only(root: &Path) -> bool {
    if !root.is_dir() {
        return false;
    }
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    let mut found_exe = false;

    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > DETECT_MAX_ENTRIES {
                return found_exe;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if ft.is_dir() {
                if depth < DETECT_MAX_DEPTH {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let name = entry.file_name();
            let lower = name.to_string_lossy().to_ascii_lowercase();
            if lower.ends_with(".sh")
                || lower.ends_with(".x86_64")
                || lower.ends_with(".x86")
                || lower.ends_with(".so")
                || lower.contains(".so.")
            {
                return false;
            }
            if lower.ends_with(".exe") {
                found_exe = true;
            } else if depth <= 1 && is_elf_file(&path) {
                return false;
            }
        }
    }
    found_exe
}

fn is_elf_file(path: &Path) -> bool {
    use std::io::Read as _;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).is_ok() && magic == *b"\x7fELF"
}

/// The Steam installs whose libraries hold this computer's Steam games:
/// `steam_dir` (the one Irori uses), then on Linux every other Steam under
/// `home` that lists its libraries. The Steam that runs may not be the one
/// chosen (a native Steam left behind when the user moved to the Snap or
/// the Flatpak keeps its folder and the setting), and only the running
/// one's `libraryfolders.vdf` knows a library on another drive.
pub(crate) fn steam_installs(steam_dir: &Path, home: &Path) -> Vec<PathBuf> {
    let mut installs = vec![steam_dir.to_path_buf()];
    if cfg!(target_os = "linux") {
        installs.extend(
            irori_core::platform::linux_steam_dirs(home)
                .into_iter()
                .filter(|d| {
                    d.join("config/libraryfolders.vdf").is_file()
                        || d.join("steamapps/libraryfolders.vdf").is_file()
                }),
        );
    }
    installs
}

/// Each Steam install of `installs` plus every library in its
/// `config/libraryfolders.vdf`, `steamapps/libraryfolders.vdf`, and legacy
/// `config/config.vdf`, in that order, existing ones only, without duplicates
/// (`~/.steam/steam` is usually a link to `~/.local/share/Steam`).
pub(crate) fn libraries(installs: &[PathBuf]) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for steam_dir in installs {
        candidates.push(steam_dir.clone());
        candidates.extend(vdf::configured_library_folders(steam_dir));
    }
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter(|p| p.join("steamapps").is_dir())
        .filter(|p| seen.insert(vdf::library_dedup_key(p)))
        .collect()
}

fn is_app_manifest_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("appmanifest_") && lower.ends_with(".acf")
}

/// Every game installed in the Steam libraries of `installs`, sorted by app
/// ID. An app installed in two libraries is listed once: from the first
/// library whose copy has its folder (a move to another drive that stopped
/// half way leaves a manifest behind), else the first.
pub(crate) fn installed_apps(installs: &[PathBuf]) -> Vec<InstalledApp> {
    installed_apps_for(installs, HostPlatform::current())
}

fn installed_apps_for(installs: &[PathBuf], host: HostPlatform) -> Vec<InstalledApp> {
    let mut compat_tools: HashMap<String, String> = HashMap::new();
    if host == HostPlatform::Linux {
        for steam_dir in installs {
            let config = steam_dir.join("config").join("config.vdf");
            if let Ok(text) = std::fs::read_to_string(&config) {
                for (app_id, tool) in mapping::compat_tool_mappings(&text) {
                    compat_tools.entry(app_id).or_insert(tool);
                }
            }
        }
    }
    let mut apps: HashMap<String, InstalledApp> = HashMap::new();
    for library in libraries(installs) {
        let Ok(entries) = std::fs::read_dir(library.join("steamapps")) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !is_app_manifest_filename(&name) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(entry.path()) else {
                tracing::debug!("unreadable Steam manifest {}", entry.path().display());
                continue;
            };
            if let Some(mut app) =
                parse_manifest_for(&text, &library, host, &compat_tools, installs)
            {
                app.manifest = entry.path();
                match apps.get(&app.app_id) {
                    Some(kept) if kept.install_path.is_dir() || !app.install_path.is_dir() => {}
                    _ => {
                        apps.insert(app.app_id.clone(), app);
                    }
                }
            }
        }
    }
    let mut apps: Vec<InstalledApp> = apps.into_values().collect();
    apps.sort_by(|a, b| a.app_id.cmp(&b.app_id));
    apps
}

/// Steam's offset between a SteamID64 and the account ID that names the
/// user's `userdata` folder.
const STEAMID64_BASE: u64 = 76_561_197_960_265_728;

/// Minutes played per app ID, from the `localconfig.vdf` of `steamid` (the
/// signed-in account) when Steam has one for it, else of the Steam user who
/// used this computer last (the most recently written one).
pub(crate) fn playtime_minutes(steam_dir: &Path, steamid: Option<&str>) -> HashMap<String, u64> {
    let own = steamid
        .and_then(|id| id.parse::<u64>().ok())
        .and_then(|id| id.checked_sub(STEAMID64_BASE))
        .map(|account| {
            steam_dir
                .join("userdata")
                .join(account.to_string())
                .join("config")
                .join("localconfig.vdf")
        })
        .filter(|p| p.is_file());
    let Some(config) = own.or_else(|| latest_local_config(steam_dir)) else {
        return HashMap::new();
    };
    match std::fs::read_to_string(&config) {
        Ok(text) => parse_playtime(&text),
        Err(e) => {
            tracing::debug!("reading {}: {e}", config.display());
            HashMap::new()
        }
    }
}

fn latest_local_config(steam_dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(steam_dir.join("userdata"))
        .ok()?
        .flatten()
        .map(|user| user.path().join("config").join("localconfig.vdf"))
        .filter_map(|p| {
            let modified = std::fs::metadata(&p).ok()?.modified().ok()?;
            Some((modified, p))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, p)| p)
}

/// `UserLocalConfigStore/Software/Valve/Steam/apps/<id>/Playtime`, in
/// minutes. Steam's key case varies between versions; lookups ignore it.
pub(crate) fn parse_playtime(text: &str) -> HashMap<String, u64> {
    let doc = vdf::parse(text);
    let apps = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"]
        .iter()
        .try_fold(&doc, |node, key| node.get(key));
    let Some(apps) = apps else {
        return HashMap::new();
    };
    apps.entries()
        .iter()
        .filter_map(|(id, app)| {
            let minutes: u64 = app.get("Playtime")?.as_str()?.trim().parse().ok()?;
            (minutes > 0).then(|| (id.clone(), minutes))
        })
        .collect()
}

/// The name `steamid` shows as in Steam, from the accounts Steam remembers
/// on this computer (`config/loginusers.vdf`).
#[cfg(test)]
pub(crate) fn persona_name(steam_dir: &Path, steamid: &str) -> Option<String> {
    let text = std::fs::read_to_string(steam_dir.join("config").join("loginusers.vdf")).ok()?;
    let doc = vdf::parse(&text);
    let name = doc
        .get("users")?
        .get(steamid)?
        .get("PersonaName")?
        .as_str()?
        .trim()
        .to_string();
    (!name.is_empty()).then_some(name)
}

/// SteamID64 of the account Steam remembers most recently on this computer
/// (`config/loginusers.vdf`), or the sole account when only one is listed.
pub(crate) fn most_recent_steamid(steam_dir: &Path) -> Option<String> {
    const MIN_STEAMID64: u64 = 76_561_197_960_265_728;
    let text = std::fs::read_to_string(steam_dir.join("config").join("loginusers.vdf")).ok()?;
    let doc = vdf::parse(&text);
    let users = doc.get("users")?.entries();
    let valid_id = |raw: &str| {
        let trimmed = raw.trim();
        trimmed
            .parse::<u64>()
            .ok()
            .filter(|&id| id >= MIN_STEAMID64)
            .map(|_| trimmed.to_string())
    };
    if let Some(id) = users.iter().find_map(|(steamid, user)| {
        let recent = user
            .get("MostRecent")
            .and_then(vdf::Vdf::as_str)
            .is_some_and(|v| v.trim() == "1")
            || user
                .get("AutoLogin")
                .and_then(vdf::Vdf::as_str)
                .is_some_and(|v| v.trim() == "1");
        recent.then(|| valid_id(steamid)).flatten()
    }) {
        return Some(id);
    }
    let valid: Vec<String> = users
        .iter()
        .filter_map(|(steamid, _)| valid_id(steamid))
        .collect();
    (valid.len() == 1)
        .then(|| valid.into_iter().next())
        .flatten()
}

/// Art the Steam client keeps for an app in `appcache/librarycache/<id>`:
/// directly in that folder for older apps, in hashed subfolders (one per
/// version of the image) for newer ones. Paths of existing files only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LocalArt {
    pub cover: Option<PathBuf>,
    pub hero: Option<PathBuf>,
    pub logo: Option<PathBuf>,
    pub header: Option<PathBuf>,
}

/// File names Steam uses for each image, best first.
const COVER_NAMES: [&str; 3] = [
    "library_600x900_2x.jpg",
    "library_600x900.jpg",
    "library_capsule.jpg",
];
const HERO_NAMES: [&str; 1] = ["library_hero.jpg"];
const LOGO_NAMES: [&str; 1] = ["logo.png"];
const HEADER_NAMES: [&str; 2] = ["library_header.jpg", "header.jpg"];

/// The cached art of `app_id`. Blocking: one folder listing per app.
pub(crate) fn local_art(steam_dir: &Path, app_id: &str) -> LocalArt {
    let root = steam_dir.join("appcache").join("librarycache").join(app_id);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return LocalArt::default();
    };
    // (name, modified, path) of every image in the folder and one level down.
    let mut files: Vec<(String, std::time::SystemTime, PathBuf)> = Vec::new();
    let mut add = |path: PathBuf| {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return;
        };
        let modified = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        files.push((name, modified, path));
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            for inner in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                add(inner.path());
            }
        } else {
            add(path);
        }
    }
    // The newest file of the best-ranked name: Steam leaves older versions
    // of an image behind when it fetches a new one.
    let pick = |names: &[&str]| {
        names.iter().find_map(|wanted| {
            files
                .iter()
                .filter(|(name, _, _)| name == wanted)
                .max_by_key(|(_, modified, _)| *modified)
                .map(|(_, _, path)| path.clone())
        })
    };
    LocalArt {
        cover: pick(&COVER_NAMES),
        hero: pick(&HERO_NAMES),
        logo: pick(&LOGO_NAMES),
        header: pick(&HEADER_NAMES),
    }
}

#[cfg(test)]
mod tests;

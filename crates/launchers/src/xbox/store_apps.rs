//! General installed Microsoft Store / UWP / MSIX app discovery and AUMID
//! validation, shared between automatic Xbox game scanning and the Windows
//! Add-game Microsoft Store picker.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    APPX_MANIFEST, CONTENT, GAME_CONFIG, GAMING_ROOT, GameConfig, Identity, Manifest,
    PLATFORM_PACKAGES, PackageArt, Source, asset_on_disk, find_file, gaming_folder,
    is_resource_ref, parse_appx_manifest, parse_game_config, parse_gaming_root, plain,
};

/// Prefixes of built-in Windows OS / runtime packages that should not clutter
/// the Microsoft Store game picker when they are not Gaming Services titles.
const SYSTEM_PACKAGE_PREFIXES: &[&str] = &[
    "windows.",
    "microsoftwindows.",
    "microsoft.windows.",
    "microsoft.ui.",
    "microsoft.vclibs.",
    "microsoft.net.",
    "microsoft.directx",
    "microsoft.services.store.",
    "microsoft.advertising.",
    "microsoft.languageexperiencepack",
    "microsoft.aad.",
    "microsoft.accounts",
    "microsoft.async",
    "microsoft.bioenrollment",
    "microsoft.creddialoghost",
    "microsoft.ecapp",
    "microsoft.lockapp",
    "microsoft.microsoftedge",
    "microsoft.win32webviewhost",
];

/// Exact built-in Windows Store utility and media extension packages excluded
/// from the picker unless Gaming Services or `MicrosoftGame.config` marks them
/// as a game.
const SYSTEM_PACKAGE_EXACT: &[&str] = &[
    "Microsoft.WindowsStore",
    "Microsoft.StorePurchaseApp",
    "Microsoft.DesktopAppInstaller",
    "Microsoft.SecHealthUI",
    "Microsoft.HEIFImageExtension",
    "Microsoft.HEVCVideoExtension",
    "Microsoft.VP9VideoExtensions",
    "Microsoft.WebMediaExtensions",
    "Microsoft.WebpImageExtension",
    "Microsoft.AV1VideoExtension",
    "Microsoft.RawImageExtension",
    "Microsoft.MPEG2VideoExtension",
    "Microsoft.GetHelp",
    "Microsoft.Getstarted",
    "Microsoft.WindowsFeedbackHub",
    "Microsoft.YourPhone",
    "Microsoft.ScreenSketch",
    "Microsoft.Paint",
    "Microsoft.WindowsCalculator",
    "Microsoft.WindowsNotepad",
    "Microsoft.WindowsCamera",
    "Microsoft.WindowsAlarms",
    "Microsoft.WindowsMaps",
    "Microsoft.WindowsSoundRecorder",
    "Microsoft.WindowsTerminal",
    "Microsoft.BingWeather",
    "Microsoft.BingNews",
    "Microsoft.BingSearch",
    "Microsoft.Todos",
    "Microsoft.OfficeHub",
    "Microsoft.MicrosoftOfficeHub",
    "Microsoft.OneDriveSync",
    "Microsoft.OutlookForWindows",
    "Microsoft.People",
    "Microsoft.PowerAutomateDesktop",
    "Microsoft.QuickAssist",
    "Microsoft.Copilot",
    "Microsoft.ZuneMusic",
    "Microsoft.ZuneVideo",
    "Microsoft.Photos",
    "Microsoft.Appconnector",
    "Clipchamp.Clipchamp",
    "MicrosoftCorporationII.QuickAssist",
    "MicrosoftCorporationII.MicrosoftFamily",
];

/// Crockford base32 alphabet used in 13-character Windows publisher IDs.
fn is_crockford_base32(b: u8) -> bool {
    matches!(
        b.to_ascii_lowercase(),
        b'0'..=b'9' | b'a'..=b'h' | b'j'..=b'k' | b'm'..=b'n' | b'p'..=b't' | b'v'..=b'z'
    )
}

/// Validates a Windows Application User Model ID (`<PackageFamilyName>!<AppId>`).
///
/// Rejects whitespace, control characters, quotes, path separators, or
/// malformed package family names so launch URIs cannot be injected.
pub fn validate_aumid(aumid: &str) -> bool {
    let Some((family, app_id)) = aumid.split_once('!') else {
        return false;
    };
    if app_id.contains('!') || app_id.is_empty() || app_id.len() > 128 {
        return false;
    }
    if !app_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return false;
    }
    let Some((name, publisher_id)) = family.rsplit_once('_') else {
        return false;
    };
    if name.is_empty() || name.len() > 128 || publisher_id.len() != 13 {
        return false;
    }
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        && publisher_id.bytes().all(is_crockford_base32)
}

/// The Windows shell activation URI for an AUMID (`shell:AppsFolder\<aumid>`).
pub fn launch_uri_for_aumid(aumid: &str) -> String {
    format!("shell:AppsFolder\\{aumid}")
}

/// Whether `identity_name` is an OS/runtime/utility package rather than a user
/// game or installable Store app.
pub fn is_system_package(identity_name: &str) -> bool {
    let lower = identity_name.to_ascii_lowercase();
    PLATFORM_PACKAGES
        .iter()
        .any(|p| p.eq_ignore_ascii_case(identity_name))
        || SYSTEM_PACKAGE_EXACT
            .iter()
            .any(|p| p.eq_ignore_ascii_case(identity_name))
        || SYSTEM_PACKAGE_PREFIXES
            .iter()
            .any(|prefix| lower.starts_with(prefix))
}

/// An installed Microsoft Store / UWP / MSIX application discoverable on Windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreApp {
    /// `<PackageFamilyName>!<AppId>`.
    pub aumid: String,
    pub family_name: String,
    pub title: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub install_dir: PathBuf,
    pub executable: Option<String>,
    pub store_id: Option<String>,
    pub art: PackageArt,
    /// True when the package has a `MicrosoftGame.config`, sits in a gaming
    /// root, or is registered with Gaming Services.
    pub is_game: bool,
}

impl StoreApp {
    pub fn launch_uri(&self) -> String {
        launch_uri_for_aumid(&self.aumid)
    }
}

/// Extracts launchable [`StoreApp`] entries from a package's manifest and
/// optional `MicrosoftGame.config`.
pub fn store_apps_from_package(
    dir: &Path,
    manifest: Option<&Manifest>,
    config: Option<&GameConfig>,
    source: Source,
    folder_title: Option<&str>,
    resolve: &dyn Fn(&Identity, &str) -> Option<String>,
) -> Vec<StoreApp> {
    if manifest.is_some_and(|m| m.is_framework) {
        return Vec::new();
    }
    let Some(identity) = manifest
        .map(|m| &m.identity)
        .or(config.map(|c| &c.identity))
        .filter(|i| !i.name.is_empty() && !i.publisher.is_empty())
    else {
        return Vec::new();
    };
    if PLATFORM_PACKAGES
        .iter()
        .any(|p| identity.name.eq_ignore_ascii_case(p))
    {
        return Vec::new();
    }
    let is_game = source != Source::Other || config.is_some();
    if !is_game && is_system_package(&identity.name) {
        return Vec::new();
    }

    let text = |s: Option<&String>| -> Option<String> {
        let s = s?.trim();
        if s.is_empty() {
            None
        } else if is_resource_ref(s) {
            resolve(identity, s).filter(|r| !r.trim().is_empty())
        } else {
            Some(s.to_string())
        }
    };
    let publisher = text(config.and_then(|c| c.publisher_display_name.as_ref()))
        .or_else(|| text(manifest.and_then(|m| m.publisher_display_name.as_ref())));
    let version = Some(identity.version.clone()).filter(|v| !v.is_empty());
    let family_name = identity.family_name();
    let pick = |candidates: &[Option<&String>]| -> Option<PathBuf> {
        candidates
            .iter()
            .flatten()
            .find_map(|logical| asset_on_disk(dir, logical))
    };

    let apps = manifest.map(|m| m.applications.as_slice()).unwrap_or(&[]);
    if let Some(cfg) = config {
        let Some(exe) = cfg.executables.iter().find(|e| e.is_pc_game()) else {
            return Vec::new();
        };
        let app = apps
            .iter()
            .find(|a| {
                exe.id
                    .as_deref()
                    .is_some_and(|id| a.id.eq_ignore_ascii_case(id))
                    || a.executable
                        .as_deref()
                        .is_some_and(|x| x.eq_ignore_ascii_case(&exe.name))
            })
            .or_else(|| apps.first());
        let app_id = match app {
            Some(app) => app.id.clone(),
            None if manifest.is_none() => exe.id.clone().unwrap_or_else(|| "Game".into()),
            None => return Vec::new(),
        };
        let aumid = format!("{family_name}!{app_id}");
        if !validate_aumid(&aumid) {
            return Vec::new();
        }
        let title = plain(exe.override_display_name.as_ref())
            .map(str::to_string)
            .or_else(|| text(cfg.display_name.as_ref()))
            .or_else(|| text(app.and_then(|a| a.display_name.as_ref())))
            .or_else(|| text(manifest.and_then(|m| m.display_name.as_ref())))
            .or_else(|| folder_title.map(str::to_string))
            .unwrap_or_else(|| identity.name.clone());
        let art = PackageArt {
            square: pick(&[
                cfg.square480.as_ref(),
                app.and_then(|a| a.square310.as_ref()),
                cfg.square150.as_ref(),
                app.and_then(|a| a.square150.as_ref()),
                cfg.store_logo.as_ref(),
                manifest.and_then(|m| m.logo.as_ref()),
            ]),
            wide: pick(&[
                cfg.splash.as_ref(),
                app.and_then(|a| a.splash.as_ref()),
                app.and_then(|a| a.wide310.as_ref()),
            ]),
            icon: pick(&[
                cfg.square44.as_ref(),
                app.and_then(|a| a.square44.as_ref()),
                cfg.store_logo.as_ref(),
                manifest.and_then(|m| m.logo.as_ref()),
            ]),
        };
        return vec![StoreApp {
            aumid,
            family_name,
            title,
            publisher,
            version,
            install_dir: dir.to_path_buf(),
            executable: Some(exe.name.clone()),
            store_id: cfg.store_id.clone(),
            art,
            is_game: true,
        }];
    }

    let mut out = Vec::new();
    for app in apps {
        if app
            .app_list_entry
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("none"))
        {
            continue;
        }
        let aumid = format!("{family_name}!{}", app.id);
        if !validate_aumid(&aumid) {
            continue;
        }
        let title = text(app.display_name.as_ref())
            .or_else(|| text(manifest.and_then(|m| m.display_name.as_ref())))
            .or_else(|| folder_title.map(str::to_string))
            .unwrap_or_else(|| identity.name.clone());
        let art = PackageArt {
            square: pick(&[
                app.square310.as_ref(),
                app.square150.as_ref(),
                manifest.and_then(|m| m.logo.as_ref()),
            ]),
            wide: pick(&[app.splash.as_ref(), app.wide310.as_ref()]),
            icon: pick(&[
                app.square44.as_ref(),
                manifest.and_then(|m| m.logo.as_ref()),
            ]),
        };
        out.push(StoreApp {
            aumid,
            family_name: family_name.clone(),
            title,
            publisher: publisher.clone(),
            version: version.clone(),
            install_dir: dir.to_path_buf(),
            executable: app.executable.clone(),
            store_id: None,
            art,
            is_game,
        });
    }
    out
}

/// Reads all launchable [`StoreApp`] entries from a package folder on disk.
pub fn read_store_apps(
    dir: &Path,
    source: Source,
    folder_title: Option<&str>,
    resolve: &dyn Fn(&Identity, &str) -> Option<String>,
) -> Vec<StoreApp> {
    let read = |name: &str| -> Option<Vec<u8>> {
        let path = find_file(dir, name)?;
        fs::read(&path).ok()
    };
    let config = read(GAME_CONFIG).and_then(|b| parse_game_config(&b).ok());
    let manifest = read(APPX_MANIFEST).and_then(|b| parse_appx_manifest(&b).ok());
    if config.is_none() && manifest.is_none() {
        return Vec::new();
    }
    store_apps_from_package(
        dir,
        manifest.as_ref(),
        config.as_ref(),
        source,
        folder_title,
        resolve,
    )
}

/// Collects and deduplicates installed Microsoft Store apps across gaming
/// roots, Gaming Services package folders, and general AppModel package
/// folders. Detected games sort first, then alphabetically by title.
pub fn scan_store_apps(
    drives: &[PathBuf],
    gaming_services_dirs: &[PathBuf],
    user_package_dirs: &[PathBuf],
    resolve: &dyn Fn(&Identity, &str) -> Option<String>,
) -> Vec<StoreApp> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |app: StoreApp| {
        if seen.insert(app.aumid.to_ascii_lowercase()) {
            out.push(app);
        }
    };

    for drive in drives {
        let Ok(bytes) = fs::read(drive.join(GAMING_ROOT)) else {
            continue;
        };
        let Ok(folders) = parse_gaming_root(&bytes) else {
            continue;
        };
        for folder in folders.iter().filter_map(|f| gaming_folder(drive, f)) {
            let Ok(entries) = fs::read_dir(&folder) else {
                continue;
            };
            let mut games: Vec<PathBuf> = entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .collect();
            games.sort();
            for game_dir in games {
                let content = game_dir.join(CONTENT);
                if !content.is_dir() {
                    continue;
                }
                let title = game_dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned());
                for app in read_store_apps(&content, Source::GamingRoot, title.as_deref(), resolve)
                {
                    push(app);
                }
            }
        }
    }

    for dir in gaming_services_dirs.iter().filter(|d| d.is_dir()) {
        for app in read_store_apps(dir, Source::GamingServices, None, resolve) {
            push(app);
        }
    }

    for dir in user_package_dirs.iter().filter(|d| d.is_dir()) {
        for app in read_store_apps(dir, Source::Other, None, resolve) {
            push(app);
        }
    }

    out.sort_by(|a, b| {
        (!a.is_game)
            .cmp(&!b.is_game)
            .then_with(|| {
                a.title
                    .to_ascii_lowercase()
                    .cmp(&b.title.to_ascii_lowercase())
            })
            .then_with(|| {
                a.aumid
                    .to_ascii_lowercase()
                    .cmp(&b.aumid.to_ascii_lowercase())
            })
    });
    out
}

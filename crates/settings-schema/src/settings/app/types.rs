//! Supporting enum and struct types for [`super::AppSettings`].

use serde::{Deserialize, Serialize};

/// Layout of the Stores → Deals view (`iroriDealsLayout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DealsLayout {
    #[default]
    Grid,
    List,
}

/// What the library shows above the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryTopSection {
    Disabled,
    #[default]
    RecentlyPlayed,
    RecentlyPlayedInstalled,
    Favourites,
}

/// How Irori appears in the system tray, mapped onto the persisted Heroic and
/// Irori booleans (`noTrayIcon`, `darkTrayIcon`, `iroriGenericTrayIcon`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrayIconMode {
    /// No system tray icon (`noTrayIcon = true`).
    Off,
    /// Irori's full-color logo.
    #[default]
    Show,
    /// Desktop icon theme's generic games icon (`applications-games`, Linux only).
    Generic,
    /// Irori's flat monochrome silhouette (`app.irori.Irori-symbolic.svg`).
    Silhouette,
}

impl TrayIconMode {
    /// Resolve the effective mode from the persisted boolean flags for `host`.
    pub fn from_flags(
        no_tray_icon: bool,
        dark_tray_icon: bool,
        generic_tray_icon: bool,
        host: irori_core::HostPlatform,
    ) -> Self {
        if no_tray_icon {
            Self::Off
        } else if generic_tray_icon && host == irori_core::HostPlatform::Linux {
            Self::Generic
        } else if dark_tray_icon {
            Self::Silhouette
        } else {
            Self::Show
        }
    }

    /// Canonical `(no_tray_icon, dark_tray_icon, generic_tray_icon)` triple.
    pub const fn to_flags(self) -> (bool, bool, bool) {
        match self {
            Self::Off => (true, false, false),
            Self::Show => (false, false, false),
            Self::Generic => (false, false, true),
            Self::Silhouette => (false, true, false),
        }
    }
}

/// Snapshots of each game's saves kept by default (`iroriSaveSnapshots`).
pub const DEFAULT_SAVE_SNAPSHOTS: u32 = 5;

/// Other launchers Irori keeps in sync with (`iroriLauncherImports`): read
/// again at start and every quarter of an hour, and only the games not seen
/// before are imported. Their own files are only read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherImports {
    pub heroic: bool,
    pub lutris: bool,
    pub bottles: bool,
    pub faugus: bool,
}

impl LauncherImports {
    pub fn any(&self) -> bool {
        self.heroic || self.lutris || self.bottles || self.faugus
    }
}

/// How long a desktop notification with buttons stays up
/// (`iroriNotificationTime`). Values a newer Irori writes read as the
/// default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum NotificationTime {
    /// The desktop's own setting (5 seconds on KDE Plasma).
    #[serde(rename = "desktop")]
    Desktop,
    #[serde(rename = "10")]
    Seconds10,
    #[default]
    #[serde(rename = "15")]
    Seconds15,
    #[serde(rename = "30")]
    Seconds30,
    /// Until the user closes it.
    #[serde(rename = "dismiss")]
    UntilDismissed,
}

impl NotificationTime {
    /// The time to ask the desktop for: `None` for its own setting,
    /// `Duration::ZERO` for until dismissed.
    pub fn duration(self) -> Option<std::time::Duration> {
        let secs = |s| Some(std::time::Duration::from_secs(s));
        match self {
            NotificationTime::Desktop => None,
            NotificationTime::Seconds10 => secs(10),
            NotificationTime::Seconds15 => secs(15),
            NotificationTime::Seconds30 => secs(30),
            NotificationTime::UntilDismissed => Some(std::time::Duration::ZERO),
        }
    }
}

impl<'de> Deserialize<'de> for NotificationTime {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(match value.as_str().unwrap_or_default() {
            "desktop" => NotificationTime::Desktop,
            "10" => NotificationTime::Seconds10,
            "15" => NotificationTime::Seconds15,
            "30" => NotificationTime::Seconds30,
            "dismiss" => NotificationTime::UntilDismissed,
            _ => NotificationTime::Seconds15,
        })
    }
}

/// Resolve the default games and extras folders for `AppSettings::default()`.
/// When running with a Windows `portable` root, both stay inside that root.
pub(crate) fn default_folders_for(
    home: &std::path::Path,
    download_dir: Option<std::path::PathBuf>,
    portable_root: Option<std::path::PathBuf>,
) -> (std::path::PathBuf, std::path::PathBuf) {
    if let Some(root) = portable_root {
        return (root.join("Games"), root.join("Downloads"));
    }
    let games = home.join("Games").join("Irori");
    let extras = download_dir
        .unwrap_or_else(|| home.join("Downloads"))
        .join("Irori");
    (games, extras)
}

/// Another folder games can install into beside `defaultInstallPath`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LibraryFolder {
    /// What the user calls it; empty only for the default install folder.
    pub name: String,
    /// As the user chose it (`~` unexpanded).
    pub path: String,
}

impl LibraryFolder {
    /// Whether this is the default install folder (`defaultInstallPath`).
    pub fn is_default(&self) -> bool {
        self.name.is_empty()
    }
}

/// Whether two folders as the user wrote them are one folder.
pub fn same_folder(a: &str, b: &str) -> bool {
    irori_core::paths::same_dir(
        &irori_core::paths::expand_home(a.trim()),
        &irori_core::paths::expand_home(b.trim()),
    )
}

/// A folder's own name (`SD card` for `/run/media/me/SD card`), for a
/// library folder the user gave no name.
pub fn folder_name(path: &str) -> String {
    let path = path.trim().trim_end_matches(['/', '\\']);
    path.rsplit(['/', '\\'])
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(path)
        .to_string()
}

/// The library folder holding `install` (an installed game's folder): the
/// one whose folder is the longest start of it.
pub fn library_folder_of(folders: &[LibraryFolder], install: &std::path::Path) -> Option<usize> {
    folders
        .iter()
        .enumerate()
        .filter(|(_, f)| !f.path.trim().is_empty())
        .map(|(i, f)| (i, irori_core::paths::expand_home(f.path.trim())))
        .filter(|(_, root)| install.starts_with(root))
        .max_by_key(|(_, root)| root.components().count())
        .map(|(i, _)| i)
}
/// Whether a store's games get a folder of the store's own with
/// `iroriInstallPerStore`: the stores Irori downloads games from.
pub(super) fn installs_per_store(runner: &irori_core::Runner) -> bool {
    matches!(
        runner,
        irori_core::Runner::Legendary
            | irori_core::Runner::Gog
            | irori_core::Runner::Nile
            | irori_core::Runner::Zoom
            | irori_core::Runner::Itch
            | irori_core::Runner::GameJolt
            | irori_core::Runner::Xbox
            | irori_core::Runner::BattleNet
            | irori_core::Runner::Recomp
            | irori_core::Runner::Extension(_)
    )
}

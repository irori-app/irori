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
    /// Irori's flat monochrome silhouette (`irori-symbolic.svg`).
    Silhouette,
}

impl TrayIconMode {
    /// Resolve the effective mode from the persisted boolean flags for `host`.
    pub fn from_flags(
        no_tray_icon: bool,
        dark_tray_icon: bool,
        generic_tray_icon: bool,
        host: crate::HostPlatform,
    ) -> Self {
        if no_tray_icon {
            Self::Off
        } else if generic_tray_icon && host == crate::HostPlatform::Linux {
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

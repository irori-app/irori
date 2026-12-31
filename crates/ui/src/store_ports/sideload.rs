//! Narrow sideload capability port (manual app CRUD, folder/installer scanning,
//! and Wine prefix executable detection).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, GameInfo, InstallPlatform};
use irori_platform::prefix_diff;
use serde::{Deserialize, Serialize};

pub use prefix_diff::{PrefixDirSnapshot, has_gog_product_info, normalize_detected_install_folder};

/// Platform of a sideloaded app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SideloadPlatform {
    #[default]
    Windows,
    Linux,
    Mac,
    Browser,
}

impl SideloadPlatform {
    pub fn install_platform(self) -> InstallPlatform {
        match self {
            SideloadPlatform::Windows => InstallPlatform::Windows,
            SideloadPlatform::Linux => InstallPlatform::Linux,
            SideloadPlatform::Mac => InstallPlatform::Mac,
            SideloadPlatform::Browser => InstallPlatform::Browser,
        }
    }

    pub fn from_install_platform(platform: InstallPlatform) -> Option<Self> {
        match platform {
            InstallPlatform::Windows => Some(SideloadPlatform::Windows),
            InstallPlatform::Linux => Some(SideloadPlatform::Linux),
            InstallPlatform::Browser => Some(SideloadPlatform::Browser),
            InstallPlatform::Mac => Some(SideloadPlatform::Mac),
        }
    }
}

/// How a sideloaded app's running session is tracked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum SessionTrack {
    #[default]
    Auto,
    Process {
        query: String,
    },
    Folder {
        folder: PathBuf,
    },
}

impl SessionTrack {
    pub fn is_auto(&self) -> bool {
        matches!(self, Self::Auto)
    }
}

/// An app added manually by the user.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SideloadApp {
    pub title: String,
    pub executable: Option<PathBuf>,
    pub platform: SideloadPlatform,
    pub browser_url: Option<String>,
    pub custom_user_agent: Option<String>,
    pub launch_fullscreen: bool,
    pub cover_art: Option<String>,
    pub background_art: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_art: Option<String>,
    pub install_folder: Option<PathBuf>,
    pub launcher_args: String,
    pub description: Option<String>,
    pub developer: Option<String>,
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    pub launch_link: Option<String>,
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flatpak_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms_store_aumid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_entry_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub try_exec: Option<String>,
    #[serde(default, skip_serializing_if = "SessionTrack::is_auto")]
    pub track: SessionTrack,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_path_hint: Option<String>,
}

impl SideloadApp {
    /// Folder holding the app's files: `install_folder`, else the executable's folder.
    pub fn install_dir(&self) -> Option<PathBuf> {
        self.install_folder.clone().or_else(|| {
            let exe = self.executable.as_deref()?;
            let dir = if exe.extension().is_some_and(|e| e == "app") {
                Some(exe)
            } else {
                exe.parent()
            };
            dir.filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
        })
    }
}

/// What a discovered game in a scanned folder came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundKind {
    Program,
    DesktopEntry,
    Shortcut,
    AppBundle,
}

/// One game discovered in a scanned folder or dropped file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundGame {
    pub title: String,
    pub executable: PathBuf,
    pub platform: SideloadPlatform,
    pub args: String,
    pub install_folder: Option<PathBuf>,
    pub icon: Option<PathBuf>,
    pub kind: FoundKind,
    pub others: Vec<(PathBuf, SideloadPlatform)>,
}

/// An installed Microsoft Store / UWP / MSIX app discovered on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsStoreApp {
    pub aumid: String,
    pub family_name: String,
    pub title: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub install_dir: PathBuf,
    pub executable: Option<String>,
    pub store_id: Option<String>,
    pub icon_path: Option<PathBuf>,
    pub square_art: Option<PathBuf>,
    pub wide_art: Option<PathBuf>,
    pub is_game: bool,
}

/// One candidate executable discovered after running a Windows installer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledCandidate {
    pub executable: PathBuf,
    pub args: String,
    pub install_folder: Option<PathBuf>,
    pub label: Option<String>,
    pub from_shortcut: bool,
}

/// Snapshot of executables, shortcuts, and registry dirs present in a Wine
/// prefix before an installer runs.
#[derive(Debug, Default, Clone)]
pub struct PrefixSnapshot {
    pub shortcuts: HashSet<PathBuf>,
    pub executables: HashSet<PathBuf>,
    pub reg_dirs: HashSet<PathBuf>,
}

/// Result of scanning a prefix after an installer finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectionOutcome {
    None,
    Picked(InstalledCandidate),
    Ambiguous(Vec<InstalledCandidate>),
}

/// Capability trait exposing sideloaded app CRUD and game/installer scanning
/// without depending on `irori-sideload`.
#[irori_core::async_trait]
pub trait SideloadPort: Send + Sync {
    fn app(&self, app_name: &str) -> Option<SideloadApp>;
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>>;
    fn games(&self) -> Vec<Arc<GameInfo>>;
    fn validate_app(&self, app: &SideloadApp) -> Result<()>;
    fn validate_synced_app(&self, app: &SideloadApp) -> Result<()>;
    fn validate_uninstalled_app(&self, app: &SideloadApp) -> Result<()>;
    async fn add_app(&self, app: SideloadApp) -> Result<GameId>;
    async fn add_uninstalled_app(&self, app: SideloadApp) -> Result<GameId>;
    async fn edit_app(&self, app_name: &str, app: SideloadApp) -> Result<()>;
    async fn edit_synced_app(&self, app_name: &str, app: SideloadApp) -> Result<()>;
    async fn edit_uninstalled_app(&self, app_name: &str, app: SideloadApp) -> Result<()>;
    async fn remove_app(&self, app_name: &str, delete_files: bool) -> Result<()>;

    fn reconcile_install_folder(
        &self,
        old_exe: Option<&Path>,
        new_exe: Option<&Path>,
        old_install_folder: Option<&Path>,
        keep_explicit: bool,
    ) -> Option<PathBuf>;

    fn scan_folder(&self, root: &Path) -> Vec<FoundGame>;
    fn scan_extracted_game(&self, root: &Path) -> Option<FoundGame>;
    fn game_of_file(&self, file: &Path) -> Option<FoundGame>;
    fn capture_prefix_snapshot(&self, prefix: &Path, extra_dir: Option<&Path>) -> PrefixSnapshot;
    fn detect_installed_executables(
        &self,
        prefix: &Path,
        title: &str,
        installer: &Path,
        extra_dir: Option<&Path>,
        before: &PrefixSnapshot,
    ) -> DetectionOutcome;

    /// Installed Microsoft Store / UWP / MSIX apps on Windows (empty elsewhere).
    fn list_ms_store_apps(&self) -> Vec<MsStoreApp> {
        Vec::new()
    }

    /// Installed native Linux desktop apps discovered from freedesktop `.desktop` entries.
    async fn list_desktop_apps(&self) -> Result<irori_core_io::desktop_apps::DesktopAppsHostState> {
        irori_core_io::desktop_apps::list_installed_apps().await
    }
}

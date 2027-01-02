//! The sideloaded-app model: what the user enters in the "Add app" dialog,
//! how it is validated, persisted and turned into a library entry.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::paths::expand_home;
use irori_core::{GameInfo, InstallPlatform, InstalledInfo, Runner};
use serde::{Deserialize, Serialize};

/// Platform of a sideloaded app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SideloadPlatform {
    /// A Windows executable run through Wine/Proton.
    #[default]
    Windows,
    /// A native Linux executable or script.
    Linux,
    /// A macOS executable or application bundle.
    Mac,
    /// A web app opened by URL.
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

    /// `None` for platforms that cannot run on a Linux host (macOS).
    pub fn from_install_platform(platform: InstallPlatform) -> Option<Self> {
        match platform {
            InstallPlatform::Windows => Some(SideloadPlatform::Windows),
            InstallPlatform::Linux => Some(SideloadPlatform::Linux),
            InstallPlatform::Browser => Some(SideloadPlatform::Browser),
            InstallPlatform::Mac => Some(SideloadPlatform::Mac),
        }
    }
}

/// How Irori follows a running sideloaded game session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SessionTrack {
    /// Follow the launched process group (default).
    #[default]
    Auto,
    /// Follow any running process whose name or command line contains `query`.
    Process { query: String },
    /// Follow processes running from `folder`.
    Folder { folder: PathBuf },
}

impl SessionTrack {
    pub fn is_auto(&self) -> bool {
        matches!(self, Self::Auto)
    }
}

/// An app the user added manually, as entered in the add/edit dialog.
///
/// Art fields accept a URL (`https://…`, `file://…`) or a local path; local
/// paths are exposed to the library as `file://` URLs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SideloadApp {
    pub title: String,
    /// Absolute path of the program to run. Unused for browser apps.
    pub executable: Option<PathBuf>,
    pub platform: SideloadPlatform,
    /// Address of a browser app. A missing scheme is completed with `https://`.
    pub browser_url: Option<String>,
    /// User agent for a browser app; opens it in a dedicated app window.
    pub custom_user_agent: Option<String>,
    /// Open a browser app full screen in a dedicated app window.
    pub launch_fullscreen: bool,
    /// Vertical library tile art.
    pub cover_art: Option<String>,
    /// Wide hero/background art.
    pub background_art: Option<String>,
    /// Custom shortcut/app icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_art: Option<String>,
    /// Folder the app's files live in; defaults to the executable's folder.
    /// This is what "delete files" removes on uninstall.
    pub install_folder: Option<PathBuf>,
    /// Arguments always passed to the executable (shell-style quoting).
    pub launcher_args: String,
    pub description: Option<String>,
    pub developer: Option<String>,
    /// A date or year, year first (`2024`, `2024-05-30`).
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    /// A link another launcher starts the game from
    /// (`playnite://playnite/start/<id>`), Windows only. Such an app needs
    /// no executable: Irori opens the link, the session follows the
    /// processes running from `install_folder`, and removing the app never
    /// deletes that folder, which belongs to the other launcher.
    pub launch_link: Option<String>,
    /// A command line that starts a Linux or macOS game in place of
    /// `executable` (`flatpak run org.example.Game`, `./start.sh --hd`),
    /// split by this system's rules and run without a shell in the install
    /// folder (or `$HOME` when no folder is set).
    pub command: Option<String>,
    /// Flatpak application ID (Linux only, e.g. `org.prismlauncher.PrismLauncher`).
    /// Needs no executable or install folder, ignores `targetExe`, and never
    /// deletes app data on removal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flatpak_id: Option<String>,
    /// Windows Application User Model ID (`<PackageFamilyName>!<AppId>`) for
    /// Microsoft Store / UWP / MSIX apps (Windows only). Launched through
    /// `shell:AppsFolder\<aumid>`, keeps presence independent of versioned
    /// `WindowsApps` folder renames, and never deletes app files on removal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms_store_aumid: Option<String>,
    /// Optional session tracking override for games started through an
    /// intermediate launcher (for example Prism Launcher opening Minecraft).
    #[serde(default, skip_serializing_if = "SessionTrack::is_auto")]
    pub track: SessionTrack,
    /// Path or command the app had on another computer over Library Sync,
    /// shown as a hint until a local program is chosen here. Never executed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_path_hint: Option<String>,
}

/// Schemes [`SideloadApp::launch_link`] may use: launchers that start a game
/// by a link of their own.
const LAUNCH_LINK_SCHEMES: [&str; 1] = ["playnite"];

impl SideloadApp {
    /// The file or folder whose presence makes the app installed: the
    /// install folder of an app another launcher starts, else the program.
    pub fn presence_path(&self) -> Option<&Path> {
        if self.flatpak_id.is_some() || self.ms_store_aumid.is_some() {
            None
        } else if self.launch_link.is_some() {
            self.install_folder.as_deref()
        } else if self.command.is_some() {
            self.executable
                .as_deref()
                .or(self.install_folder.as_deref())
        } else {
            self.executable.as_deref()
        }
    }

    /// The program and arguments of [`SideloadApp::command`]: the first
    /// word (with `~` expanded) and the rest. `None` without a command.
    pub fn command_line(&self) -> Option<(PathBuf, Vec<String>)> {
        let mut words = irori_core::cmd_spec::split_args(self.command.as_deref()?).into_iter();
        let program = expand_home(&words.next()?);
        Some((program, words.collect()))
    }

    /// Folder holding the app's files: `install_folder`, else the executable's folder.
    pub fn install_dir(&self) -> Option<PathBuf> {
        self.install_folder
            .clone()
            .or_else(|| self.executable.as_deref().and_then(default_install_dir))
    }

    fn normalize_common(&mut self) -> Result<()> {
        self.title = self.title.trim().to_string();
        if self.title.is_empty() {
            bail!("Enter a title for the app");
        }
        self.cover_art = non_empty(self.cover_art.take());
        self.background_art = non_empty(self.background_art.take());
        self.icon_art = non_empty(self.icon_art.take());
        self.description = non_empty(self.description.take());
        self.developer = non_empty(self.developer.take());
        self.release_date = non_empty(self.release_date.take());
        self.genres = std::mem::take(&mut self.genres)
            .into_iter()
            .filter_map(|g| non_empty(Some(g)))
            .collect();
        Ok(())
    }

    /// Trim and validate the user's input. Browser apps get a complete URL and
    /// lose executable fields; other apps need an absolute executable path and
    /// lose browser fields.
    pub fn normalized(mut self) -> Result<Self> {
        self.normalize_common()?;
        self.launcher_args = self.launcher_args.replace('\0', "").trim().to_string();
        self.launch_link = non_empty(self.launch_link);
        self.command = non_empty(self.command);
        // Once an app is saved with a local target, any remote sync hint is obsolete.
        self.remote_path_hint = None;
        self.flatpak_id = non_empty(self.flatpak_id);
        self.ms_store_aumid = non_empty(self.ms_store_aumid);
        self.track = normalize_track(self.track)?;
        if let Some(aumid) = &self.ms_store_aumid {
            if self.platform != SideloadPlatform::Windows
                || self.launch_link.is_some()
                || self.command.is_some()
                || self.flatpak_id.is_some()
            {
                bail!("Microsoft Store apps are supported on Windows only");
            }
            if !irori_launchers_data::xbox::validate_aumid(aumid) {
                bail!("\"{aumid}\" is not a valid Microsoft Store application ID");
            }
            self.install_folder = match self.install_folder {
                Some(p) if !p.as_os_str().is_empty() => Some(absolute(&p, "install folder")?),
                _ => None,
            };
            // Optional executable hint (relative filename or absolute path) used
            // only as a fallback process name for playtime tracking.
            self.executable = self
                .executable
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| expand_home(&p.to_string_lossy()));
            self.launcher_args.clear();
            self.browser_url = None;
            self.custom_user_agent = None;
            self.launch_fullscreen = false;
            return Ok(self);
        }
        if let Some(flatpak_id) = &self.flatpak_id {
            if self.platform != SideloadPlatform::Linux || self.launch_link.is_some() {
                bail!("Flatpak apps are supported on Linux only");
            }
            if !irori_core_io::flatpak::is_valid_app_id(flatpak_id) {
                bail!("\"{flatpak_id}\" is not a valid Flatpak application ID");
            }
            self.executable = None;
            self.install_folder = None;
            self.command = None;
            self.browser_url = None;
            self.custom_user_agent = None;
            self.launch_fullscreen = false;
            return Ok(self);
        }
        if let Some(command) = &self.command {
            if !matches!(
                self.platform,
                SideloadPlatform::Linux | SideloadPlatform::Mac
            ) || self.launch_link.is_some()
            {
                bail!("A command can only start a Linux or macOS game");
            }
            check_command(command)?;
            self.install_folder = match self.install_folder {
                Some(p) if !p.as_os_str().is_empty() => Some(absolute(&p, "install folder")?),
                _ => None,
            };
            self.executable = match self.executable {
                Some(p) if !p.as_os_str().is_empty() => Some(absolute(&p, "executable")?),
                _ => None,
            };
            self.browser_url = None;
            self.custom_user_agent = None;
            self.launch_fullscreen = false;
            return Ok(self);
        }
        if let Some(link) = &self.launch_link {
            let valid =
                url::Url::parse(link).is_ok_and(|u| LAUNCH_LINK_SCHEMES.contains(&u.scheme()));
            if !valid || self.platform != SideloadPlatform::Windows {
                bail!("\"{link}\" is not a link Irori can start a game from");
            }
            let folder = self
                .install_folder
                .filter(|p| !p.as_os_str().is_empty())
                .context("Choose the folder the game is installed in")?;
            self.install_folder = Some(absolute(&folder, "install folder")?);
            self.executable = match self.executable {
                Some(p) if !p.as_os_str().is_empty() => Some(absolute(&p, "executable")?),
                _ => None,
            };
            self.browser_url = None;
            self.custom_user_agent = None;
            self.launch_fullscreen = false;
            return Ok(self);
        }
        match self.platform {
            SideloadPlatform::Browser => {
                let url =
                    non_empty(self.browser_url).context("Enter the address of the web app")?;
                self.browser_url = Some(normalize_url(&url)?);
                self.custom_user_agent = non_empty(self.custom_user_agent);
                self.executable = None;
                self.install_folder = None;
                self.track = SessionTrack::Auto;
            }
            SideloadPlatform::Windows | SideloadPlatform::Linux | SideloadPlatform::Mac => {
                let exe = self
                    .executable
                    .filter(|p| !p.as_os_str().is_empty())
                    .context("Choose the executable to run")?;
                self.executable = Some(absolute(&exe, "executable")?);
                self.install_folder = match self.install_folder {
                    Some(p) if !p.as_os_str().is_empty() => Some(absolute(&p, "install folder")?),
                    _ => None,
                };
                self.browser_url = None;
                self.custom_user_agent = None;
                self.launch_fullscreen = false;
            }
        }
        Ok(self)
    }

    /// Trim and validate an entry created from another computer over Library
    /// Sync. Non-browser apps never carry a remote executable, install folder,
    /// command, or launch link: they stay unlinked until the user points them
    /// at a local program on this computer.
    pub fn normalized_synced(mut self) -> Result<Self> {
        self.normalize_common()?;
        self.remote_path_hint = non_empty(self.remote_path_hint);
        self.executable = None;
        self.install_folder = None;
        self.command = None;
        self.launch_link = None;
        self.flatpak_id = None;
        self.ms_store_aumid = None;
        self.track = SessionTrack::Auto;
        self.launcher_args.clear();
        match self.platform {
            SideloadPlatform::Browser => {
                let url =
                    non_empty(self.browser_url).context("Enter the address of the web app")?;
                self.browser_url = Some(normalize_url(&url)?);
                self.custom_user_agent = non_empty(self.custom_user_agent);
                self.remote_path_hint = None;
            }
            SideloadPlatform::Windows | SideloadPlatform::Linux | SideloadPlatform::Mac => {
                self.browser_url = None;
                self.custom_user_agent = None;
                self.launch_fullscreen = false;
            }
        }
        Ok(self)
    }

    /// Trim and validate a manually tracked app saved without a local
    /// executable yet. Web apps cannot be saved as uninstalled.
    pub fn normalized_uninstalled(mut self) -> Result<Self> {
        self.normalize_common()?;
        if self.platform == SideloadPlatform::Browser {
            bail!("Web apps cannot be saved as uninstalled");
        }
        self.remote_path_hint = None;
        self.executable = None;
        self.install_folder = None;
        self.command = None;
        self.launch_link = None;
        self.flatpak_id = None;
        self.ms_store_aumid = None;
        self.track = SessionTrack::Auto;
        self.launcher_args.clear();
        self.browser_url = None;
        self.custom_user_agent = None;
        self.launch_fullscreen = false;
        Ok(self)
    }
}

/// One persisted app with its library id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoredApp {
    pub app_name: String,
    /// Stable Wine prefix folder name kept across renames once a prefix exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix_name: Option<String>,
    #[serde(flatten)]
    pub app: SideloadApp,
}

/// Shape of `library.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LibraryFile {
    pub version: u32,
    pub apps: Vec<StoredApp>,
}

pub(crate) const LIBRARY_VERSION: u32 = 1;

/// Compact fields of [`StoredApp`] not already carried by [`GameInfo`].
/// Omitted from `State::extras` when every field is default/empty.
/// (`explicit_install_folder` is tracked separately in a 1-bit-per-game bitset
/// on `State` so games whose `install_folder` matches `executable.parent()`
/// allocate zero `AppExtras` entries.)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AppExtras {
    /// Explicit `install_folder` when it differs from `install.install_path`.
    pub install_folder: Option<PathBuf>,
    pub launcher_args: String,
    pub launch_link: Option<String>,
    pub command: Option<String>,
    pub track: SessionTrack,
    /// Original `cover_art` only when `art_from_url` does not recover it identically.
    pub cover_art_raw: Option<String>,
    /// Original `background_art` only when `art_from_url` does not recover it identically.
    pub background_art_raw: Option<String>,
    /// Original `icon_art` only when `art_from_url` does not recover it identically.
    pub icon_art_raw: Option<String>,
}

impl AppExtras {
    pub(crate) fn is_empty(&self) -> bool {
        self.install_folder.is_none()
            && self.launcher_args.is_empty()
            && self.launch_link.is_none()
            && self.command.is_none()
            && self.track.is_auto()
            && self.cover_art_raw.is_none()
            && self.background_art_raw.is_none()
            && self.icon_art_raw.is_none()
    }
}

/// Move a `PathBuf` into a `String` without copying when valid UTF-8.
fn path_into_string_lossy(path: PathBuf) -> String {
    match path.into_os_string().into_string() {
        Ok(s) => s,
        Err(os) => os.to_string_lossy().into_owned(),
    }
}

/// Convert `raw` to its `GameInfo` art URL and return `Some(raw)` only when
/// `art_from_url` would not recover `raw` identically, avoiding a second
/// `Url::parse` pass for normal absolute paths and `https://` URLs.
fn art_url_and_raw(raw: String) -> (String, Option<String>) {
    let path = expand_home(&raw);
    if path.is_absolute()
        && let Ok(url) = url::Url::from_file_path(&path)
    {
        let roundtrips = url
            .to_file_path()
            .ok()
            .is_some_and(|p| p.as_os_str() == raw.as_str());
        let converted = url.into();
        let keep_raw = (!roundtrips).then_some(raw);
        return (converted, keep_raw);
    }
    let keep_raw = if raw
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("file:"))
        && art_from_url(&raw) != raw
    {
        Some(raw.clone())
    } else {
        None
    };
    (raw, keep_raw)
}

/// Reverse [`art_url`] for local `file://` URLs; pass other URLs through unchanged.
fn art_from_url(url: &str) -> String {
    if let Ok(parsed) = url::Url::parse(url)
        && parsed.scheme() == "file"
        && let Ok(path) = parsed.to_file_path()
    {
        return path_into_string_lossy(path);
    }
    url.to_string()
}

impl StoredApp {
    /// Convert this stored app into its published [`GameInfo`] by move (avoiding
    /// string/Vec clones), whether `install_folder` was explicitly set equal to
    /// `install.install_path`, and optional boxed [`AppExtras`] for remaining fields.
    pub(crate) fn into_game_info_and_extras(
        self,
        present: bool,
    ) -> (GameInfo, bool, Option<Box<AppExtras>>) {
        let StoredApp {
            app_name,
            prefix_name,
            app,
        } = self;
        let platform = app.platform.install_platform();
        let (install_path, folder_name, explicit_install_folder, extra_install_folder) =
            match app.install_folder {
                Some(dir) => {
                    let folder_name = dir.file_name().map(|n| n.to_string_lossy().into_owned());
                    match dir.into_os_string().into_string() {
                        Ok(install_path) => {
                            let explicit = !install_path.is_empty();
                            let extra = (!explicit).then(|| PathBuf::from(&install_path));
                            (install_path, folder_name, explicit, extra)
                        }
                        Err(os) => (
                            os.to_string_lossy().into_owned(),
                            folder_name,
                            false,
                            Some(PathBuf::from(os)),
                        ),
                    }
                }
                None => match app.executable.as_deref().and_then(default_install_dir) {
                    Some(dir) => {
                        let folder_name = dir.file_name().map(|n| n.to_string_lossy().into_owned());
                        (path_into_string_lossy(dir), folder_name, false, None)
                    }
                    None => (String::new(), None, false, None),
                },
            };
        let (cover, cover_art_raw) = match app.cover_art {
            Some(raw) => {
                let (c, r) = art_url_and_raw(raw);
                (Some(c), r)
            }
            None => (None, None),
        };
        let (background, background_art_raw) = match app.background_art {
            Some(raw) => {
                let (c, r) = art_url_and_raw(raw);
                (Some(c), r)
            }
            None => (None, None),
        };
        let (icon, icon_art_raw) = match app.icon_art {
            Some(raw) => {
                let (c, r) = art_url_and_raw(raw);
                (Some(c), r)
            }
            None => (None, None),
        };
        let executable = app
            .executable
            .map(path_into_string_lossy)
            .unwrap_or_default();
        let game = GameInfo {
            runner: Some(Runner::Sideload),
            installable: crate::catalog::is_catalog_app(&app_name),
            app_name,
            title: app.title,
            description: app.description,
            developer: app.developer,
            release_date: app.release_date,
            genres: app.genres,
            art_square: background.clone().filter(|_| cover.is_none()),
            art_cover: cover,
            art_background: background,
            custom_art_icon: icon.is_some(),
            art_icon: icon,
            is_installed: present || app.platform == SideloadPlatform::Browser,
            install: Some(InstalledInfo {
                install_path,
                executable,
                platform,
                remote_path_hint: app.remote_path_hint,
                ..Default::default()
            }),
            can_run_offline: app.platform != SideloadPlatform::Browser,
            folder_name,
            prefix_name,
            is_linux_native: app.platform == SideloadPlatform::Linux,
            is_mac_native: app.platform == SideloadPlatform::Mac,
            platforms: vec![platform],
            browser_url: app.browser_url,
            custom_user_agent: app.custom_user_agent,
            launch_full_screen: app.launch_fullscreen,
            flatpak_app_id: app.flatpak_id,
            ms_store_aumid: app.ms_store_aumid,
            ..Default::default()
        }
        .finalize();
        let extras = AppExtras {
            install_folder: extra_install_folder,
            launcher_args: app.launcher_args,
            launch_link: app.launch_link,
            command: app.command,
            track: app.track,
            cover_art_raw,
            background_art_raw,
            icon_art_raw,
        };
        (
            game,
            explicit_install_folder,
            (!extras.is_empty()).then(|| Box::new(extras)),
        )
    }

    /// Reconstruct a [`StoredApp`] losslessly from its [`GameInfo`], explicit
    /// install-folder flag, and optional [`AppExtras`].
    pub(crate) fn from_game_info(
        game: &GameInfo,
        explicit_install_folder: bool,
        extras: Option<&AppExtras>,
    ) -> Self {
        let install = game.install.as_ref();
        let platform = install
            .map(|i| i.platform)
            .or_else(|| game.platforms.first().copied())
            .and_then(SideloadPlatform::from_install_platform)
            .unwrap_or(SideloadPlatform::Windows);
        let executable = install
            .map(|i| i.executable.as_str())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let install_folder = extras.and_then(|e| e.install_folder.clone()).or_else(|| {
            explicit_install_folder.then(|| {
                install
                    .map(|i| i.install_path.as_str())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })?
        });
        let cover_art = extras
            .and_then(|e| e.cover_art_raw.clone())
            .or_else(|| game.art_cover.as_deref().map(art_from_url));
        let background_art = extras
            .and_then(|e| e.background_art_raw.clone())
            .or_else(|| game.art_background.as_deref().map(art_from_url));
        let icon_art = extras
            .and_then(|e| e.icon_art_raw.clone())
            .or_else(|| game.art_icon.as_deref().map(art_from_url));
        Self {
            app_name: game.app_name.clone(),
            prefix_name: game.prefix_name.clone(),
            app: SideloadApp {
                title: game.title.clone(),
                executable,
                platform,
                browser_url: game.browser_url.clone(),
                custom_user_agent: game.custom_user_agent.clone(),
                launch_fullscreen: game.launch_full_screen,
                cover_art,
                background_art,
                icon_art,
                install_folder,
                launcher_args: extras.map(|e| e.launcher_args.clone()).unwrap_or_default(),
                description: game.description.clone(),
                developer: game.developer.clone(),
                release_date: game.release_date.clone(),
                genres: game.genres.clone(),
                launch_link: extras.and_then(|e| e.launch_link.clone()),
                command: extras.and_then(|e| e.command.clone()),
                flatpak_id: game.flatpak_app_id.clone(),
                ms_store_aumid: game.ms_store_aumid.clone(),
                track: extras.map(|e| e.track.clone()).unwrap_or_default(),
                remote_path_hint: install.and_then(|i| i.remote_path_hint.clone()),
            },
        }
    }

    /// The library entry shown for this app; `present` is whether its
    /// program was found (an app without one is listed as not installed).
    #[cfg(test)]
    pub fn to_game_info(&self, present: bool) -> GameInfo {
        self.clone().into_game_info_and_extras(present).0
    }
}

/// Art reference as a URL: local paths become `file://` URLs, everything
/// else is kept.
#[cfg(test)]
pub(crate) fn art_url(value: &str) -> String {
    art_url_and_raw(value.to_string()).0
}

/// Complete and validate a web app address (`example.com` → `https://example.com/`).
pub(crate) fn normalize_url(input: &str) -> Result<String> {
    let input = input.trim();
    let candidate = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let url = url::Url::parse(&candidate)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .with_context(|| format!("\"{input}\" is not a valid web address"))?;
    Ok(url.to_string())
}

/// Whether `id` is a safe sideload app identifier accepted from Library Sync.
pub(crate) fn is_valid_synced_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Short random library id: a v4 UUID in 22-character flickr base58 (the
/// format Heroic's sideload ids use).
pub(crate) fn generate_app_name() -> String {
    const ALPHABET: &[u8] = b"123456789abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ";
    let mut n = uuid::Uuid::new_v4().as_u128();
    let mut out = Vec::with_capacity(22);
    while n > 0 {
        out.push(ALPHABET[(n % 58) as usize]);
        n /= 58;
    }
    while out.len() < 22 {
        out.push(ALPHABET[0]);
    }
    out.reverse();
    String::from_utf8_lossy(&out).into_owned()
}

/// Refuse a command line that can't be run as written: an unclosed quote,
/// no program, or a program named by a relative path (it would depend on
/// the folder Irori runs from; a bare name is looked up on `PATH`).
fn check_command(command: &str) -> Result<()> {
    if has_unclosed_quote(command) {
        bail!("The command has a quote that isn't closed: {command}");
    }
    let words = irori_core::cmd_spec::split_args(command);
    let program = words
        .first()
        .filter(|p| !p.is_empty())
        .context("Enter the program the command starts")?;
    let expanded = expand_home(program);
    if program.contains(['/', '\\']) && !expanded.is_absolute() {
        bail!("The program of the command must be a full path or a name on PATH, got {program}");
    }
    Ok(())
}

/// Whether `s` leaves a quote open, as a POSIX shell reads it (a `'…'` is
/// literal, `\` escapes outside single quotes).
fn has_unclosed_quote(s: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => {
                chars.next();
            }
            (Some('"'), '"') => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            _ => {}
        }
    }
    quote.is_some()
}

mod paths;
use paths::default_install_dir;
pub(crate) use paths::paths_equal_opt;
pub use paths::reconcile_install_folder;

fn normalize_track(track: SessionTrack) -> Result<SessionTrack> {
    match track {
        SessionTrack::Auto => Ok(SessionTrack::Auto),
        SessionTrack::Process { query } => {
            let trimmed = query.replace('\0', "").trim().to_string();
            if trimmed.chars().count() < crate::watch::MIN_PROCESS_QUERY_LEN {
                bail!(
                    "Enter at least {} characters to match a process",
                    crate::watch::MIN_PROCESS_QUERY_LEN
                );
            }
            Ok(SessionTrack::Process { query: trimmed })
        }
        SessionTrack::Folder { folder } => {
            if folder.as_os_str().is_empty() {
                bail!("Choose the folder to watch for game processes");
            }
            Ok(SessionTrack::Folder {
                folder: absolute(&folder, "watched folder")?,
            })
        }
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn absolute(path: &Path, what: &str) -> Result<PathBuf> {
    let expanded = expand_home(&path.to_string_lossy());
    if !expanded.is_absolute() {
        bail!("The {what} must be a full path, got {}", path.display());
    }
    Ok(expanded)
}

#[cfg(test)]
mod tests;

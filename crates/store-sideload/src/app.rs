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
    /// folder. A game started this way may have no executable: then its
    /// install folder is what makes it installed.
    pub command: Option<String>,
}

/// Schemes [`SideloadApp::launch_link`] may use: launchers that start a game
/// by a link of their own.
const LAUNCH_LINK_SCHEMES: [&str; 1] = ["playnite"];

impl SideloadApp {
    /// The file or folder whose presence makes the app installed: the
    /// install folder of an app another launcher starts, else the program.
    pub fn presence_path(&self) -> Option<&Path> {
        if self.launch_link.is_some() {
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
        let mut words = irori_core::process::split_args(self.command.as_deref()?).into_iter();
        let program = expand_home(&words.next()?);
        Some((program, words.collect()))
    }

    /// Folder holding the app's files: `install_folder`, else the executable's folder.
    pub fn install_dir(&self) -> Option<PathBuf> {
        self.install_folder.clone().or_else(|| {
            self.executable
                .as_deref()
                .and_then(|p| {
                    if p.extension().is_some_and(|e| e == "app") {
                        Some(p)
                    } else {
                        p.parent()
                    }
                })
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
        })
    }

    /// Trim and validate the user's input. Browser apps get a complete URL and
    /// lose executable fields; other apps need an absolute executable path and
    /// lose browser fields.
    pub fn normalized(mut self) -> Result<Self> {
        self.title = self.title.trim().to_string();
        if self.title.is_empty() {
            bail!("Enter a title for the app");
        }
        self.cover_art = non_empty(self.cover_art);
        self.background_art = non_empty(self.background_art);
        self.description = non_empty(self.description);
        self.developer = non_empty(self.developer);
        self.release_date = non_empty(self.release_date);
        self.genres = (self.genres.into_iter())
            .filter_map(|g| non_empty(Some(g)))
            .collect();
        self.launcher_args = self.launcher_args.replace('\0', "").trim().to_string();
        self.launch_link = non_empty(self.launch_link);
        self.command = non_empty(self.command);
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
            if self.executable.is_none() && self.install_folder.is_none() {
                bail!("Choose the folder the command runs in");
            }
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

impl StoredApp {
    /// The library entry shown for this app; `present` is whether its
    /// program was found (an app without one is listed as not installed).
    pub fn to_game_info(&self, present: bool) -> GameInfo {
        let app = &self.app;
        let platform = app.platform.install_platform();
        let install_dir = app.install_dir();
        let cover = app.cover_art.as_deref().map(art_url);
        let background = app.background_art.as_deref().map(art_url);
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: self.app_name.clone(),
            title: app.title.clone(),
            description: app.description.clone(),
            developer: app.developer.clone(),
            release_date: app.release_date.clone(),
            genres: app.genres.clone(),
            art_square: background.clone().filter(|_| cover.is_none()),
            art_cover: cover,
            art_background: background,
            is_installed: present || app.platform == SideloadPlatform::Browser,
            install: Some(InstalledInfo {
                install_path: install_dir
                    .as_deref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                executable: app
                    .executable
                    .as_deref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                platform,
                ..Default::default()
            }),
            installable: false,
            can_run_offline: app.platform != SideloadPlatform::Browser,
            folder_name: install_dir
                .as_deref()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned()),
            prefix_name: self.prefix_name.clone(),
            is_linux_native: app.platform == SideloadPlatform::Linux,
            is_mac_native: app.platform == SideloadPlatform::Mac,
            platforms: vec![platform],
            browser_url: app.browser_url.clone(),
            custom_user_agent: app.custom_user_agent.clone(),
            launch_full_screen: app.launch_fullscreen,
            ..Default::default()
        }
        .finalize()
    }
}

/// Art reference as a URL: local paths become `file://` URLs, everything
/// else is kept.
pub(crate) fn art_url(value: &str) -> String {
    let path = expand_home(value);
    if path.is_absolute()
        && let Ok(url) = url::Url::from_file_path(&path)
    {
        return url.to_string();
    }
    value.to_string()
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
    let words = irori_core::process::split_args(command);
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
mod tests {
    use super::*;

    fn absolute(path: &str) -> String {
        if cfg!(windows) {
            format!("C:{path}")
        } else {
            path.to_owned()
        }
    }

    fn windows_app() -> SideloadApp {
        SideloadApp {
            title: "  Game  ".into(),
            executable: Some(absolute("/games/Game/game.exe").into()),
            platform: SideloadPlatform::Windows,
            browser_url: Some("example.com".into()),
            custom_user_agent: Some("UA".into()),
            launch_fullscreen: true,
            cover_art: Some(absolute("/art/cover.png")),
            background_art: Some(" ".into()),
            ..Default::default()
        }
    }

    #[test]
    fn ids_are_short_and_distinct() {
        let a = generate_app_name();
        let b = generate_app_name();
        assert_eq!(a.len(), 22);
        assert_ne!(a, b);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() && !"0OIl".contains(c))
        );
    }

    #[test]
    fn normalizes_executable_apps() {
        let app = windows_app().normalized().unwrap();
        assert_eq!(app.title, "Game");
        assert!(app.browser_url.is_none());
        assert!(app.custom_user_agent.is_none());
        assert!(!app.launch_fullscreen);
        assert!(app.background_art.is_none());
        assert_eq!(
            app.install_dir(),
            Some(PathBuf::from(absolute("/games/Game")))
        );

        let mut relative = windows_app();
        relative.executable = Some("game.exe".into());
        assert!(relative.normalized().is_err());
        let mut missing = windows_app();
        missing.executable = None;
        assert!(missing.normalized().is_err());
        let mut untitled = windows_app();
        untitled.title = " ".into();
        assert!(untitled.normalized().is_err());
    }

    #[test]
    fn normalizes_apps_another_launcher_starts() {
        let app = SideloadApp {
            title: "Hades".into(),
            platform: SideloadPlatform::Windows,
            launch_link: Some(" playnite://playnite/start/abc ".into()),
            install_folder: Some(absolute("/games/Hades").into()),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(
            app.launch_link.as_deref(),
            Some("playnite://playnite/start/abc")
        );
        assert!(app.executable.is_none());
        assert_eq!(
            app.presence_path(),
            Some(Path::new(&absolute("/games/Hades")))
        );
        assert_eq!(
            StoredApp {
                app_name: "p".into(),
                prefix_name: None,
                app: app.clone(),
            }
            .to_game_info(true)
            .install
            .unwrap()
            .install_path,
            absolute("/games/Hades")
        );

        let mut no_folder = app.clone();
        no_folder.install_folder = None;
        assert!(no_folder.normalized().is_err());
        let mut web = app.clone();
        web.launch_link = Some("https://example.com/".into());
        assert!(web.normalized().is_err());
        let mut linux = app;
        linux.platform = SideloadPlatform::Linux;
        assert!(linux.normalized().is_err());
    }

    #[test]
    fn normalizes_games_started_by_a_command() {
        let folder = absolute("/games/Celeste");
        let app = SideloadApp {
            title: "Celeste".into(),
            platform: SideloadPlatform::Linux,
            command: Some("  flatpak run com.example.Celeste --fullscreen ".into()),
            install_folder: Some(folder.clone().into()),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(
            app.command.as_deref(),
            Some("flatpak run com.example.Celeste --fullscreen")
        );
        assert!(app.executable.is_none());
        assert_eq!(app.presence_path(), Some(Path::new(&folder)));
        let (program, args) = app.command_line().unwrap();
        assert_eq!(program, PathBuf::from("flatpak"));
        assert_eq!(args, ["run", "com.example.Celeste", "--fullscreen"]);

        // A command needs a folder (or a program) to be installed by.
        let mut no_folder = app.clone();
        no_folder.install_folder = None;
        assert!(no_folder.clone().normalized().is_err());
        let mut with_program = no_folder.clone();
        with_program.executable = Some(absolute("/games/Celeste/Celeste").into());
        assert!(with_program.normalized().is_ok());
        // Only Linux and macOS games start by a command.
        let mut windows = app.clone();
        windows.platform = SideloadPlatform::Windows;
        assert!(windows.normalized().is_err());
        for bad in ["run \"unclosed", "./relative.sh", "'it''s"] {
            let mut broken = app.clone();
            broken.command = Some(bad.into());
            assert!(broken.normalized().is_err(), "{bad}");
        }
        // Single quotes are POSIX shell syntax, which Windows' rules don't read.
        if cfg!(unix) {
            let mut quoted = app.clone();
            quoted.command = Some("'/opt/My Game/start' --x 'it'\\''s'".into());
            assert!(quoted.normalized().is_ok());
        }
    }

    #[test]
    fn normalizes_browser_apps() {
        let app = SideloadApp {
            title: "Web".into(),
            platform: SideloadPlatform::Browser,
            browser_url: Some(" play.example.com/game ".into()),
            executable: Some("/x".into()),
            custom_user_agent: Some("".into()),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(
            app.browser_url.as_deref(),
            Some("https://play.example.com/game")
        );
        assert!(app.executable.is_none());
        assert!(app.custom_user_agent.is_none());

        assert_eq!(normalize_url("http://a.b").unwrap(), "http://a.b/");
        assert!(normalize_url("ftp://a.b").is_err());
        assert!(normalize_url("https://").is_err());
        let no_url = SideloadApp {
            title: "Web".into(),
            platform: SideloadPlatform::Browser,
            ..Default::default()
        };
        assert!(no_url.normalized().is_err());
    }

    #[test]
    fn art_paths_become_file_urls() {
        assert_eq!(
            art_url(&absolute("/a b/c.png")),
            if cfg!(windows) {
                "file:///C:/a%20b/c.png"
            } else {
                "file:///a%20b/c.png"
            }
        );
        assert_eq!(art_url("https://x/y.jpg"), "https://x/y.jpg");
        assert_eq!(art_url("file:///z.png"), "file:///z.png");
    }

    #[test]
    fn maps_to_game_info() {
        let stored = StoredApp {
            app_name: "abc".into(),
            prefix_name: None,
            app: windows_app().normalized().unwrap(),
        };
        // A program that is gone leaves the app listed, not installed.
        assert!(!stored.to_game_info(false).is_installed);
        let g = stored.to_game_info(true);
        assert_eq!(g.runner, Some(Runner::Sideload));
        assert_eq!(g.app_name, "abc");
        assert_eq!(g.sort_title, "game");
        assert!(g.is_installed);
        assert!(g.can_run_offline);
        assert_eq!(
            g.art_cover.as_deref(),
            Some(if cfg!(windows) {
                "file:///C:/art/cover.png"
            } else {
                "file:///art/cover.png"
            })
        );
        assert!(g.art_square.is_none());
        assert_eq!(g.folder_name.as_deref(), Some("Game"));
        let install = g.install.unwrap();
        assert_eq!(install.executable, absolute("/games/Game/game.exe"));
        assert_eq!(
            Path::new(&install.install_path),
            Path::new(&absolute("/games/Game"))
        );
        assert_eq!(install.platform, InstallPlatform::Windows);

        let web = StoredApp {
            app_name: "w".into(),
            prefix_name: None,
            app: SideloadApp {
                title: "Web".into(),
                platform: SideloadPlatform::Browser,
                browser_url: Some("https://x.org/".into()),
                launch_fullscreen: true,
                background_art: Some("https://x.org/bg.png".into()),
                ..Default::default()
            },
        }
        .to_game_info(false);
        assert!(web.is_installed);
        assert!(!web.can_run_offline);
        assert!(web.launch_full_screen);
        assert_eq!(web.browser_url.as_deref(), Some("https://x.org/"));
        assert_eq!(web.cover_art(), Some("https://x.org/bg.png"));
        assert_eq!(web.install.unwrap().platform, InstallPlatform::Browser);
    }

    #[test]
    fn library_file_roundtrip() {
        let file = LibraryFile {
            version: LIBRARY_VERSION,
            apps: vec![StoredApp {
                app_name: "id1".into(),
                prefix_name: None,
                app: windows_app().normalized().unwrap(),
            }],
        };
        let json = serde_json::to_string(&file).unwrap();
        assert!(json.contains("\"app_name\":\"id1\""));
        assert!(json.contains("\"platform\":\"windows\""));
        let back: LibraryFile = serde_json::from_str(&json).unwrap();
        assert_eq!(back.apps, file.apps);
    }
}

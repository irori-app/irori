//! Command line and launch-URL handling.

use std::path::{Path, PathBuf};

use irori_core::{GameId, Runner};
use irori_ui::Route;

/// Parsed command line arguments or forwarded second-instance invocation.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Cli {
    pub launch: Option<GameId>,
    /// True when the launch arrived via an external link rather than an Irori shortcut.
    pub launch_from_link: bool,
    pub open: Option<GameId>,
    pub route: Option<Route>,
    pub lutris: Option<String>,
    pub nxm: Option<String>,
    pub thunderstore: Option<String>,
    /// Windows executable/installer/script/reg file to open in a Wine prefix (non-Windows).
    pub windows_file: Option<PathBuf>,
    /// Non-web URI scheme to forward into a Wine prefix (non-Windows).
    pub windows_uri: Option<String>,
    pub big_picture: bool,
    /// Standalone Linux gaming session (`--session`): fullscreen Big Picture without tray.
    pub session: bool,
    /// Block until the launched game or Big Picture session ends (`--wait`, for Sunshine).
    pub wait: bool,
    pub minimized: bool,
    pub save_clip: bool,
    pub screenshot: bool,
    pub quick_launch: bool,
    pub open_launcher: Option<String>,
    pub stores_tab: Option<String>,
    /// Start in safe mode: builtin theme/layout only, `irori-ext-host` suppressed.
    pub safe_mode: bool,
    /// Addon pack or extension reference from an `irori://addon/...` deep link.
    pub addon: Option<String>,
    pub version: bool,
    pub help: bool,
}

impl Cli {
    pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Self {
        let mut cli = Cli::default();
        let mut it = args.into_iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--launch" | "-l" => cli.launch = it.next().as_deref().and_then(parse_game_ref),
                "--big-screen" | "--big-picture" | "--console" => cli.big_picture = true,
                "--session" => {
                    cli.session = true;
                    cli.big_picture = true;
                }
                // `--no-gui` is Heroic's spelling, which shortcuts made
                // for Heroic carry.
                "--minimized" | "--tray" | "--no-gui" => cli.minimized = true,
                "--wait" => cli.wait = true,
                "--save-clip" => cli.save_clip = true,
                "--screenshot" => cli.screenshot = true,
                "--quick-launch" => cli.quick_launch = true,
                "--open-launcher" => cli.open_launcher = it.next().filter(|id| is_slug(id)),
                "--safe-mode" => cli.safe_mode = true,
                "--version" | "-V" => cli.version = true,
                "--help" | "-h" => cli.help = true,
                s if s.starts_with("nxm://") => cli.nxm = Some(s.to_string()),
                s if s.starts_with("ror2mm://") => cli.thunderstore = Some(s.to_string()),
                s if s.starts_with("file://") => {
                    cli.windows_file = url::Url::parse(s)
                        .ok()
                        .and_then(|u| u.to_file_path().ok())
                        .filter(|p| opens_windows_file(p));
                }
                s if forwards_uri(s) => cli.windows_uri = Some(s.to_string()),
                s if s.contains("://") => cli.apply_url(s),
                s if let Some(rest) = s.strip_prefix("lutris:") => cli.lutris = lutris_slug(rest),
                s if opens_windows_file(Path::new(s)) => cli.windows_file = Some(s.into()),
                _ => {}
            }
        }
        cli
    }

    /// Apply `irori://launch/<runner>/<app>`, `irori://game/<runner>/<app>`,
    /// and Heroic's `heroic://launch/<runner>/<app>` or
    /// `heroic://launch?appName=..&runner=..` forms.
    fn apply_url(&mut self, raw: &str) {
        let Ok(url) = url::Url::parse(raw) else {
            return;
        };
        if !matches!(url.scheme(), "irori" | "heroic") {
            return;
        }
        let verb = url.host_str().unwrap_or_default();
        let mut path: Vec<String> = url
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).map(decode).collect())
            .unwrap_or_default();
        let query = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        let game = match (path.len(), query("appName")) {
            (_, Some(app)) => {
                let runner = query("runner")
                    .as_deref()
                    .and_then(Runner::from_id)
                    .unwrap_or(Runner::Legendary);
                Some(GameId::new(runner, app))
            }
            (2.., None) => {
                let app = path.remove(1);
                Runner::from_id(&path[0]).map(|r| GameId::new(r, app))
            }
            // Old Heroic links carry only the app name.
            (1, None) => Some(GameId::new(Runner::Legendary, path.remove(0))),
            _ => None,
        };
        let first_slug = || {
            url.path_segments()
                .and_then(|mut s| s.find(|p| !p.is_empty()).map(decode))
                .filter(|s| is_slug(s))
        };
        match verb {
            "launch" => {
                self.launch = game;
                self.launch_from_link = true;
            }
            "game" | "open" => self.open = game,
            "bigscreen" | "bigpicture" | "console" => self.big_picture = true,
            "quick-launch" => self.quick_launch = true,
            "launcher" => self.open_launcher = first_slug(),
            "library" => self.route = Some(Route::Library),
            "downloads" | "updates" => self.route = Some(Route::Downloads),
            "accounts" => {
                self.route = Some(Route::Stores);
                self.stores_tab = Some("stores".into());
            }
            "stores" => {
                self.route = Some(Route::Stores);
                self.stores_tab = first_slug();
            }
            "stats" => {
                // `irori://stats/year[/<year>]` opens the Year in review.
                let mut rest = url
                    .path_segments()
                    .into_iter()
                    .flatten()
                    .filter(|p| !p.is_empty());
                self.route = Some(match rest.next() {
                    Some("year") => Route::YearInReview(rest.next().and_then(|y| y.parse().ok())),
                    _ => Route::Stats,
                });
            }
            "wine" => self.route = Some(Route::WineManager),
            "wine-prefix" if !decode(raw).contains("..") => {
                self.route = irori_core::paths::parse_prefix_deep_link(&decode(url.path()))
                    .map(Route::WinePrefix);
            }
            "emulators" => self.route = Some(Route::Emulators),
            "lutris" => self.lutris = first_slug(),
            "addon" => {
                let addon_ref = url
                    .path_segments()
                    .map(|s| {
                        s.filter(|p| !p.is_empty())
                            .map(decode)
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .filter(|s| !s.is_empty() && !s.contains(".."));
                self.addon = addon_ref;
            }
            "settings" => {
                let section = url
                    .path_segments()
                    .map(|s| {
                        s.filter(|p| !p.is_empty())
                            .map(decode)
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "general".to_string());
                if matches!(section.as_str(), "accounts" | "account" | "login") {
                    self.route = Some(Route::Stores);
                    self.stores_tab = Some("stores".into());
                } else {
                    self.route = Some(Route::Settings(section.into()));
                }
            }
            _ => {}
        }
    }

    /// Whether this invocation asks the running instance to do something
    /// beyond showing its window.
    pub fn has_request(&self) -> bool {
        self.launch.is_some()
            || self.open.is_some()
            || self.route.is_some()
            || self.lutris.is_some()
            || self.nxm.is_some()
            || self.thunderstore.is_some()
            || self.windows_file.is_some()
            || self.windows_uri.is_some()
            || self.big_picture
            || self.quick_launch
            || self.open_launcher.is_some()
            || self.addon.is_some()
            || self.capture()
    }

    /// Whether this invocation opens a third-party launcher and asks for
    /// nothing else (its shortcut): Irori's own window stays as it is.
    pub fn open_launcher_only(&self) -> bool {
        let rest = Cli {
            open_launcher: None,
            minimized: false,
            ..self.clone()
        };
        self.open_launcher.is_some() && !rest.has_request()
    }

    /// Whether this invocation asks for the quick launcher and nothing
    /// else: the main window then stays as it is (hidden in the tray too).
    pub fn quick_launch_only(&self) -> bool {
        let rest = Cli {
            quick_launch: false,
            ..self.clone()
        };
        self.quick_launch && !rest.has_request()
    }

    /// Whether this invocation only plays a game and asks for no window
    /// (`--launch` with `--minimized`, `--tray` or `--no-gui`): the game
    /// starts and Irori stays out of sight, Big Picture included. A link's
    /// launch asks the user first, which takes the window.
    pub fn launch_without_window(&self) -> bool {
        let rest = Cli {
            launch: None,
            ..self.clone()
        };
        self.minimized && self.launch.is_some() && !self.launch_from_link && !rest.has_request()
    }

    /// Whether this invocation asks the running Irori for a clip or a
    /// screenshot, which only a running Irori can take.
    pub fn capture(&self) -> bool {
        self.save_clip || self.screenshot
    }
}

/// Whether Irori opens this file in a game's Wine prefix. Relative paths
/// were made absolute by [`absolute_file_args`] before parsing.
fn opens_windows_file(path: &Path) -> bool {
    cfg!(not(windows)) && path.is_absolute() && irori_runtime::windows_file::is_windows_file(path)
}

/// Whether Irori opens this link in a game's Wine prefix.
fn forwards_uri(arg: &str) -> bool {
    cfg!(not(windows)) && irori_runtime::windows_uri::is_forwarded_uri(arg)
}

/// Whether an argument is a link of any scheme (`irori://…`, `lutris:…`,
/// `ddnet:…`), not a command. Drive letters and paths are not links.
pub fn is_link_arg(arg: &str) -> bool {
    irori_runtime::windows_uri::scheme(arg).is_some()
}

/// Whether a bare argument names a Windows file to open, not a command.
pub fn is_windows_file_arg(arg: &str) -> bool {
    cfg!(not(windows))
        && !arg.starts_with('-')
        && !arg.contains("://")
        && irori_runtime::windows_file::is_windows_file(Path::new(arg))
}

/// Make a Windows file given by a relative path absolute, against `cwd`: a
/// running instance gets the arguments with its own working folder.
pub fn absolute_file_args(args: Vec<String>, cwd: &Path) -> Vec<String> {
    args.into_iter()
        .map(|arg| {
            let path = Path::new(&arg);
            if is_windows_file_arg(&arg) && path.is_relative() {
                cwd.join(path).to_string_lossy().into_owned()
            } else {
                arg
            }
        })
        .collect()
}

/// The game slug of a Lutris link body: `<slug>`, `install/<slug>` or
/// `<slug>?revision=…` (Lutris's own `lutris:` forms that name a game).
fn lutris_slug(body: &str) -> Option<String> {
    let body = body.trim_start_matches('/');
    let path = body.split(['?', '#']).next().unwrap_or_default();
    let slug = match path.split('/').collect::<Vec<_>>().as_slice() {
        [slug] => *slug,
        ["install", slug, ..] => *slug,
        _ => return None,
    };
    is_slug(slug).then(|| slug.to_string())
}

/// A lutris.net game slug: letters, digits, `-`, `_` and `.`.
fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn parse_game_ref(s: &str) -> Option<GameId> {
    let (runner, app) = s.split_once('/')?;
    Some(GameId::new(Runner::from_id(runner)?, app))
}

fn decode(s: &str) -> String {
    url::form_urlencoded::parse(s.as_bytes())
        .map(|(k, v)| {
            if v.is_empty() {
                k.into_owned()
            } else {
                format!("{k}={v}")
            }
        })
        .collect::<Vec<_>>()
        .join("&")
}

pub const HELP: &str = "Irori — a fast game launcher for Epic, GOG, Amazon and ZOOM games

Usage: irori [options] [url | file | link]

Options:
  -l, --launch <runner>/<app>   Launch a game (runners: legendary, gog, nile, zoom, sideload)
      --big-screen              Start in Big Screen mode (alias: --big-picture)
      --session                 Run as a standalone fullscreen Big Screen session (Linux DM)
      --wait                    With --launch or --big-screen: stay until the game
                                (or Big Screen) ends, and end it when stopped (Sunshine)
      --minimized               Start in the tray; with --launch, play without
                                opening the window
      --save-clip               Ask the running Irori to save a clip of the replay buffer
      --screenshot              Ask the running Irori to take a screenshot of the game
                                (bind both to keys in your compositor; see Settings)
      --quick-launch            Open the quick launcher (the command palette in a window
                                of its own), or close it; bind it to a key
      --open-launcher <id>      Open a third-party launcher set up in Irori
                                (battlenet, ea, ubisoft, rockstar)
      --safe-mode               Use builtin theme/layout and disable extensions for this session
  -V, --version                 Print the version
  -h, --help                    Print this help

URLs: irori://launch/<runner>/<app>, irori://game/<runner>/<app>, heroic://launch/<runner>/<app>,
      irori://quick-launch, irori://launcher/<id>,
      irori://library, irori://downloads, irori://accounts, irori://stores, irori://wine,
      irori://settings/<section>, irori://lutris/<slug>, lutris:<slug>,
      nxm://<game>/mods/<mod>/files/<file> (Nexus Mods downloads),
      ror2mm://v1/install/thunderstore.io/<owner>/<package>/<version>/ (Thunderstore installs)

Files: a Windows program, installer, batch or registry file (.exe, .msi, .bat, .cmd, .reg)
       opens in the Wine prefix of a game you choose (Linux and macOS)

Links: a link of another program's scheme (ddnet:…, someapp://…; not web pages)
       opens in the Wine prefix of a game you choose, where the Windows program that
       registered the scheme takes it (Linux and macOS)";

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Cli {
        Cli::parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn session_flag_implies_big_picture_and_is_a_request() {
        let cli = parse(&["--session"]);
        assert!(cli.session);
        assert!(cli.big_picture);
        assert!(cli.has_request());
    }

    #[test]
    fn opening_a_launcher_by_flag_and_link() {
        for args in [
            &["--open-launcher", "battlenet"][..],
            &["irori://launcher/battlenet"][..],
        ] {
            let cli = parse(args);
            assert_eq!(cli.open_launcher.as_deref(), Some("battlenet"));
            assert!(cli.has_request() && cli.open_launcher_only());
        }
        assert!(!parse(&["--open-launcher", "ea", "irori://library"]).open_launcher_only());
        assert_eq!(parse(&["--open-launcher", "../x"]).open_launcher, None);
        assert_eq!(parse(&["--open-launcher"]).open_launcher, None);
        assert!(HELP.contains("--open-launcher"));
    }

    #[test]
    fn capture_flags_are_requests_for_the_running_instance() {
        let clip = parse(&["--save-clip"]);
        assert!(clip.save_clip && !clip.screenshot);
        assert!(clip.capture() && clip.has_request());
        let shot = parse(&["--screenshot"]);
        assert!(shot.screenshot && shot.capture() && shot.has_request());
        let none = parse(&["--minimized"]);
        assert!(!none.capture() && !none.has_request());
        assert!(HELP.contains("--save-clip") && HELP.contains("--screenshot"));
    }

    #[test]
    fn the_quick_launcher_is_asked_for_by_flag_and_link() {
        for args in [&["--quick-launch"][..], &["irori://quick-launch"][..]] {
            let cli = parse(args);
            assert!(cli.quick_launch && cli.has_request() && cli.quick_launch_only());
        }
        // With another request it is no longer the only one.
        let both = parse(&["--quick-launch", "irori://library"]);
        assert!(both.quick_launch && !both.quick_launch_only());
        assert!(!parse(&[]).quick_launch_only());
        assert!(HELP.contains("--quick-launch"));
    }

    #[test]
    fn a_launch_with_minimized_or_no_gui_opens_no_window() {
        for flag in ["--minimized", "--tray", "--no-gui"] {
            assert!(
                parse(&["--launch", "gog/1", flag]).launch_without_window(),
                "{flag}"
            );
            assert!(parse(&[flag, "--launch", "gog/1", "--wait"]).launch_without_window());
        }
        // Without the flag, or with anything else asked, the window shows.
        assert!(!parse(&["--launch", "gog/1"]).launch_without_window());
        assert!(!parse(&["--minimized"]).launch_without_window());
        assert!(
            !parse(&["--launch", "gog/1", "--no-gui", "--big-picture"]).launch_without_window()
        );
        assert!(
            !parse(&["--no-gui", "irori://library", "--launch", "gog/1"]).launch_without_window()
        );
        // A link's launch asks first.
        assert!(!parse(&["--no-gui", "irori://launch/gog/1"]).launch_without_window());
        assert!(!HELP.contains("--no-gui"), "a hidden alias");
    }

    #[test]
    fn parses_flags_and_urls() {
        assert_eq!(
            parse(&["--launch", "gog/1207658924"]).launch,
            Some(GameId::new(Runner::Gog, "1207658924"))
        );
        assert_eq!(
            parse(&["irori://launch/legendary/Fortnite"]).launch,
            Some(GameId::new(Runner::Legendary, "Fortnite"))
        );
        assert_eq!(
            parse(&["heroic://launch?appName=abc&runner=nile"]).launch,
            Some(GameId::new(Runner::Nile, "abc"))
        );
        assert_eq!(
            parse(&["heroic://launch/Sugar"]).launch,
            Some(GameId::new(Runner::Legendary, "Sugar"))
        );
        assert_eq!(
            parse(&["irori://game/sideload/x1"]).open,
            Some(GameId::new(Runner::Sideload, "x1"))
        );
        assert!(parse(&["--big-screen"]).big_picture);
        assert!(parse(&["--big-picture"]).big_picture);
        assert!(parse(&["irori://bigscreen"]).big_picture);
        assert!(parse(&["irori://bigpicture"]).big_picture);
        assert_eq!(parse(&["irori://library"]).route, Some(Route::Library));
        assert_eq!(parse(&["irori://downloads"]).route, Some(Route::Downloads));
        assert_eq!(parse(&["irori://updates"]).route, Some(Route::Downloads));
        assert_eq!(
            parse(&["irori://settings/wine"]).route,
            Some(Route::Settings("wine".into()))
        );
        assert_eq!(
            parse(&["irori://settings"]).route,
            Some(Route::Settings("general".into()))
        );
        assert!(!parse(&["https://example.com"]).has_request());
    }

    #[test]
    fn stats_links_open_the_year_in_review() {
        let route = |link: &str| parse(&[link]).route;
        assert_eq!(route("irori://stats"), Some(Route::Stats));
        assert_eq!(route("irori://stats/year"), Some(Route::YearInReview(None)));
        assert_eq!(
            route("irori://stats/year/2025"),
            Some(Route::YearInReview(Some(2025)))
        );
        assert_eq!(
            route("irori://stats/year/soon"),
            Some(Route::YearInReview(None))
        );
    }

    #[test]
    fn nexus_links_are_kept_for_the_mod_installer() {
        let cli = parse(&["nxm://stardewvalley/mods/1/files/2?key=k&expires=1"]);
        assert_eq!(
            cli.nxm.as_deref(),
            Some("nxm://stardewvalley/mods/1/files/2?key=k&expires=1")
        );
        assert!(cli.has_request());
        assert_eq!(cli.launch, None);
    }

    #[test]
    fn thunderstore_links_are_kept_for_the_mod_installer() {
        let link = "ror2mm://v1/install/thunderstore.io/bbepis/BepInExPack/5.4.2100/";
        let cli = parse(&[link]);
        assert_eq!(cli.thunderstore.as_deref(), Some(link));
        assert_eq!(cli.windows_uri, None);
        assert!(cli.has_request());
    }

    #[cfg(not(windows))]
    #[test]
    fn windows_files_open_in_a_game_prefix() {
        let file = |args: &[&str]| parse(args).windows_file;
        assert_eq!(
            file(&["/home/me/Downloads/Setup.EXE"]),
            Some(PathBuf::from("/home/me/Downloads/Setup.EXE"))
        );
        // File managers may pass a `file://` URL for `%u`.
        assert_eq!(
            file(&["file:///home/me/My%20Games/patch.msi"]),
            Some(PathBuf::from("/home/me/My Games/patch.msi"))
        );
        assert!(parse(&["/tmp/fix.reg"]).has_request());
        assert_eq!(file(&["/home/me/notes.txt"]), None);
        assert_eq!(file(&["file:///home/me/notes.txt"]), None);
        // Relative paths are made absolute before parsing, never guessed.
        assert_eq!(file(&["setup.exe"]), None);
        assert_eq!(
            absolute_file_args(
                vec![
                    "setup.exe".into(),
                    "--minimized".into(),
                    "/abs/x.bat".into(),
                    "file:///abs/y.msi".into(),
                ],
                Path::new("/home/me/Downloads"),
            ),
            [
                "/home/me/Downloads/setup.exe",
                "--minimized",
                "/abs/x.bat",
                "file:///abs/y.msi"
            ]
        );
        assert!(is_windows_file_arg("setup.exe"));
        assert!(!is_windows_file_arg("refresh"));
    }

    #[cfg(not(windows))]
    #[test]
    fn other_programs_links_open_in_a_game_prefix() {
        let uri = |args: &[&str]| parse(args).windows_uri;
        assert_eq!(uri(&["ddnet:[::1]:8303"]), Some("ddnet:[::1]:8303".into()));
        assert_eq!(
            uri(&["someapp://join/12?pass=x"]),
            Some("someapp://join/12?pass=x".into())
        );
        assert!(parse(&["ddnet:[::1]:8303"]).has_request());
        // Irori's own links, files and web pages are never forwarded.
        let irori = parse(&["irori://launch/gog/1"]);
        assert_eq!(irori.windows_uri, None);
        assert_eq!(irori.launch, Some(GameId::new(Runner::Gog, "1")));
        let heroic = parse(&["heroic://launch?appName=abc&runner=nile"]);
        assert_eq!(heroic.windows_uri, None);
        assert!(heroic.launch.is_some());
        assert_eq!(uri(&["lutris:quake"]), None);
        assert_eq!(parse(&["lutris:quake"]).lutris, Some("quake".into()));
        assert_eq!(uri(&["nxm://skyrim/mods/1/files/2"]), None);
        assert_eq!(uri(&["file:///home/me/setup.exe"]), None);
        assert_eq!(uri(&["https://example.com"]), None);
        assert_eq!(uri(&["C:\\Games\\setup.exe"]), None);
        assert_eq!(uri(&["/home/me/setup.exe"]), None);
        assert_eq!(uri(&["--launch", "gog/1"]), None);
    }

    #[test]
    fn links_are_not_commands() {
        assert!(is_link_arg("lutris:quake"));
        assert!(is_link_arg("ddnet:[::1]:8303"));
        assert!(is_link_arg("irori://library"));
        assert!(!is_link_arg("refresh"));
        assert!(!is_link_arg("C:\\setup.exe"));
        assert!(!is_link_arg("/home/me/setup.exe"));
    }

    #[test]
    fn lutris_links_open_the_script_installer() {
        let slug = |args: &[&str]| parse(args).lutris;
        assert_eq!(slug(&["irori://lutris/quake"]), Some("quake".into()));
        assert_eq!(slug(&["lutris:quake"]), Some("quake".into()));
        assert_eq!(
            slug(&["lutris:install/the-witcher-3"]),
            Some("the-witcher-3".into())
        );
        assert_eq!(slug(&["lutris:quake?revision=12"]), Some("quake".into()));
        assert!(parse(&["lutris:quake"]).has_request());
        // Not a game: Lutris's own launch links and anything path-like.
        assert_eq!(slug(&["lutris:rungameid/12"]), None);
        assert_eq!(slug(&["irori://lutris/..%2Fetc"]), None);
        assert_eq!(slug(&["lutris:"]), None);
        assert_eq!(slug(&["irori://lutris"]), None);
    }

    #[test]
    fn safe_mode_and_addon_deep_link_parse_cleanly() {
        assert!(parse(&["--safe-mode"]).safe_mode);
        let addon = parse(&["irori://addon/community.midnight-shelf"]);
        assert_eq!(addon.addon.as_deref(), Some("community.midnight-shelf"));
        assert!(addon.has_request());
        assert_eq!(parse(&["irori://addon/..%2Fescape"]).addon, None);
    }

    #[test]
    fn wine_prefix_deep_link_preserves_full_path_and_rejects_traversal() {
        assert_eq!(
            parse(&["irori://wine-prefix/home/alice/Prefixes/RPGs"]).route,
            Some(Route::WinePrefix(PathBuf::from(
                "/home/alice/Prefixes/RPGs"
            )))
        );
        assert_eq!(
            parse(&["irori://wine-prefix/%2Fhome%2Falice%2FPrefixes%2FRPGs"]).route,
            Some(Route::WinePrefix(PathBuf::from(
                "/home/alice/Prefixes/RPGs"
            )))
        );
        assert_eq!(
            parse(&["irori://wine-prefix/C:/Prefixes/RPGs"]).route,
            Some(Route::WinePrefix(PathBuf::from("C:/Prefixes/RPGs")))
        );
        assert_eq!(
            parse(&["irori://wine-prefix/home/alice/../../etc/passwd"]).route,
            None
        );
        assert_eq!(
            parse(&["irori://wine-prefix/home/alice/%2e%2e/etc/passwd"]).route,
            None
        );
        assert_eq!(
            parse(&["irori://wine-prefix/home\\alice\\..\\etc"]).route,
            None
        );
        assert_eq!(parse(&["irori://wine-prefix/C:"]).route, None);
        assert_eq!(parse(&["irori://wine-prefix/C:/"]).route, None);
        assert_eq!(
            irori_core::paths::parse_prefix_deep_link("/home/alice\0/evil"),
            None
        );
        assert_eq!(
            irori_core::paths::parse_prefix_deep_link("\\\\server\\share\\pfx"),
            None
        );
    }
}

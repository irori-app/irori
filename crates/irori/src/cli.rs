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
    /// Ask the running instance to switch `uiLanguage` (`<code>`, `system`,
    /// `toggle`, or `<a>,<b>`). Empty string indicates a missing value.
    pub set_language: Option<String>,
    /// Ask the running instance to reload `<config>/settings.json` live.
    pub reload_settings: bool,
    pub open_launcher: Option<String>,
    pub stores_tab: Option<String>,
    /// Start in safe mode: builtin theme/layout only, `irori-ext-host` suppressed.
    pub safe_mode: bool,
    /// Local declarative pack directory for live development (`--pack-dev <dir>`).
    pub pack_dev: Option<PathBuf>,
    /// Local extension directory for session development (`--ext-dev <dir>`).
    pub ext_dev: Option<PathBuf>,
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
                "--set-language" => cli.set_language = Some(it.next().unwrap_or_default()),
                s if let Some(val) = s.strip_prefix("--set-language=") => {
                    cli.set_language = Some(val.to_string());
                }
                "--reload-settings" => cli.reload_settings = true,
                "--open-launcher" => cli.open_launcher = it.next().filter(|id| is_slug(id)),
                "--safe-mode" => cli.safe_mode = true,
                "--pack-dev" => {
                    cli.pack_dev = it
                        .next()
                        .filter(|p| !p.trim().is_empty())
                        .map(PathBuf::from);
                }
                s if let Some(val) = s.strip_prefix("--pack-dev=")
                    && !val.trim().is_empty() =>
                {
                    cli.pack_dev = Some(PathBuf::from(val));
                }
                "--ext-dev" => {
                    cli.ext_dev = it
                        .next()
                        .filter(|p| !p.trim().is_empty())
                        .map(PathBuf::from);
                }
                s if let Some(val) = s.strip_prefix("--ext-dev=")
                    && !val.trim().is_empty() =>
                {
                    cli.ext_dev = Some(PathBuf::from(val));
                }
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
            || self.pack_dev.is_some()
            || self.ext_dev.is_some()
            || self.addon.is_some()
            || self.is_live_control()
            || self.capture()
    }

    /// Whether this invocation sends a live configuration control command to
    /// the running instance (`--set-language` or `--reload-settings`).
    pub fn is_live_control(&self) -> bool {
        self.set_language.is_some() || self.reload_settings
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

/// Make relative paths for Windows files, `--pack-dev`, and `--ext-dev`
/// absolute against `cwd`: a running instance gets the arguments with its own
/// working folder.
pub fn absolute_file_args(args: Vec<String>, cwd: &Path) -> Vec<String> {
    let abs = |val: &str| match Path::new(val) {
        p if !val.is_empty() && p.is_relative() => cwd.join(p).to_string_lossy().into_owned(),
        _ => val.to_string(),
    };
    let (mut out, mut expect_dir) = (Vec::with_capacity(args.len()), false);
    for arg in args {
        let next = if expect_dir {
            expect_dir = false;
            abs(&arg)
        } else if matches!(arg.as_str(), "--pack-dev" | "--ext-dev") {
            expect_dir = true;
            arg
        } else if let Some((flag, val)) = arg
            .split_once('=')
            .filter(|(f, _)| matches!(*f, "--pack-dev" | "--ext-dev"))
        {
            format!("{flag}={}", abs(val))
        } else if is_windows_file_arg(&arg) {
            abs(&arg)
        } else {
            arg
        };
        out.push(next);
    }
    out
}

/// Parsed `--set-language` directive validated strictly against shipped locales.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageRequest {
    Set(&'static str),
    System,
    Toggle,
    TogglePair(&'static str, &'static str),
}

/// Strictly parse `--set-language <code|system|toggle|a,b>`.
pub fn parse_language_request(raw: &str) -> anyhow::Result<LanguageRequest> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        anyhow::bail!(
            "--set-language requires a language code, 'system', 'toggle', or '<a>,<b>' (supported: {})",
            crate::live_control::supported_language_codes()
        );
    }
    if trimmed.eq_ignore_ascii_case("system") {
        return Ok(LanguageRequest::System);
    }
    if trimmed.eq_ignore_ascii_case("toggle") {
        return Ok(LanguageRequest::Toggle);
    }
    if let Some((raw_a, raw_b)) = trimmed.split_once(',') {
        if raw_b.contains(',') {
            anyhow::bail!(
                "invalid language toggle pair '{trimmed}'; expected two comma-separated codes like 'en,de'"
            );
        }
        let a = crate::live_control::parse_shipped_language(raw_a).ok_or_else(|| {
            anyhow::anyhow!(
                "unknown language '{}' (supported: {})",
                raw_a.trim(),
                crate::live_control::supported_language_codes()
            )
        })?;
        let b = crate::live_control::parse_shipped_language(raw_b).ok_or_else(|| {
            anyhow::anyhow!(
                "unknown language '{}' (supported: {})",
                raw_b.trim(),
                crate::live_control::supported_language_codes()
            )
        })?;
        if a == b {
            anyhow::bail!("language toggle pair requires two different languages (got '{a},{b}')");
        }
        return Ok(LanguageRequest::TogglePair(a, b));
    }
    crate::live_control::parse_shipped_language(trimmed)
        .map(LanguageRequest::Set)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "unknown language '{trimmed}' (supported: {}, or 'system', 'toggle', '<a>,<b>')",
                crate::live_control::supported_language_codes()
            )
        })
}

/// Reject startup-only flags (`--safe-mode`) when forwarded to an already-running
/// Irori instance via single-instance IPC instead of silently ignoring them.
pub fn validate_forwarded_instance(cli: &Cli) -> anyhow::Result<()> {
    if cli.safe_mode {
        anyhow::bail!(
            "--safe-mode cannot be applied to an already-running Irori instance; quit Irori first and restart with --safe-mode"
        );
    }
    Ok(())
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
      --set-language <spec>     Switch the running Irori's UI language live: a locale code
                                (e.g. en, de, pt_BR), 'system', 'toggle', or a pair 'en,de'
      --reload-settings         Reload settings.json live in the running Irori instance
      --toggle-hud              Toggle MangoHud Next visibility for the active Linux game
                                (bind to a key in your compositor if global grabs are blocked)
      --open-launcher <id>      Open a third-party launcher set up in Irori
                                (battlenet, ea, ubisoft, rockstar)
      --safe-mode               Use builtin theme/layout and disable extensions for this session
      --pack-dev <dir>          Load a local declarative theme/layout pack folder for development
      --ext-dev <dir>           Load a local extension folder for session development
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
#[path = "cli_tests.rs"]
mod tests;

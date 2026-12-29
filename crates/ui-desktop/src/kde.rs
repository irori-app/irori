//! KDE Plasma's colour scheme, turned into an Irori theme.
//!
//! Plasma colours every app from one colour scheme at a time, so Irori reads it
//! too rather than bundling Breeze lookalikes. Plasma copies the scheme into
//! `kdeglobals` when it first starts and whenever one is applied, but that copy
//! can lack colours or be gone while the file only names a scheme, or not even
//! that, which is why a colour is looked for in `kdeglobals` and then in the
//! scheme's own file. Nothing happens outside a Plasma session:
//! any KDE app leaves a `kdeglobals` behind on whatever desktop it ran, so the
//! session decides, not the files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use futures::channel::mpsc;
use gpui_kit::{Rgba, rgb};
use irori_core_io::fs_watch::{self, RecursiveMode, WatchGuard};

use crate::desktop_theme::{DesktopThemes, Palette, mix, on};

fn sanitize_scheme_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            c => c,
        })
        .collect();
    if clean.chars().all(|c| matches!(c, '.' | ' ')) {
        "_".into()
    } else {
        clean
    }
}

const GLOBALS: &str = "kdeglobals";

/// Holds the defaults of the Global Theme in use. Plasma puts it on
/// `XDG_CONFIG_DIRS` for its session, which a program started some other way
/// may not inherit.
const DEFAULTS_DIR: &str = "kdedefaults";

/// What Plasma shows when nothing names a scheme.
const DEFAULT_SCHEME: &str = "BreezeLight";

const VIEW: &str = "Colors:View";
const WINDOW: &str = "Colors:Window";
const BUTTON: &str = "Colors:Button";

/// Whether this is a Plasma session.
pub fn running() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| names_kde(&desktops))
}

fn names_kde(desktops: &str) -> bool {
    desktops
        .split(':')
        .any(|desktop| desktop.eq_ignore_ascii_case("KDE"))
}

/// The user's own folder, and the same folder under the home folder. A Flatpak
/// has a folder of its own, but the desktop's stays where it always is, which
/// Irori's Flatpak can read.
fn user_dirs(own: Option<PathBuf>, in_home: &str) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = own
        .into_iter()
        .chain(dirs::home_dir().map(|home| home.join(in_home)))
        .collect();
    dirs.dedup();
    dirs
}

fn user_config_dirs() -> Vec<PathBuf> {
    user_dirs(dirs::config_dir(), ".config")
}

fn list_from_env(name: &str, fallback: &str) -> Vec<PathBuf> {
    std::env::var(name)
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| fallback.to_string())
        .split(':')
        .map(PathBuf::from)
        .collect()
}

/// Where `kdeglobals` can be, the one that wins first.
fn config_dirs() -> Vec<PathBuf> {
    let user = user_config_dirs();
    let defaults: Vec<PathBuf> = user.iter().map(|dir| dir.join(DEFAULTS_DIR)).collect();
    user.into_iter()
        .chain(defaults)
        .chain(list_from_env("XDG_CONFIG_DIRS", "/etc/xdg"))
        .collect()
}

/// Where colour schemes are kept, the one that wins first.
fn data_dirs() -> Vec<PathBuf> {
    user_dirs(dirs::data_dir(), ".local/share")
        .into_iter()
        .chain(list_from_env(
            "XDG_DATA_DIRS",
            "/usr/local/share:/usr/share",
        ))
        .collect()
}

/// Everything Irori reads, kept as text to tell cheaply whether it changed.
#[derive(PartialEq)]
pub struct Files {
    /// Every `kdeglobals` there is, the one that wins first.
    globals: Vec<String>,
    /// The active colour scheme.
    scheme: Option<String>,
}

fn read_from(config_dirs: &[PathBuf], data_dirs: &[PathBuf]) -> Option<Files> {
    let globals = irori_platform::desktop_theme::read_all_in_dirs(config_dirs, GLOBALS);
    let configs: Vec<Config> = globals.iter().map(|text| parse_config(text)).collect();
    let name = configs
        .iter()
        .find_map(|config| config.get("General")?.get("ColorScheme"))
        .map_or_else(
            || DEFAULT_SCHEME.to_string(),
            |name| sanitize_scheme_name(name),
        );
    let file = Path::new("color-schemes").join(format!("{name}.colors"));
    let scheme = irori_platform::desktop_theme::read_first_in_dirs(data_dirs, &file);
    (!globals.is_empty() || scheme.is_some()).then_some(Files { globals, scheme })
}

/// Plasma's colour settings, if there are any.
pub fn read() -> Option<Files> {
    read_from(&config_dirs(), &data_dirs())
}

/// Watch for colour scheme changes. KDE replaces `kdeglobals` instead of
/// writing to it, so what can be watched is the folder holding it. That folder
/// is a busy one, but its other files stop at the check here.
pub fn watch() -> Option<(WatchGuard, mpsc::UnboundedReceiver<()>)> {
    let user = user_config_dirs();
    let defaults: Vec<PathBuf> = user.iter().map(|dir| dir.join(DEFAULTS_DIR)).collect();
    let dirs: Vec<PathBuf> = user
        .into_iter()
        .chain(defaults)
        .filter(|dir| dir.is_dir())
        .collect();
    if dirs.is_empty() {
        return None;
    }
    let (tx, rx) = mpsc::unbounded();
    let mut watcher = match fs_watch::subscribe(move |event| {
        if !event.kind.is_access() && event.paths.iter().any(|path| is_globals(path)) {
            let _ = tx.unbounded_send(());
        }
    }) {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!("watching KDE's colours: {e}");
            return None;
        }
    };
    for dir in &dirs {
        if let Err(e) = watcher.watch(dir, RecursiveMode::NonRecursive) {
            tracing::warn!("watching {}: {e}", dir.display());
        }
    }
    Some((watcher, rx))
}

fn is_globals(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == GLOBALS)
}

/// The groups of a KConfig file by name, each with its keys.
type Config = HashMap<String, HashMap<String, String>>;

/// `name` without KConfig's flags, as in `BackgroundNormal[$e]`.
fn without_flags(name: &str) -> &str {
    name.split_once("[$").map_or(name, |(name, _)| name)
}

/// Read a KConfig file. A group nested in another keeps its full name, as in
/// `Colors:Header][Inactive`, so its keys don't reach the outer group.
fn parse_config(text: &str) -> Config {
    let mut config = Config::new();
    let mut group = None;
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[') {
            group = header
                .strip_suffix(']')
                .map(|name| without_flags(name).trim_end_matches(']').to_string());
        } else if let (Some(group), Some((key, value))) = (&group, line.split_once('=')) {
            config.entry(group.clone()).or_default().insert(
                without_flags(key).trim().to_string(),
                value.trim().to_string(),
            );
        }
    }
    config
}

/// A colour as KConfig writes it, `r,g,b` from 0 to 255 with an alpha that
/// colour schemes have no use for, or as it also takes it, `#rrggbb`.
fn parse_color(text: &str) -> Option<Rgba> {
    if let Some(digits) = text.strip_prefix('#') {
        return u32::from_str_radix(digits, 16)
            .ok()
            .filter(|_| digits.len() == 6)
            .map(rgb);
    }
    let channels = text
        .split(',')
        .map(|channel| channel.trim().parse().ok())
        .collect::<Option<Vec<u8>>>()?;
    match channels[..] {
        [r, g, b] | [r, g, b, _] => Some(rgb(u32::from_be_bytes([0, r, g, b]))),
        _ => None,
    }
}

/// The colour for `key` of `group` in the first file that has a usable one.
fn find_color(configs: &[Config], group: &str, key: &str) -> Option<Rgba> {
    configs
        .iter()
        .find_map(|config| parse_color(config.get(group)?.get(key)?))
}

/// The palette for Plasma's colours, the first of `configs` winning. `None`
/// when even the background, its text or the accent is missing. Other colours
/// fall back to what suits them.
fn palette(configs: &[Config]) -> Option<Palette> {
    let color = |group: &str, key: &str| find_color(configs, group, key);
    let view_or_window = |key: &str| color(VIEW, key).or_else(|| color(WINDOW, key));

    let background = view_or_window("BackgroundNormal")?;
    let foreground = view_or_window("ForegroundNormal")?;
    // Not the selection first: Plasma darkens or lightens it from the accent to
    // keep selected text readable, so it can be far from what the user picked.
    let accent = color("General", "AccentColor")
        .or_else(|| color(VIEW, "DecorationFocus"))
        .or_else(|| color("Colors:Selection", "BackgroundNormal"))?;
    let tint = |amount: f32| mix(background, foreground, amount);
    let status = |key: &str, fallback: u32| view_or_window(key).unwrap_or(rgb(fallback));
    let panel = color(WINDOW, "BackgroundNormal").unwrap_or_else(|| tint(0.04));
    let red = status("ForegroundNegative", 0xda4453);
    let yellow = status("ForegroundNeutral", 0xf67400);
    Some(Palette {
        name: "KDE Plasma",
        // Colour schemes don't say, and a Plasma session has no other mode.
        dark: on(background) == rgb(0xffffff),
        accent,
        background,
        // As in KDE's own apps: content on the view's colour, chrome and the
        // cards inside content on the window's.
        sidebar: panel,
        panel,
        raised: panel,
        // The only surface schemes keep lifted off both of those.
        popover: color(BUTTON, "BackgroundNormal").unwrap_or_else(|| tint(0.08)),
        foreground,
        muted: view_or_window("ForegroundInactive")
            .unwrap_or_else(|| mix(foreground, background, 0.3)),
        bright_foreground: foreground,
        red,
        green: status("ForegroundPositive", 0x27ae60),
        yellow,
        blue: status("ForegroundLink", 0x2980b9),
        magenta: status("ForegroundVisited", 0x9b59b6),
        cyan: status("ForegroundActive", 0x3daee9),
        // Schemes have no orange, and their neutral text is one already, which
        // charts need told apart from this.
        orange: mix(yellow, red, 0.5),
        // Schemes don't hold corners. These sit near Breeze's.
        radius: 6,
        radius_lg: 10,
    })
}

/// The Irori theme for Plasma's colours.
pub fn themes(files: &Files) -> Option<DesktopThemes> {
    let configs: Vec<Config> = files
        .globals
        .iter()
        .chain(&files.scheme)
        .map(|text| parse_config(text))
        .collect();
    palette(&configs)?.theme().map(DesktopThemes::single)
}

#[cfg(any(test, feature = "test-fixtures"))]
pub mod test_fixtures {
    use super::Files;

    /// A dark colour scheme, as `kdeglobals` holds it once one was applied.
    pub const DARK: &str = "\
[ColorEffects:Disabled]
Color=56,56,56

[Colors:Button]
BackgroundNormal=41,44,48
ForegroundNormal=252,252,252

[Colors:Header]
BackgroundNormal=46,50,54

[Colors:Header][Inactive]
BackgroundNormal=32,35,38

[Colors:Selection]
BackgroundNormal=61,174,233
ForegroundNormal=252,252,252

[Colors:View]
BackgroundAlternate=29,31,34
BackgroundNormal=20,22,24
DecorationFocus=61,174,233
ForegroundActive=61,174,233
ForegroundInactive=161,169,177
ForegroundLink=29,153,243
ForegroundNegative=218,68,83
ForegroundNeutral=246,116,0
ForegroundNormal=252,252,252
ForegroundPositive=39,174,96
ForegroundVisited=155,89,182

[Colors:Window]
BackgroundNormal=32,35,38
ForegroundNormal=252,252,252

[General]
ColorScheme=BreezeDark

[KDE]
LookAndFeelPackage=org.kde.breezedark.desktop
";

    /// A light colour scheme, as its file in `color-schemes` looks.
    pub const LIGHT: &str = "\
[Colors:Button]
BackgroundNormal=252,252,252

[Colors:Selection]
BackgroundNormal=61,174,233

[Colors:View]
BackgroundNormal=252,252,252
DecorationFocus=61,174,233
ForegroundInactive=112,125,138
ForegroundLink=41,128,185
ForegroundNegative=218,68,83
ForegroundNeutral=246,116,0
ForegroundNormal=35,38,41
ForegroundPositive=39,174,96
ForegroundVisited=155,89,182

[Colors:Window]
BackgroundNormal=239,240,241
ForegroundNormal=35,38,41

[General]
Name=Breeze Light
";

    pub fn files(globals: &str) -> Files {
        Files {
            globals: vec![globals.to_string()],
            scheme: None,
        }
    }
}

#[cfg(test)]
#[path = "kde_tests.rs"]
pub(crate) mod tests;

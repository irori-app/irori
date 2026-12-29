//! COSMIC's desktop theme, turned into an Irori theme.
//!
//! COSMIC keeps a finished light and dark theme side by side, one small RON
//! file per field, and every app reads them, so Irori does too rather than
//! bundling lookalikes. Settings the user never changed exist only as the
//! system's defaults, which is why a field is looked for in both places.
//! Nothing happens outside a COSMIC session: its files can stay behind on a
//! machine that tried it once, so the session decides, not the files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use futures::channel::mpsc;
use gpui_kit::{Rgba, rgb};
use irori_core::fs_watch::{self, RecursiveMode, WatchGuard};
use serde::Deserialize;

use crate::desktop_theme::{DesktopThemes, Frost, Palette, mix};

const DARK_ID: &str = "com.system76.CosmicTheme.Dark";
const LIGHT_ID: &str = "com.system76.CosmicTheme.Light";
const MODE_ID: &str = "com.system76.CosmicTheme.Mode";

/// What the theme ids have in common, to tell their changes from those of the
/// many other settings under the same folder.
const THEME_PREFIX: &str = "com.system76.CosmicTheme.";

/// The theme's fields Irori uses, each a file of its own.
const FIELDS: &[&str] = &[
    "accent",
    "background",
    "corner_radii",
    "destructive",
    "frosted_windows",
    "palette",
    "primary",
    "secondary",
    "success",
    "transparent_background",
    "warning",
];

/// Whether this is a COSMIC session.
pub(crate) fn running() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| names_cosmic(&desktops))
}

fn names_cosmic(desktops: &str) -> bool {
    desktops
        .split(':')
        .any(|desktop| desktop.eq_ignore_ascii_case("COSMIC"))
}

/// COSMIC's settings of the user, which win.
fn user_root() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("cosmic"))
}

/// Where COSMIC looks for settings: the user's, then the system's defaults.
fn roots() -> Vec<PathBuf> {
    let data = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    user_root()
        .into_iter()
        .chain(data.split(':').map(|dir| Path::new(dir).join("cosmic")))
        .collect()
}

/// The contents of the files making up COSMIC's theme, by field.
type ThemeFiles = BTreeMap<&'static str, String>;

/// Everything Irori reads, kept as text to tell cheaply whether it changed.
#[derive(PartialEq)]
pub(crate) struct Files {
    is_dark: Option<String>,
    light: ThemeFiles,
    dark: ThemeFiles,
}

/// The newest version of a setting. The schema moves with COSMIC, and only the
/// newest is kept up to date: an older folder may hold a theme long replaced.
fn latest_version(roots: &[PathBuf], id: &str) -> Option<u32> {
    irori_platform::desktop_theme::cosmic_latest_version(roots, id)
}

fn read_field(roots: &[PathBuf], id: &str, version: u32, field: &str) -> Option<String> {
    irori_platform::desktop_theme::cosmic_read_field(roots, id, version, field)
}

fn read_theme(roots: &[PathBuf], id: &str) -> ThemeFiles {
    let Some(version) = latest_version(roots, id) else {
        return ThemeFiles::new();
    };
    FIELDS
        .iter()
        .filter_map(|field| Some((*field, read_field(roots, id, version, field)?)))
        .collect()
}

fn read_from(roots: &[PathBuf]) -> Option<Files> {
    let files = Files {
        is_dark: read_field(roots, MODE_ID, 1, "is_dark"),
        light: read_theme(roots, LIGHT_ID),
        dark: read_theme(roots, DARK_ID),
    };
    (!files.light.is_empty() || !files.dark.is_empty()).then_some(files)
}

/// COSMIC's theme files, if there are any.
pub(crate) fn read() -> Option<Files> {
    read_from(&roots())
}

/// Watch for theme changes. The whole folder is watched because a theme's
/// folder only appears once the user first changes something.
pub(crate) fn watch() -> Option<(WatchGuard, mpsc::UnboundedReceiver<()>)> {
    let root = user_root().filter(|root| root.is_dir())?;
    let (tx, rx) = mpsc::unbounded();
    let mut watcher = match fs_watch::subscribe(move |event| {
        if !event.kind.is_access() && event.paths.iter().any(|path| is_theme_path(path)) {
            let _ = tx.unbounded_send(());
        }
    }) {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!("watching COSMIC's theme: {e}");
            return None;
        }
    };
    if let Err(e) = watcher.watch(&root, RecursiveMode::Recursive) {
        tracing::warn!("watching {}: {e}", root.display());
    }
    Some((watcher, rx))
}

fn is_theme_path(path: &Path) -> bool {
    path.components().any(|part| {
        part.as_os_str()
            .to_str()
            .is_some_and(|part| part.starts_with(THEME_PREFIX))
    })
}

/// A colour as COSMIC writes it: hex since schema v2, and channels from 0 to 1
/// before it.
#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum Color {
    Hex(HexColor),
    Channels {
        red: f32,
        green: f32,
        blue: f32,
        #[serde(default = "opaque")]
        alpha: f32,
    },
}

fn opaque() -> f32 {
    1.0
}

/// `#rrggbb` or `#rrggbbaa`.
#[derive(Clone, Copy)]
struct HexColor(Rgba);

impl<'de> Deserialize<'de> for HexColor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        parse_hex(&text)
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom(format!("not a colour: {text}")))
    }
}

fn parse_hex(text: &str) -> Option<Rgba> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(rgb(value)),
        8 => Some(Rgba {
            a: (value & 0xff) as f32 / 255.0,
            ..rgb(value >> 8)
        }),
        _ => None,
    }
}

impl Color {
    fn rgba(self) -> Rgba {
        match self {
            Self::Hex(HexColor(color)) => color,
            Self::Channels {
                red,
                green,
                blue,
                alpha,
            } => Rgba {
                r: red,
                g: green,
                b: blue,
                a: alpha,
            },
        }
    }

    /// The colour as it shows on `surface`: with frosted glass on, COSMIC's
    /// colours can be see-through, while Irori's translucency is its own.
    fn over(self, surface: Rgba) -> Rgba {
        let color = self.rgba();
        mix(surface, color, color.a)
    }
}

/// A surface and the text on it.
#[derive(Deserialize)]
struct Container {
    base: Color,
    on: Color,
}

/// A coloured element, such as the accent.
#[derive(Deserialize)]
struct Component {
    base: Color,
}

/// The colours of the theme's palette Irori has no field for.
#[derive(Deserialize)]
struct Accents {
    /// COSMIC's teal: its bluest accent is the indigo.
    accent_blue: Color,
    accent_indigo: Color,
    accent_purple: Color,
    accent_orange: Color,
}

/// How round the desktop's corners are, per corner.
#[derive(Deserialize)]
struct CornerRadii {
    radius_s: [f32; 4],
    radius_m: [f32; 4],
}

fn parse<'a, T: Deserialize<'a>>(files: &'a ThemeFiles, field: &str) -> Option<T> {
    let text = files.get(field)?;
    ron::from_str(text)
        .inspect_err(|e| tracing::warn!("COSMIC's theme, {field}: {e}"))
        .ok()
}

/// The palette for one of COSMIC's themes. `None` when even the background,
/// its text or the accent is missing, as they would be in a schema Irori does
/// not know yet. Other colours fall back to what suits them.
fn palette(files: &ThemeFiles, dark: bool) -> Option<Palette> {
    let window: Container = parse(files, "background")?;
    let accent: Component = parse(files, "accent")?;
    let background = window
        .base
        .over(rgb(if dark { 0x000000 } else { 0xffffff }));
    let foreground = window.on.over(background);
    let color = |field: &str, fallback: u32| {
        parse::<Component>(files, field).map_or(rgb(fallback), |c| c.base.over(background))
    };
    let surface = |field: &str, fallback: Rgba| {
        parse::<Container>(files, field).map_or(fallback, |c| c.base.over(background))
    };
    let tint = |amount: f32| mix(background, foreground, amount);
    let panel = surface("primary", tint(0.04));
    let accents = parse::<Accents>(files, "palette");
    let extra = |pick: fn(&Accents) -> Color, fallback: u32| {
        accents
            .as_ref()
            .map_or(rgb(fallback), |a| pick(a).over(background))
    };
    let radii = parse::<CornerRadii>(files, "corner_radii");
    let radius = |pick: fn(&CornerRadii) -> f32, fallback: u32| {
        radii.as_ref().map_or(fallback, |r| pick(r).round() as u32)
    };
    Some(Palette {
        name: if dark { "COSMIC Dark" } else { "COSMIC Light" },
        dark,
        accent: accent.base.over(background),
        background,
        sidebar: panel,
        panel,
        // Irori washes pages with this colour, which expects a small step from
        // the background. COSMIC's next surface up is too far in light themes,
        // where it is nearly white on grey, so it only goes to what floats.
        raised: panel,
        popover: surface("secondary", tint(0.08)),
        foreground,
        muted: mix(foreground, background, 0.3),
        bright_foreground: foreground,
        red: color("destructive", 0xf2555a),
        green: color("success", 0x4fd18b),
        yellow: color("warning", 0xf5c451),
        blue: extra(|a| a.accent_indigo, 0x5aa9ff),
        magenta: extra(|a| a.accent_purple, 0xc58af9),
        cyan: extra(|a| a.accent_blue, 0x4fd1d9),
        orange: extra(|a| a.accent_orange, 0xeb6834),
        radius: radius(|r| r.radius_s[0], 10),
        radius_lg: radius(|r| r.radius_m[0], 14),
    })
}

/// COSMIC's frosted glass for windows. The see-through background holds both
/// of its sliders: blur strength and opacity each move this alpha, and the
/// compositor applies the blur itself.
fn frost(files: &ThemeFiles) -> Option<Frost> {
    let on = ron::from_str(files.get("frosted_windows")?).ok()?;
    let opacity = parse::<Component>(files, "transparent_background")
        .map(|window| (window.base.rgba().a * 255.0).round() as u8);
    Some(Frost { on, opacity })
}

/// The Irori themes for COSMIC's files.
pub(crate) fn themes(files: &Files) -> Option<DesktopThemes> {
    let theme = |files: &ThemeFiles, dark| palette(files, dark)?.theme();
    let light = theme(&files.light, false);
    let dark = theme(&files.dark, true);
    let is_dark = files
        .is_dark
        .as_deref()
        .and_then(|text| ron::from_str(text).ok())
        // COSMIC starts dark until told otherwise.
        .unwrap_or(true);
    let frost = frost(if is_dark { &files.dark } else { &files.light });
    (light.is_some() || dark.is_some()).then_some(DesktopThemes {
        light,
        dark,
        is_dark,
        frost,
    })
}

#[cfg(test)]
#[path = "cosmic_tests.rs"]
pub(crate) mod tests;

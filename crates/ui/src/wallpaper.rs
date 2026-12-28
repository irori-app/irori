//! Colours pywal, wallust or matugen made from the wallpaper, turned into an
//! Irori theme.
//!
//! These tools theme a whole desktop from its wallpaper by writing colour
//! files the other programs read, so Irori reads one too:
//!
//! - pywal's `colors.json`, in `$PYWAL_CACHE_DIR` or `~/.cache/wal`: the
//!   terminal's `special` background, foreground and cursor, and its sixteen
//!   `colors`. wallust writes the same file when its templates include
//!   pywal's (`pywal = true`, target `~/.cache/wal`); its own cache is named
//!   after each wallpaper and says nothing of which is current.
//! - matugen writes nothing of its own: it renders the user's templates. So
//!   Irori reads a file the user names, holding Material You colour roles
//!   (`primary`, `surface`, `on_surface`…): either `matugen … --json hex`'s
//!   output, old (`colors.dark.primary`) or new (`colors.primary.dark`), or a
//!   template of flat keys (see `docs/PLATFORMS.md`).
//!
//! The files exist without the user wanting Irori themed, and stay behind once
//! they stop using the tool, so this is off unless `iroriUi.wallpaperColors`
//! turns it on. The tools write by renaming, so the folder is watched, not the
//! file.

use std::path::{Path, PathBuf};

use futures::channel::mpsc;
use gpui_kit::{Rgba, rgb};
use irori_core_io::fs_watch::{self, RecursiveMode, WatchGuard};
use serde_json::Value;

use crate::desktop_theme::{DesktopThemes, Palette, mix, on};

/// pywal's colours file, the one the setting means when it names none.
pub(crate) fn default_file() -> Option<PathBuf> {
    let dir = match std::env::var_os("PYWAL_CACHE_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => dirs::home_dir()?.join(".cache").join("wal"),
    };
    Some(dir.join("colors.json"))
}

/// The file `setting` (`iroriUi.wallpaperColorsFile`) names: pywal's when it
/// is empty, with a leading `~` meaning the home folder, as in the tools' own
/// configuration.
pub(crate) fn resolve(setting: &str) -> Option<PathBuf> {
    let setting = setting.trim();
    if setting.is_empty() {
        return default_file();
    }
    if setting == "~" {
        return dirs::home_dir();
    }
    if let Some(rest) = setting
        .strip_prefix("~/")
        .or_else(|| setting.strip_prefix("~\\"))
    {
        return Some(dirs::home_dir()?.join(rest));
    }
    Some(PathBuf::from(setting))
}

/// Maximum wallpaper colour palette file size read from disk.
const MAX_PALETTE_BYTES: u64 = 1024 * 1024;

/// The colours file's contents, if it can be read.
pub(crate) fn read(file: &Path) -> Option<String> {
    irori_platform::desktop_theme::read_wallpaper_palette(file, MAX_PALETTE_BYTES)
}

/// What a colours file holds: a theme for one mode or both.
#[derive(Debug, PartialEq)]
pub(crate) struct Colors {
    light: Option<Palette>,
    dark: Option<Palette>,
    /// The mode the tool was run in, where both are there.
    is_dark: bool,
}

impl Colors {
    /// The themes these colours make. `None` when neither builds.
    pub(crate) fn themes(&self) -> Option<DesktopThemes> {
        let light = self.light.as_ref().and_then(Palette::theme);
        let dark = self.dark.as_ref().and_then(Palette::theme);
        let is_dark = match (&light, &dark) {
            (None, None) => return None,
            (Some(_), None) => false,
            (None, Some(_)) => true,
            (Some(_), Some(_)) => self.is_dark,
        };
        Some(DesktopThemes {
            light,
            dark,
            is_dark,
            frost: None,
        })
    }
}

/// Read a colours file, whichever tool wrote it. `None` when it holds no
/// background, text and accent colour.
pub(crate) fn parse(text: &str) -> Option<Colors> {
    let doc: Value = irori_core_io::json_store::from_str(text).ok()?;
    if doc.get("special").is_some_and(Value::is_object) {
        return pywal(&doc).map(|palette| {
            let is_dark = palette.dark;
            let (light, dark) = if is_dark {
                (None, Some(palette))
            } else {
                (Some(palette), None)
            };
            Colors {
                light,
                dark,
                is_dark,
            }
        });
    }
    material(&doc)
}

fn parse_color(text: &str) -> Option<Rgba> {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    // An alpha channel (`#rrggbbaa`) is the terminal's; Irori's surfaces stay
    // opaque and its own translucency decides.
    let digits = match digits.len() {
        6 => digits,
        8 => digits.get(..6)?,
        _ => return None,
    };
    u32::from_str_radix(digits, 16).ok().map(rgb)
}

/// Whether text on `background` would be white: a dark theme.
fn is_dark(background: Rgba) -> bool {
    on(background) == rgb(0xffffff)
}

fn name(dark: bool) -> &'static str {
    if dark {
        "Wallpaper Dark"
    } else {
        "Wallpaper Light"
    }
}

/// pywal's file. Its sixteen colours are hues of the wallpaper in terminal
/// order, not a red that means danger, so warnings and errors keep Irori's
/// own colours and only the accent and chart colours come from it.
fn pywal(doc: &Value) -> Option<Palette> {
    let special = doc.get("special");
    let colors = doc.get("colors");
    let get = |group: Option<&Value>, key: &str| parse_color(group?.get(key)?.as_str()?);
    let ansi = |n: u8| get(colors, &format!("color{n}"));

    let background = get(special, "background").or_else(|| ansi(0))?;
    let foreground = get(special, "foreground").or_else(|| ansi(15))?;
    let accent = ansi(4)
        .or_else(|| ansi(1))
        .or_else(|| get(special, "cursor"))?;
    let dark = is_dark(background);
    let tint = |amount: f32| mix(background, foreground, amount);
    Some(Palette {
        name: name(dark),
        dark,
        accent,
        background,
        // Darkening a light wallpaper's background towards black could leave
        // no text colour that reads on it, so light themes only tint it.
        sidebar: if dark {
            mix(background, rgb(0x000000), 0.15)
        } else {
            tint(0.04)
        },
        panel: tint(0.03),
        raised: tint(0.07),
        popover: if dark {
            tint(0.09)
        } else {
            mix(background, rgb(0xffffff), 0.6)
        },
        foreground,
        // The bright black terminal themes use for comments and hints.
        muted: ansi(8).unwrap_or_else(|| mix(foreground, background, 0.3)),
        bright_foreground: ansi(15).unwrap_or(foreground),
        red: rgb(0xf2555a),
        green: rgb(0x4fd18b),
        yellow: rgb(0xf5c451),
        blue: rgb(0x5aa9ff),
        magenta: ansi(5).unwrap_or(rgb(0xc58af9)),
        cyan: ansi(6).unwrap_or(rgb(0x4fd1d9)),
        orange: rgb(0xeb6834),
        radius: 10,
        radius_lg: 14,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Dark,
    Light,
}

impl Mode {
    fn key(self) -> &'static str {
        match self {
            Mode::Dark => "dark",
            Mode::Light => "light",
        }
    }
}

/// A colour as matugen writes it: a string, or `{"color": "#…"}` in its
/// newer JSON output.
fn color_value(value: &Value) -> Option<Rgba> {
    match value {
        Value::String(text) => parse_color(text),
        Value::Object(map) => parse_color(map.get("color")?.as_str()?),
        _ => None,
    }
}

/// Material You roles, in any of the shapes matugen's JSON takes: name then
/// mode (`colors.primary.dark`, with `default` for the mode it was run in),
/// mode then name (`colors.dark.primary`, before matugen 3), or flat keys a
/// template wrote, the same for either mode.
fn material(doc: &Value) -> Option<Colors> {
    let colors = doc.get("colors").filter(|c| c.is_object()).unwrap_or(doc);
    let role = |names: &[&str], mode: Mode| {
        names.iter().find_map(|name| {
            if let Some(entry) = colors.get(*name) {
                if let Some(color) = color_value(entry) {
                    return Some(color);
                }
                if let Some(color) = entry
                    .get(mode.key())
                    .or_else(|| entry.get("default"))
                    .and_then(color_value)
                {
                    return Some(color);
                }
            }
            colors.get(mode.key())?.get(*name).and_then(color_value)
        })
    };
    let said = match doc.get("mode").and_then(Value::as_str) {
        Some(mode) if mode.eq_ignore_ascii_case("dark") => Some(true),
        Some(mode) if mode.eq_ignore_ascii_case("light") => Some(false),
        _ => doc.get("is_dark_mode").and_then(Value::as_bool),
    };

    let mut found = Colors {
        light: None,
        dark: None,
        is_dark: said.unwrap_or(true),
    };
    for mode in [Mode::Dark, Mode::Light] {
        let Some(palette) = material_palette(&|names| role(names, mode)) else {
            continue;
        };
        // A template's flat keys make one palette, whose mode goes by its
        // background; each mode's slot takes only the palette for it.
        let slot = if palette.dark {
            &mut found.dark
        } else {
            &mut found.light
        };
        if slot.is_none() {
            *slot = Some(palette);
        }
    }
    if found.dark.is_none() && found.light.is_none() {
        return None;
    }
    if said.is_none() && (found.dark.is_none() || found.light.is_none()) {
        found.is_dark = found.dark.is_some();
    }
    Some(found)
}

fn material_palette(role: &dyn Fn(&[&str]) -> Option<Rgba>) -> Option<Palette> {
    let background = role(&["surface", "background"])?;
    let foreground = role(&["on_surface", "on_background"])?;
    let accent = role(&["primary"])?;
    let dark = is_dark(background);
    let tint = |amount: f32| mix(background, foreground, amount);
    let named = |names: &[&str], fallback: u32| role(names).unwrap_or(rgb(fallback));
    Some(Palette {
        name: name(dark),
        dark,
        accent,
        background,
        // Material's navigation surfaces, then its containers by elevation.
        sidebar: role(&["surface_container_low", "surface_container"])
            .unwrap_or_else(|| mix(background, rgb(0x000000), 0.15)),
        panel: role(&["surface_container"]).unwrap_or_else(|| tint(0.03)),
        raised: role(&["surface_container_high"]).unwrap_or_else(|| tint(0.07)),
        popover: role(&["surface_container_highest", "surface_container_high"])
            .unwrap_or_else(|| tint(0.09)),
        foreground,
        muted: role(&["on_surface_variant", "outline"])
            .unwrap_or_else(|| mix(foreground, background, 0.3)),
        bright_foreground: foreground,
        // Material has an error role and no other status colours.
        red: named(&["error"], 0xf2555a),
        green: rgb(0x4fd18b),
        yellow: rgb(0xf5c451),
        blue: rgb(0x5aa9ff),
        magenta: named(&["tertiary"], 0xc58af9),
        cyan: named(&["secondary"], 0x4fd1d9),
        orange: rgb(0xeb6834),
        radius: 10,
        radius_lg: 14,
    })
}

/// A watch on a colours file's folder, or on the folder above while the tool
/// hasn't made it yet.
pub(crate) struct Watch {
    watcher: WatchGuard,
    dir: PathBuf,
    watching_dir: bool,
}

impl Watch {
    /// Watch `file`. `None` when neither its folder nor the one above exists,
    /// or the system won't watch them.
    pub(crate) fn new(file: &Path) -> Option<(Self, mpsc::UnboundedReceiver<()>)> {
        let dir = file.parent()?.to_path_buf();
        let names = [file.file_name(), dir.file_name()]
            .into_iter()
            .flatten()
            .map(|name| name.to_os_string())
            .collect::<Vec<_>>();
        let (tx, rx) = mpsc::unbounded();
        let watcher = fs_watch::subscribe(move |event| {
            // pywal writes a few dozen files at once; only its colours matter.
            let ours = event.paths.iter().any(|path| {
                path.file_name()
                    .is_some_and(|n| names.iter().any(|m| m == n))
            });
            if !event.kind.is_access() && ours {
                let _ = tx.unbounded_send(());
            }
        })
        .inspect_err(|e| tracing::warn!("watching the wallpaper's colours: {e}"))
        .ok()?;
        let mut watch = Self {
            watcher,
            dir,
            watching_dir: false,
        };
        watch.rewatch();
        if !watch.watching_dir {
            let parent = watch.dir.parent()?.to_path_buf();
            watch
                .watcher
                .watch(&parent, RecursiveMode::NonRecursive)
                .inspect_err(|e| tracing::debug!("watching {}: {e}", parent.display()))
                .ok()?;
        }
        Some((watch, rx))
    }

    /// Watch the file's folder once it exists, as after pywal's first run.
    pub(crate) fn rewatch(&mut self) {
        if self.watching_dir || !self.dir.is_dir() {
            return;
        }
        match self.watcher.watch(&self.dir, RecursiveMode::NonRecursive) {
            Ok(()) => self.watching_dir = true,
            Err(e) => tracing::warn!("watching {}: {e}", self.dir.display()),
        }
    }
}

#[cfg(test)]
#[path = "wallpaper_tests.rs"]
pub(crate) mod tests;

//! Omarchy's desktop theme, turned into an Irori theme.
//!
//! Omarchy colours the whole desktop from one palette file and rewrites it
//! whenever the user switches theme, so Irori reads that palette instead of
//! bundling Omarchy's themes, and third-party themes work too. The palette only
//! holds a few dozen colours, so the surfaces Irori paints are derived from
//! them. Nothing happens on machines without Omarchy: the files are not there
//! and no folder is watched.

use std::path::PathBuf;

use futures::channel::mpsc;
use gpui_kit::{Rgba, rgb};
use irori_core_io::fs_watch::{self, RecursiveMode, WatchGuard};

use crate::desktop_theme::{DesktopThemes, Palette, mix, on};

/// Where Omarchy keeps the active theme, newest first. Omarchy always uses
/// these paths under the home folder, whatever `XDG_STATE_HOME` says.
const CURRENT: &[&str] = &[".local/state/omarchy/current", ".config/omarchy/current"];

fn current_dirs() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    CURRENT.iter().map(|dir| home.join(dir)).collect()
}

/// The active theme's palette file, if this machine runs Omarchy.
pub(crate) fn read() -> Option<String> {
    irori_platform::desktop_theme::read_first_in_dirs(&current_dirs(), "theme/colors.toml")
}

/// Watch for theme switches. Omarchy swaps the whole theme folder, so the
/// folder holding it is what can be watched: a watch inside would die with the
/// old theme.
pub(crate) fn watch() -> Option<(WatchGuard, mpsc::UnboundedReceiver<()>)> {
    let dirs: Vec<PathBuf> = current_dirs().into_iter().filter(|d| d.is_dir()).collect();
    if dirs.is_empty() {
        return None;
    }
    let (tx, rx) = mpsc::unbounded();
    let mut watcher = match fs_watch::subscribe(move |event| {
        if !event.kind.is_access() {
            let _ = tx.unbounded_send(());
        }
    }) {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!("watching Omarchy's theme: {e}");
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

fn parse_color(text: &str) -> Option<Rgba> {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6)?;
    u32::from_str_radix(digits, 16).ok().map(rgb)
}

/// Read a palette, accepting every spelling Omarchy does: the canonical keys,
/// their legacy short names, and ANSI numbers for the named colours. `None`
/// when even the background, text or accent colour is missing.
fn parse(text: &str) -> Option<Palette> {
    let keys: toml::Table = text.parse().ok()?;
    let color = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| parse_color(keys.get(*name)?.as_str()?))
    };
    let named = |names: &[&str], fallback: u32| color(names).unwrap_or(rgb(fallback));

    let background = color(&["background", "bg"])?;
    let foreground = color(&["foreground", "fg"])?;
    let accent = color(&["accent", "color4"])?;
    let dark = match keys.get("mode").and_then(|mode| mode.as_str()) {
        Some("dark") => true,
        Some("light") => false,
        // Themes older than `mode` only have their colours to go by.
        _ => on(background) == rgb(0xffffff),
    };
    let tint = |amount: f32| mix(background, foreground, amount);
    Some(Palette {
        name: "Omarchy",
        dark,
        accent,
        background,
        sidebar: color(&["dark_background", "dark_bg"])
            .unwrap_or_else(|| mix(background, rgb(0x000000), 0.15)),
        panel: tint(0.03),
        raised: tint(0.07),
        popover: if dark {
            tint(0.09)
        } else {
            mix(background, rgb(0xffffff), 0.6)
        },
        foreground,
        muted: color(&["dark_foreground", "dark_fg"])
            .unwrap_or_else(|| mix(foreground, background, 0.3)),
        bright_foreground: color(&["bright_foreground", "bright_fg"]).unwrap_or(foreground),
        red: named(&["red", "color1"], 0xf2555a),
        green: named(&["green", "color2"], 0x4fd18b),
        yellow: named(&["yellow", "color3"], 0xf5c451),
        blue: named(&["blue", "color4"], 0x5aa9ff),
        magenta: named(&["magenta", "color5"], 0xc58af9),
        cyan: named(&["cyan", "color6"], 0x4fd1d9),
        orange: named(&["orange"], 0xeb6834),
        radius: 10,
        radius_lg: 14,
    })
}

/// The Irori theme for the contents of a palette file.
pub(crate) fn themes(text: &str) -> Option<DesktopThemes> {
    parse(text)?.theme().map(DesktopThemes::single)
}

#[cfg(test)]
#[path = "omarchy_tests.rs"]
pub(crate) mod tests;

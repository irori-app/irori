//! XDG data/application/icon directory resolution and `xdg-icon:<name>`
//! helpers for native Linux desktop apps (including NixOS store-path resilience).

use std::path::{Path, PathBuf};

/// URI prefix used to store themed Linux icons cleanly across NixOS store
/// rebuilds and icon-theme updates.
pub const XDG_ICON_PREFIX: &str = "xdg-icon:";

const ICON_SIZES: &[&str] = &[
    "512x512", "256x256", "128x128", "96x96", "64x64", "48x48", "32x32",
];
const ICON_CONTEXTS: &[&str] = &["apps", "games", "categories"];
const RASTER_EXTS: &[&str] = &["png", "webp", "jpg", "jpeg"];
const FALLBACK_THEMES: &[&str] = &["hicolor", "Adwaita", "breeze", "Papirus"];

fn push_unique(out: &mut Vec<PathBuf>, path: PathBuf) {
    if !path.as_os_str().is_empty() && !out.iter().any(|p| p == &path) {
        out.push(path);
    }
}

/// XDG data roots in freedesktop precedence order: `$XDG_DATA_HOME` (default
/// `~/.local/share`) followed by `$XDG_DATA_DIRS` (default
/// `/usr/local/share:/usr/share`).
pub(crate) fn xdg_data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::with_capacity(6);
    if let Some(home) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        push_unique(&mut dirs, PathBuf::from(home));
    } else if let Some(home) = dirs::home_dir() {
        push_unique(&mut dirs, home.join(".local/share"));
    }
    if let Some(data_dirs) = std::env::var_os("XDG_DATA_DIRS").filter(|v| !v.is_empty()) {
        for dir in std::env::split_paths(&data_dirs) {
            push_unique(&mut dirs, dir);
        }
    } else {
        push_unique(&mut dirs, PathBuf::from("/usr/local/share"));
        push_unique(&mut dirs, PathBuf::from("/usr/share"));
    }
    dirs
}

/// XDG `applications/` directories in precedence order.
pub fn xdg_application_dirs() -> Vec<PathBuf> {
    xdg_data_dirs()
        .into_iter()
        .map(|d| d.join("applications"))
        .collect()
}

/// Directories searched for themed icons and pixmaps on Linux.
pub(crate) fn xdg_icon_search_dirs() -> Vec<PathBuf> {
    let mut out = Vec::with_capacity(12);
    if let Some(home) = dirs::home_dir() {
        push_unique(&mut out, home.join(".icons"));
        push_unique(&mut out, home.join(".local/share/icons"));
        push_unique(&mut out, home.join(".local/share/pixmaps"));
    }
    for data in xdg_data_dirs() {
        push_unique(&mut out, data.join("icons"));
        push_unique(&mut out, data.join("pixmaps"));
    }
    push_unique(&mut out, PathBuf::from("/usr/share/pixmaps"));
    if crate::host::is_flatpak() {
        push_unique(&mut out, PathBuf::from("/run/host/usr/share/icons"));
        push_unique(&mut out, PathBuf::from("/run/host/usr/share/pixmaps"));
        push_unique(&mut out, PathBuf::from("/run/host/usr/local/share/icons"));
    }
    out
}

/// Whether `name` is a safe plain icon name (no path separators or traversal).
pub(crate) fn is_valid_icon_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.contains(['/', '\\', '\0'])
        && name != "."
        && name != ".."
}

/// Whether `path` has a raster or SVG image extension supported by Irori's art
/// pipeline.
pub(crate) fn is_supported_icon_file(path: &Path) -> bool {
    path.is_file()
        && path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "svg"
            )
        })
}

/// Resolve a freedesktop icon name across `icon_dirs`, preferring highest-res
/// raster icons in `hicolor` before scalable SVGs and pixmaps.
pub(crate) fn resolve_xdg_icon_in(name: &str, icon_dirs: &[PathBuf]) -> Option<PathBuf> {
    let name = name.trim();
    if !is_valid_icon_name(name) {
        return None;
    }
    // 1. High-resolution raster icons in standard themes (hicolor first).
    for theme in FALLBACK_THEMES {
        for size in ICON_SIZES {
            for dir in icon_dirs {
                let theme_size = dir.join(theme).join(size);
                if !theme_size.is_dir() {
                    continue;
                }
                for ctx in ICON_CONTEXTS {
                    let ctx_dir = theme_size.join(ctx);
                    for ext in RASTER_EXTS {
                        let candidate = ctx_dir.join(format!("{name}.{ext}"));
                        if candidate.is_file() {
                            return Some(candidate);
                        }
                    }
                }
            }
        }
    }
    // 2. Scalable SVGs in standard themes.
    for theme in FALLBACK_THEMES {
        for dir in icon_dirs {
            let scalable = dir.join(theme).join("scalable");
            if !scalable.is_dir() {
                continue;
            }
            for ctx in ICON_CONTEXTS {
                let candidate = scalable.join(ctx).join(format!("{name}.svg"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    // 3. Direct files in pixmaps or icon roots (e.g. `/usr/share/pixmaps/<name>.png`).
    for dir in icon_dirs {
        if !dir.is_dir() {
            continue;
        }
        for ext in RASTER_EXTS {
            let candidate = dir.join(format!("{name}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        let svg = dir.join(format!("{name}.svg"));
        if svg.is_file() {
            return Some(svg);
        }
    }
    None
}

/// Resolve a freedesktop icon name across the current system's XDG icon dirs.
pub fn resolve_xdg_icon(name: &str) -> Option<PathBuf> {
    resolve_xdg_icon_in(name, &xdg_icon_search_dirs())
}

/// Resolve an `xdg-icon:<name>` URI to a local file path, returning `None` for
/// non-`xdg-icon:` strings or unresolvable icon names.
pub fn resolve_xdg_icon_url(url: &str) -> Option<PathBuf> {
    let name = url.trim().strip_prefix(XDG_ICON_PREFIX)?;
    resolve_xdg_icon(name)
}

/// Convert a `.desktop` `Icon=` value into `(persisted_ref, resolved_path)`.
///
/// - Plain icon names persist as `xdg-icon:<name>` so NixOS rebuilds and icon
///   theme switches keep working.
/// - `/nix/store/...` icon paths collapse to `xdg-icon:<stem>` whenever the
///   stem resolves in `icon_dirs`, avoiding persisted store-hash paths.
/// - Other absolute paths persist directly when they point to a valid image.
pub(crate) fn resolve_icon_ref(
    raw_icon: &str,
    icon_dirs: &[PathBuf],
) -> (Option<String>, Option<PathBuf>) {
    let trimmed = raw_icon.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    if !trimmed.contains('/') {
        if !is_valid_icon_name(trimmed) {
            return (None, None);
        }
        let resolved = resolve_xdg_icon_in(trimmed, icon_dirs);
        return (Some(format!("{XDG_ICON_PREFIX}{trimmed}")), resolved);
    }
    let path = Path::new(trimmed);
    if trimmed.starts_with("/nix/store/")
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        && is_valid_icon_name(stem)
        && let Some(resolved) = resolve_xdg_icon_in(stem, icon_dirs)
    {
        return (Some(format!("{XDG_ICON_PREFIX}{stem}")), Some(resolved));
    }
    if path.is_absolute() && is_supported_icon_file(path) {
        return (Some(trimmed.to_string()), Some(path.to_path_buf()));
    }
    (None, None)
}

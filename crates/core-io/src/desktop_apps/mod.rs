//! Freedesktop `.desktop` application discovery, parsing, icon resolution, and
//! NixOS/Flatpak-resilient normalization for Linux.

mod host_scan;
mod icons;
mod parse;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::{flatpak, host};
pub use host_scan::probe_host_programs;
pub use icons::{XDG_ICON_PREFIX, resolve_xdg_icon, resolve_xdg_icon_url, xdg_application_dirs};
pub use parse::{effective_program, is_valid_desktop_id};

/// Maximum recursion depth when walking XDG `applications/` trees.
pub(crate) const MAX_SCAN_DEPTH: usize = 8;

/// Maximum `.desktop` file size accepted during scanning (256 KiB).
pub(crate) const MAX_DESKTOP_FILE_BYTES: u64 = 256 * 1024;

/// One installed native Linux application discovered from a freedesktop
/// `.desktop` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledDesktopApp {
    /// Freedesktop Desktop File ID (relative path under `applications/` with
    /// `/` replaced by `-`, e.g. `org.supertuxkart.SuperTuxKart.desktop`).
    pub desktop_id: String,
    /// Display name from `Name=` (localized when available).
    pub name: String,
    /// Optional short description from `Comment=`.
    pub comment: Option<String>,
    /// Program to launch (bare command on `PATH` or absolute path; NixOS
    /// `/nix/store/.../bin/<cmd>` paths are collapsed to `<cmd>` when matching
    /// the current `PATH` binary).
    pub exec_program: String,
    /// Direct-argv arguments parsed and expanded from `Exec=` (zero shell).
    pub exec_args: Vec<String>,
    /// Optional `TryExec=` value used for presence checks.
    pub try_exec: Option<String>,
    /// Optional working directory from `Path=`.
    pub working_dir: Option<PathBuf>,
    /// Whether the entry requires a terminal emulator (`Terminal=true`).
    pub terminal: bool,
    /// Persisted icon reference: `xdg-icon:<name>` for themed/NixOS icons or
    /// an absolute file path for custom local icons.
    pub icon_ref: Option<String>,
    /// Resolved on-disk image file for immediate UI display, when found.
    pub icon_path: Option<PathBuf>,
    /// Raw semicolon-delimited `Categories=` tokens.
    pub categories: Vec<String>,
    /// `true` when `Categories=` includes `Game` and excludes `Emulator`.
    pub is_game: bool,
    /// `true` when `Categories=` includes `Emulator`.
    pub is_emulator: bool,
}

impl InstalledDesktopApp {
    /// Reconstruct a shell-quoted command line (`exec_program` + `exec_args`)
    /// suitable for `SideloadApp::command` when `exec_program` is a bare name
    /// or `exec_args` are present.
    pub fn command_string(&self) -> String {
        let mut parts = Vec::with_capacity(1 + self.exec_args.len());
        parts.push(irori_core::cmd_spec::shell_quote(&self.exec_program));
        for arg in &self.exec_args {
            parts.push(irori_core::cmd_spec::shell_quote(arg));
        }
        parts.join(" ")
    }
}

/// Result of scanning installed native Linux desktop applications.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesktopAppsHostState {
    Ready(Vec<InstalledDesktopApp>),
    /// Irori runs inside a Flatpak without `org.freedesktop.Flatpak` host-spawn access.
    HostSpawnBlocked,
    /// Desktop application scanning is unavailable on this platform.
    Unavailable,
}

/// Current desktop environment tokens from `$XDG_CURRENT_DESKTOP`.
pub(crate) fn current_desktops() -> Vec<String> {
    parse_current_desktops(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref())
}

pub(crate) fn parse_current_desktops(raw: Option<&str>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(':')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Preferred POSIX locale from `LC_ALL`, `LC_MESSAGES`, or `LANG`.
pub(crate) fn current_locale() -> Option<String> {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() && trimmed != "C" && trimmed != "POSIX" {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Normalize a `Exec=` program for NixOS resilience:
/// - Preserves bare commands on `PATH`.
/// - Collapses `/nix/store/.../bin/<cmd>` to `<cmd>` when `<cmd>` resolves on
///   `PATH` to the same canonical file.
pub(crate) fn normalize_exec_program(
    raw_program: &str,
    lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> String {
    if !raw_program.contains('/') {
        return raw_program.to_string();
    }
    let path = Path::new(raw_program);
    if raw_program.starts_with("/nix/store/")
        && path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            == Some("bin")
        && let Some(cmd) = path.file_name().and_then(|n| n.to_str())
        && !cmd.is_empty()
        && !cmd.starts_with('.')
        && let Some(on_path) = lookup(cmd)
        && paths_refer_to_same_file(path, &on_path)
    {
        return cmd.to_string();
    }
    raw_program.to_string()
}

pub(crate) fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

/// Whether `program` (bare command on `PATH` or absolute path) exists and is
/// executable according to `lookup`.
pub(crate) fn program_exists(program: &str, lookup: &dyn Fn(&str) -> Option<PathBuf>) -> bool {
    if program.is_empty() {
        return false;
    }
    if program.contains('/') {
        let path = irori_core::paths::expand_home(program);
        if lookup(path.to_string_lossy().as_ref()).is_some() {
            return true;
        }
        is_executable_file(&path)
    } else {
        lookup(program).is_some()
    }
}

#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && (meta.permissions().mode() & 0o111) != 0)
}

#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

/// Compute the freedesktop Desktop File ID from a file path relative to its
/// `applications/` root (`subdir/app.desktop` -> `subdir-app.desktop`).
pub(crate) fn desktop_file_id(root: &Path, file: &Path) -> Option<String> {
    let rel = file.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        let s = comp.as_os_str().to_str()?;
        parts.push(s);
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("-"))
}

/// Collect `(desktop_id, full_path)` files recursively under `root` up to
/// [`MAX_SCAN_DEPTH`], preventing symlink loops via canonical visited dirs.
fn collect_desktop_files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut visited = HashSet::new();
    walk_dir(root, root, 0, &mut visited, &mut out);
    out
}

fn walk_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    out: &mut Vec<(String, PathBuf)>,
) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let canonical = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited.insert(canonical) {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = read_dir.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            walk_dir(root, &path, depth + 1, visited, out);
        } else if meta.is_file()
            && meta.len() <= MAX_DESKTOP_FILE_BYTES
            && path.extension().and_then(|e| e.to_str()) == Some("desktop")
            && let Some(id) = desktop_file_id(root, &path)
        {
            out.push((id, path));
        }
    }
}

/// Sort discovered desktop apps: games first, then case-insensitive display
/// name, then Desktop File ID.
pub(crate) fn sort_desktop_apps(apps: &mut [InstalledDesktopApp]) {
    apps.sort_by(|a, b| {
        b.is_game
            .cmp(&a.is_game)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.desktop_id.cmp(&b.desktop_id))
    });
}

/// Shared context for converting parsed `.desktop` files into
/// [`InstalledDesktopApp`] records (used by local and Flatpak host scans).
pub(crate) struct ScanContext<'a> {
    pub flatpak_export_dirs: &'a [PathBuf],
    pub current_desktops: &'a [String],
    pub locale: Option<&'a str>,
    pub program_lookup: &'a dyn Fn(&str) -> Option<PathBuf>,
    pub icon_dirs: &'a [PathBuf],
}

/// Scan native Linux `.desktop` applications across `app_dirs` using explicit
/// icon dirs, Flatpak export dirs, desktop environment tokens, locale, and
/// executable lookup closure (100% deterministic for offline tests).
pub(crate) fn scan_applications_in(
    app_dirs: &[PathBuf],
    icon_dirs: &[PathBuf],
    flatpak_export_dirs: &[PathBuf],
    current_desktops: &[String],
    locale: Option<&str>,
    program_lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> Vec<InstalledDesktopApp> {
    let mut seen_ids = HashSet::new();
    let mut apps = Vec::new();
    let mut icon_cache: HashMap<String, (Option<String>, Option<PathBuf>)> = HashMap::new();
    let ctx = ScanContext {
        flatpak_export_dirs,
        current_desktops,
        locale,
        program_lookup,
        icon_dirs,
    };

    for root in app_dirs {
        if !root.is_dir() {
            continue;
        }
        for (desktop_id, path) in collect_desktop_files(root) {
            // Record Desktop File ID BEFORE any exclusion checks so a user
            // override (including `Hidden=true` or `NoDisplay=true`) always
            // shadows lower-precedence system entries.
            if !seen_ids.insert(desktop_id.clone()) {
                continue;
            }
            let Ok(contents) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some(app) =
                build_app_from_desktop(&desktop_id, &path, &contents, &ctx, &mut icon_cache)
            {
                apps.push(app);
            }
        }
    }
    sort_desktop_apps(&mut apps);
    apps
}

pub(crate) fn build_app_from_desktop(
    desktop_id: &str,
    path: &Path,
    contents: &str,
    ctx: &ScanContext<'_>,
    icon_cache: &mut HashMap<String, (Option<String>, Option<PathBuf>)>,
) -> Option<InstalledDesktopApp> {
    let raw = parse::parse_desktop_entry(contents, ctx.locale)?;
    if raw.entry_type.as_deref() != Some("Application") || raw.hidden || raw.no_display {
        return None;
    }
    if !parse::matches_desktop_env(&raw.only_show_in, &raw.not_show_in, ctx.current_desktops) {
        return None;
    }
    let name = raw.name.as_deref()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let raw_exec = raw.exec.as_deref()?;
    let (program, exec_args) = parse::parse_exec(raw_exec, &name, raw.icon.as_deref(), Some(path))?;

    if parse::is_flatpak_entry(path, ctx.flatpak_export_dirs, &raw, &program, &exec_args)
        || parse::is_irori_entry(desktop_id, &raw, &program, &exec_args)
        || parse::is_external_launcher_shortcut(&program, &exec_args)
    {
        return None;
    }

    if let Some(try_exec) = raw.try_exec.as_deref()
        && !program_exists(try_exec, ctx.program_lookup)
    {
        return None;
    }
    let (eff_prog, _) = parse::effective_program(&program, &exec_args);
    if !program_exists(eff_prog, ctx.program_lookup) {
        return None;
    }

    let exec_program = normalize_exec_program(&program, ctx.program_lookup);
    let (icon_ref, icon_path) = match raw.icon.as_deref() {
        Some(raw_icon) if !raw_icon.trim().is_empty() => icon_cache
            .entry(raw_icon.to_string())
            .or_insert_with(|| icons::resolve_icon_ref(raw_icon, ctx.icon_dirs))
            .clone(),
        _ => (None, None),
    };
    let is_emulator = raw
        .categories
        .iter()
        .any(|c| c.eq_ignore_ascii_case("Emulator"));
    let is_game = !is_emulator
        && raw
            .categories
            .iter()
            .any(|c| c.eq_ignore_ascii_case("Game"));
    let working_dir = raw
        .path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(irori_core::paths::expand_home);

    Some(InstalledDesktopApp {
        desktop_id: desktop_id.to_string(),
        name,
        comment: raw.comment,
        exec_program,
        exec_args,
        try_exec: raw.try_exec,
        working_dir,
        terminal: raw.terminal,
        icon_ref,
        icon_path,
        categories: raw.categories,
        is_game,
        is_emulator,
    })
}

/// Discover installed native Linux desktop applications on the host.
///
/// Outside Flatpak, scans local XDG application directories inside
/// `spawn_blocking`. Inside Flatpak, queries host entries through a single
/// static `flatpak-spawn --host` script or returns
/// [`DesktopAppsHostState::HostSpawnBlocked`] when host spawn is disallowed.
pub async fn list_installed_apps() -> Result<DesktopAppsHostState> {
    if !cfg!(target_os = "linux") {
        return Ok(DesktopAppsHostState::Unavailable);
    }
    if host::is_flatpak() {
        if !host::can_spawn_host().await {
            return Ok(DesktopAppsHostState::HostSpawnBlocked);
        }
        return host_scan::scan_flatpak_host().await;
    }
    let app_dirs = xdg_application_dirs();
    let icon_dirs = icons::xdg_icon_search_dirs();
    let flatpak_exports = flatpak::flatpak_export_roots();
    let desktops = current_desktops();
    let locale = current_locale();
    let apps = irori_core::task::spawn_blocking(move || {
        scan_applications_in(
            &app_dirs,
            &icon_dirs,
            &flatpak_exports,
            &desktops,
            locale.as_deref(),
            &|name| which::which(name).ok(),
        )
    })
    .await?;
    Ok(DesktopAppsHostState::Ready(apps))
}

#[cfg(test)]
mod tests;

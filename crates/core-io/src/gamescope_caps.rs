//! Gamescope CLI capability parsing (`--help` / `--version`) and custom binary
//! path validation shared across runtime, services, and UI crates.

use std::path::{Path, PathBuf};

/// Minimum and maximum display refresh rate (Hz) accepted for Gamescope `-r`.
pub const MIN_GAMESCOPE_REFRESH_HZ: u32 = 24;
pub const MAX_GAMESCOPE_REFRESH_HZ: u32 = 500;

/// Parsed capabilities from `gamescope --help` output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GamescopeHelpCaps {
    /// Gamescope 3.12+ CLI (`-F, --filter` / `-S, --scaler` / `--framerate-limit`).
    pub new_cli: bool,
    /// Supports Snapdragon Game Super Resolution (`-F sgsr`, shipped by Anatase Gamescope).
    pub supports_sgsr: bool,
    /// Supports `--hide-cursor-delay`.
    pub supports_hide_cursor_delay: bool,
    /// Reports Anatase-specific flags or filters in `--help`.
    pub is_anatase: bool,
}

impl Default for GamescopeHelpCaps {
    fn default() -> Self {
        Self {
            new_cli: true,
            supports_sgsr: false,
            supports_hide_cursor_delay: false,
            is_anatase: false,
        }
    }
}

/// Parse `gamescope --help` stdout/stderr into [`GamescopeHelpCaps`].
pub fn parse_gamescope_help(stdout: &str, stderr: &str) -> GamescopeHelpCaps {
    let new_cli = stdout.contains("-F, --filter") || stderr.contains("-F, --filter");
    let supports_hide_cursor_delay =
        stdout.contains("--hide-cursor-delay") || stderr.contains("--hide-cursor-delay");
    let supports_sgsr = contains_word_ci(stdout, "sgsr") || contains_word_ci(stderr, "sgsr");
    let has_anatase_marker = contains_word_ci(stdout, "anatase")
        || contains_word_ci(stderr, "anatase")
        || stdout.contains("frame-generation")
        || stderr.contains("frame-generation");
    GamescopeHelpCaps {
        new_cli,
        supports_sgsr,
        supports_hide_cursor_delay,
        is_anatase: supports_sgsr || has_anatase_marker,
    }
}

fn contains_word_ci(haystack: &str, needle_lower: &str) -> bool {
    haystack
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .any(|tok| tok.eq_ignore_ascii_case(needle_lower))
}

/// Parse `gamescope --version` stdout/stderr into a normalized version string.
pub fn parse_gamescope_version_output(stdout: &str, stderr: &str) -> Option<String> {
    let combined = match (stdout.trim().is_empty(), stderr.trim().is_empty()) {
        (true, true) => return None,
        (false, true) => stdout.to_owned(),
        (true, false) => stderr.to_owned(),
        (false, false) => format!("{stdout}\n{stderr}"),
    };
    parse_gamescope_version(&combined).map(str::to_owned)
}

pub fn parse_gamescope_version(text: &str) -> Option<&str> {
    let valid = |token: &&str| {
        token.split_once('.').is_some_and(|(major, rest)| {
            major.parse::<u32>().is_ok() && rest.starts_with(|c: char| c.is_ascii_digit())
        })
    };
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once("gamescope version")
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            return rest.split_whitespace().next().filter(valid);
        }
    }
    text.lines().find_map(|line| {
        let short = line
            .trim()
            .strip_prefix("gamescope ")
            .unwrap_or(line.trim());
        short.split_whitespace().next().filter(valid)
    })
}

/// Parse a Gamescope refresh rate string (`24..=500` Hz).
pub(crate) fn parse_refresh_rate(raw: &str) -> Option<u32> {
    let hz = raw.trim().parse::<u32>().ok()?;
    (MIN_GAMESCOPE_REFRESH_HZ..=MAX_GAMESCOPE_REFRESH_HZ)
        .contains(&hz)
        .then_some(hz)
}

/// Check whether a custom Gamescope executable path string is syntactically safe
/// to store in settings or `session.conf` (rejects empty strings, control
/// characters, newlines, NUL bytes, and leading `-`).
pub fn is_safe_gamescope_bin_str(raw: &str) -> bool {
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return false;
    }
    let trimmed = raw.trim();
    !trimmed.is_empty() && trimmed.len() <= 4096 && !trimmed.starts_with('-')
}

/// Expand `~` and validate that `raw` is a safe custom Gamescope path syntax.
pub(crate) fn normalize_custom_gamescope_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if !is_safe_gamescope_bin_str(trimmed) {
        return None;
    }
    Some(irori_core::paths::expand_home(trimmed))
}

/// Check whether `path` points to an existing executable regular file.
pub fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Resolve a custom Gamescope binary path (`custom_path`):
/// - `Ok(None)` when `custom_path` is empty (fall back to auto-discovery).
/// - `Ok(Some(path))` when `custom_path` resolves to an existing executable file
///   (or executable command on `PATH` when no path separator is present).
/// - `Err(bad)` when `custom_path` is non-empty but invalid or missing.
pub fn resolve_custom_gamescope_bin(custom_path: &str) -> Result<Option<PathBuf>, String> {
    let trimmed = custom_path.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let Some(expanded) = normalize_custom_gamescope_path(trimmed) else {
        return Err(trimmed.to_string());
    };
    if trimmed.contains('/') || trimmed.starts_with('~') {
        if is_executable_file(&expanded) {
            return Ok(Some(expanded));
        }
        return Err(trimmed.to_string());
    }
    if let Ok(found) = which::which(trimmed)
        && is_executable_file(&found)
    {
        return Ok(Some(found));
    }
    Err(trimmed.to_string())
}

/// Pure input fields for [`build_gamescope_args`], independent of `irori-settings-schema`.
#[derive(Debug, Clone, Copy, Default)]
pub struct GamescopeArgsInput<'a> {
    pub sets_window: bool,
    pub enable_upscaling: bool,
    pub upscale_method: &'a str,
    pub window_type: &'a str,
    pub game_width: &'a str,
    pub game_height: &'a str,
    pub upscale_width: &'a str,
    pub upscale_height: &'a str,
    pub enable_limiter: bool,
    pub fps_limiter: &'a str,
    pub fps_limiter_no_focus: &'a str,
    pub refresh_rate: Option<u32>,
    pub enable_frame_gen: bool,
    pub enable_force_grab_cursor: bool,
    pub sharpness: &'a str,
    pub prefer_output: &'a str,
    pub enable_adaptive_sync: bool,
    pub enable_hdr: bool,
    pub expose_wayland: bool,
    pub steam_integration: bool,
    pub additional_options: &'a str,
}

/// Build the `gamescope` argument vector ending with `--`, honoring probed
/// [`GamescopeHelpCaps`] (`-F sgsr` fallback on mainline) and decoupled refresh
/// rate (`-r <hz>`) vs game frame cap (`--framerate-limit <fps>`).
pub fn build_gamescope_args(
    gs: &GamescopeArgsInput<'_>,
    show_mangohud: bool,
    caps: GamescopeHelpCaps,
) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let set = |s: &str| !s.trim().is_empty();
    let new_cli = caps.new_cli;
    if gs.sets_window {
        for (flag, value) in [
            ("-w", gs.game_width),
            ("-h", gs.game_height),
            ("-W", gs.upscale_width),
            ("-H", gs.upscale_height),
        ] {
            if set(value) {
                args.push(flag.into());
                args.push(value.trim().into());
            }
        }
        if gs.enable_upscaling {
            match (gs.upscale_method, new_cli) {
                ("fsr", true) => args.extend(["-F".into(), "fsr".into()]),
                ("fsr", false) => args.push("-U".into()),
                ("nis", true) => args.extend(["-F".into(), "nis".into()]),
                ("nis", false) => args.push("-Y".into()),
                ("sgsr", true) if caps.supports_sgsr => args.extend(["-F".into(), "sgsr".into()]),
                ("sgsr", true) => args.extend(["-F".into(), "fsr".into()]),
                ("sgsr", false) => args.push("-U".into()),
                ("integer", true) => args.extend(["-S".into(), "integer".into()]),
                ("integer", false) => args.push("-i".into()),
                ("stretch", true) => args.extend(["-S".into(), "stretch".into()]),
                _ => {}
            }
        }
        match gs.window_type {
            "fullscreen" => args.push("-f".into()),
            "borderless" => args.push("-b".into()),
            _ => {}
        }
    }
    let extra = irori_core::cmd_spec::split_args(gs.additional_options);
    let has_extra_r = extra
        .iter()
        .any(|a| a == "-r" || a == "--nested-refresh" || a.starts_with("--nested-refresh="));
    let has_extra_limit = extra
        .iter()
        .any(|a| a == "--framerate-limit" || a.starts_with("--framerate-limit="));
    if let Some(hz) = gs.refresh_rate
        && !has_extra_r
    {
        args.push("-r".into());
        args.push(hz.to_string());
    }
    if gs.enable_limiter {
        if set(gs.fps_limiter) {
            let cap = gs.fps_limiter.trim();
            if gs.refresh_rate.is_none() && !gs.enable_frame_gen && !has_extra_r {
                args.push("-r".into());
                args.push(cap.into());
            }
            if new_cli && !has_extra_limit {
                args.push("--framerate-limit".into());
                args.push(cap.into());
            }
        }
        if set(gs.fps_limiter_no_focus) {
            args.push("-o".into());
            args.push(gs.fps_limiter_no_focus.trim().into());
        }
    }
    if gs.enable_force_grab_cursor {
        args.push("--force-grab-cursor".into());
    }
    if gs.sets_window
        && gs.enable_upscaling
        && matches!(gs.upscale_method, "fsr" | "nis" | "sgsr")
        && let Ok(sharp) = gs.sharpness.trim().parse::<u8>()
        && !extra
            .iter()
            .any(|a| a == "--sharpness" || a.starts_with("--sharpness="))
    {
        args.push("--sharpness".into());
        args.push(sharp.min(20).to_string());
    }
    if set(gs.prefer_output)
        && !extra
            .iter()
            .any(|a| a == "-O" || a == "--prefer-output" || a.starts_with("--prefer-output="))
    {
        args.push("--prefer-output".into());
        args.push(gs.prefer_output.trim().into());
    }
    if gs.enable_adaptive_sync && !extra.iter().any(|a| a == "--adaptive-sync") {
        args.push("--adaptive-sync".into());
    }
    if gs.enable_hdr && !extra.iter().any(|a| a == "--hdr-enabled") {
        args.push("--hdr-enabled".into());
    }
    if gs.expose_wayland && !extra.iter().any(|a| a == "--expose-wayland") {
        args.push("--expose-wayland".into());
    }
    if gs.steam_integration && !extra.iter().any(|a| a == "-e" || a == "--steam") {
        args.push("-e".into());
    }
    if show_mangohud {
        args.push("--mangoapp".into());
    }
    args.extend(extra);
    args.push("--".into());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mainline_and_anatase_gamescope_help() {
        let mainline = "usage: gamescope [options...]\n  -F, --filter  upscale filter (linear, nearest, fsr, nis, pixel)\n  --hide-cursor-delay\n";
        let caps = parse_gamescope_help(mainline, "");
        assert!(caps.new_cli);
        assert!(!caps.supports_sgsr);
        assert!(caps.supports_hide_cursor_delay);
        assert!(!caps.is_anatase);

        let anatase = "usage: gamescope [options...]\n  -F, --filter  upscale filter (linear, nearest, fsr, nis, pixel, sgsr)\n";
        let caps = parse_gamescope_help("", anatase);
        assert!(caps.new_cli);
        assert!(caps.supports_sgsr);
        assert!(!caps.supports_hide_cursor_delay);
        assert!(caps.is_anatase);

        let legacy =
            "usage: gamescope [options...]\n  -U  use AMD FidelityFX Super Resolution 1.0\n";
        let caps = parse_gamescope_help(legacy, "");
        assert!(!caps.new_cli);
        assert!(!caps.supports_sgsr);
        assert!(!caps.is_anatase);
    }

    #[test]
    fn parses_versions_and_refresh_rates() {
        assert_eq!(
            parse_gamescope_version_output("gamescope version 3.16.1-anatase\n", ""),
            Some("3.16.1-anatase".into())
        );
        assert_eq!(parse_refresh_rate("60"), Some(60));
        assert_eq!(parse_refresh_rate("24"), Some(24));
        assert_eq!(parse_refresh_rate("500"), Some(500));
        assert_eq!(parse_refresh_rate("23"), None);
        assert_eq!(parse_refresh_rate("501"), None);
        assert_eq!(parse_refresh_rate("abc"), None);
    }

    #[test]
    fn validates_custom_gamescope_bin_paths() {
        assert!(!is_safe_gamescope_bin_str(""));
        assert!(!is_safe_gamescope_bin_str("--evil"));
        assert!(!is_safe_gamescope_bin_str("/usr/bin/gs\nEVIL=1"));
        assert!(!is_safe_gamescope_bin_str("/usr/bin/gs\r"));
        assert!(!is_safe_gamescope_bin_str("/usr/bin/gs\0"));
        assert!(is_safe_gamescope_bin_str("/opt/anatase/bin/gamescope"));

        assert_eq!(resolve_custom_gamescope_bin(""), Ok(None));
        assert!(resolve_custom_gamescope_bin("/nonexistent/anatase-gamescope").is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("gamescope-anatase");
            std::fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
            assert!(resolve_custom_gamescope_bin(bin.to_str().unwrap()).is_err());
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(
                resolve_custom_gamescope_bin(bin.to_str().unwrap()),
                Ok(Some(bin))
            );
        }
    }
}

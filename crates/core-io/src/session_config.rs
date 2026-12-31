//! Atomic reader/writer for `$XDG_CONFIG_HOME/irori/session.conf` (plain
//! `KEY=VALUE` lines read by the dependency-free `irori-session` binary on
//! Linux before starting the Wayland compositor).
//!
//! Currently mirrors `IRORI_SESSION_OUTPUT=<connector>` so changing the target
//! display inside Big Picture persists for `gamescope -O`, `sway`, and
//! `kwin_wayland` sessions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

use crate::json_store;
use irori_core::Paths;

/// Environment variable name stored in `session.conf` for the preferred output.
pub const SESSION_OUTPUT_KEY: &str = "IRORI_SESSION_OUTPUT";

/// Environment variable name stored in `session.conf` for compositor override
/// (`auto`, `gamescope`, `kwin`, `sway`).
pub const SESSION_COMPOSITOR_KEY: &str = "IRORI_SESSION_COMPOSITOR";

/// Environment variable name stored in `session.conf` for a custom Gamescope
/// executable path (for example an `anatase-org/gamescope` build).
pub const GAMESCOPE_BIN_KEY: &str = "IRORI_GAMESCOPE_BIN";

/// Environment variable name stored in `session.conf` for opt-in `gamescope -e`
/// overlay integration mode (`1` when enabled, absent when disabled).
pub const GAMESCOPE_INTEGRATION_KEY: &str = "IRORI_GAMESCOPE_INTEGRATION";

/// Environment variable name stored in `session.conf` for session-level HDR
/// (`1` when enabled, absent when disabled).
pub const GAMESCOPE_HDR_KEY: &str = "IRORI_GAMESCOPE_HDR";

/// Environment variable name stored in `session.conf` for session-level VRR
/// (`1` when enabled, absent when disabled).
pub const GAMESCOPE_VRR_KEY: &str = "IRORI_GAMESCOPE_VRR";

/// Environment variable name stored in `session.conf` for session-level display
/// refresh rate in Hz (`24..=500`).
pub const GAMESCOPE_REFRESH_KEY: &str = "IRORI_GAMESCOPE_REFRESH";

/// Snapshot of Irori-managed keys read from `session.conf`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionConfig {
    /// `""` / `"auto"`, `"gamescope"`, `"kwin"`, or `"sway"`.
    pub compositor: String,
    pub output: Option<String>,
    pub gamescope_bin: String,
    pub gamescope_integration: bool,
    pub gamescope_hdr: bool,
    pub gamescope_vrr: bool,
    pub gamescope_refresh: Option<u32>,
}

/// Default path to `session.conf` inside Irori's config directory.
pub fn session_config_path() -> PathBuf {
    Paths::get().config.join("session.conf")
}

/// Parse plain `KEY=VALUE` lines from `session.conf`, ignoring comments and
/// blank lines.
pub fn parse_session_conf(contents: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for raw in contents.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        let val = v
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .trim()
            .to_string();
        if !val.is_empty() {
            map.insert(key.to_string(), val);
        }
    }
    map
}

/// Format `entries` as deterministic `KEY=VALUE` lines readable by
/// `irori-session`'s `env_d` parser.
pub fn format_session_conf(entries: &BTreeMap<String, String>) -> String {
    let mut out = String::from("# Managed by Irori for irori-session.\n");
    for (k, v) in entries {
        out.push_str(k);
        out.push('=');
        out.push_str(v);
        out.push('\n');
    }
    out
}

/// Validate a connector/output identifier written into `session.conf` so it
/// cannot inject extra lines or shell metacharacters.
pub fn is_valid_output_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

/// Read `IRORI_SESSION_OUTPUT` from `path`, returning `None` if missing.
pub fn read_session_output_from(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_session_conf(&text)
        .remove(SESSION_OUTPUT_KEY)
        .filter(|v| is_valid_output_name(v))
}

/// Atomically set or clear `IRORI_SESSION_OUTPUT` in `path`, preserving all
/// other keys already present in the file.
pub fn write_session_output_to(path: &Path, output: Option<&str>) -> Result<()> {
    let mut entries = std::fs::read_to_string(path)
        .ok()
        .map(|s| parse_session_conf(&s))
        .unwrap_or_default();
    match output.map(str::trim).filter(|s| !s.is_empty()) {
        Some(value) => {
            ensure!(
                is_valid_output_name(value),
                "invalid session display output identifier: '{value}'"
            );
            entries.insert(SESSION_OUTPUT_KEY.to_string(), value.to_string());
        }
        None => {
            entries.remove(SESSION_OUTPUT_KEY);
        }
    }
    let body = format_session_conf(&entries);
    json_store::write_bytes(path, body.as_bytes())
}

/// Atomically update `IRORI_SESSION_OUTPUT` in the active `session.conf`.
pub fn write_session_output(output: Option<&str>) -> Result<()> {
    write_session_output_to(&session_config_path(), output)
}

/// Parse a boolean flag stored in `session.conf` (`1`, `true`, `yes`, `on`).
pub fn parse_bool_flag(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Read `IRORI_GAMESCOPE_INTEGRATION` from `path` (default `false`, opt-in).
pub fn read_gamescope_integration_from(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    parse_session_conf(&text)
        .get(GAMESCOPE_INTEGRATION_KEY)
        .is_some_and(|v| parse_bool_flag(v))
}

/// Read `IRORI_GAMESCOPE_INTEGRATION` from the active `session.conf`.
pub fn read_gamescope_integration() -> bool {
    read_gamescope_integration_from(&session_config_path())
}

/// Atomically set or clear `IRORI_GAMESCOPE_INTEGRATION=1` in `path`,
/// preserving `IRORI_SESSION_OUTPUT` and all other keys already present.
pub fn write_gamescope_integration_to(path: &Path, enabled: bool) -> Result<()> {
    let mut entries = std::fs::read_to_string(path)
        .ok()
        .map(|s| parse_session_conf(&s))
        .unwrap_or_default();
    if enabled {
        entries.insert(GAMESCOPE_INTEGRATION_KEY.to_string(), "1".to_string());
    } else {
        entries.remove(GAMESCOPE_INTEGRATION_KEY);
    }
    let body = format_session_conf(&entries);
    json_store::write_bytes(path, body.as_bytes())
}

/// Atomically update `IRORI_GAMESCOPE_INTEGRATION` in the active `session.conf`.
pub fn write_gamescope_integration(enabled: bool) -> Result<()> {
    write_gamescope_integration_to(&session_config_path(), enabled)
}

/// Validate a session compositor value (`auto`, `gamescope`, `kwin`, `sway`).
pub(crate) fn normalize_session_compositor(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Some(""),
        "gamescope" => Some("gamescope"),
        "kwin" | "kwin_wayland" | "kde" => Some("kwin"),
        "sway" => Some("sway"),
        _ => None,
    }
}

fn mutate_session_conf(
    path: &Path,
    mutate: impl FnOnce(&mut BTreeMap<String, String>) -> Result<()>,
) -> Result<()> {
    let mut entries = std::fs::read_to_string(path)
        .ok()
        .map(|s| parse_session_conf(&s))
        .unwrap_or_default();
    mutate(&mut entries)?;
    let body = format_session_conf(&entries);
    json_store::write_bytes(path, body.as_bytes())
}

/// Read all Irori-managed session keys from `path`.
pub(crate) fn read_session_config_from(path: &Path) -> SessionConfig {
    let Ok(text) = std::fs::read_to_string(path) else {
        return SessionConfig::default();
    };
    let entries = parse_session_conf(&text);
    SessionConfig {
        compositor: entries
            .get(SESSION_COMPOSITOR_KEY)
            .and_then(|v| normalize_session_compositor(v))
            .unwrap_or_default()
            .to_string(),
        output: entries
            .get(SESSION_OUTPUT_KEY)
            .filter(|v| is_valid_output_name(v))
            .cloned(),
        gamescope_bin: entries
            .get(GAMESCOPE_BIN_KEY)
            .filter(|v| crate::gamescope_caps::is_safe_gamescope_bin_str(v))
            .cloned()
            .unwrap_or_default(),
        gamescope_integration: entries
            .get(GAMESCOPE_INTEGRATION_KEY)
            .is_some_and(|v| parse_bool_flag(v)),
        gamescope_hdr: entries
            .get(GAMESCOPE_HDR_KEY)
            .is_some_and(|v| parse_bool_flag(v)),
        gamescope_vrr: entries
            .get(GAMESCOPE_VRR_KEY)
            .is_some_and(|v| parse_bool_flag(v)),
        gamescope_refresh: entries
            .get(GAMESCOPE_REFRESH_KEY)
            .and_then(|v| crate::gamescope_caps::parse_refresh_rate(v)),
    }
}

/// Read all Irori-managed session keys from the active `session.conf`.
pub fn read_session_config() -> SessionConfig {
    read_session_config_from(&session_config_path())
}

/// Atomically set or clear `IRORI_SESSION_COMPOSITOR` in `path`.
pub(crate) fn write_session_compositor_to(path: &Path, compositor: &str) -> Result<()> {
    let Some(norm) = normalize_session_compositor(compositor) else {
        anyhow::bail!("invalid session compositor: '{compositor}'");
    };
    mutate_session_conf(path, |entries| {
        if norm.is_empty() {
            entries.remove(SESSION_COMPOSITOR_KEY);
        } else {
            entries.insert(SESSION_COMPOSITOR_KEY.to_string(), norm.to_string());
        }
        Ok(())
    })
}

/// Atomically update `IRORI_SESSION_COMPOSITOR` in the active `session.conf`.
pub fn write_session_compositor(compositor: &str) -> Result<()> {
    write_session_compositor_to(&session_config_path(), compositor)
}

/// Atomically set or clear `IRORI_GAMESCOPE_BIN` in `path`, validating against
/// newlines, NUL bytes, control chars, and leading `-`.
pub(crate) fn write_gamescope_bin_to(path: &Path, bin: Option<&str>) -> Result<()> {
    mutate_session_conf(path, |entries| {
        match bin {
            Some(raw) if !raw.is_empty() && raw.bytes().any(|b| b < 0x20 || b == 0x7f) => {
                anyhow::bail!("invalid IRORI_GAMESCOPE_BIN path");
            }
            Some(raw) if !raw.trim().is_empty() => {
                let value = raw.trim();
                ensure!(
                    crate::gamescope_caps::is_safe_gamescope_bin_str(value),
                    "invalid IRORI_GAMESCOPE_BIN path"
                );
                entries.insert(GAMESCOPE_BIN_KEY.to_string(), value.to_string());
            }
            _ => {
                entries.remove(GAMESCOPE_BIN_KEY);
            }
        }
        Ok(())
    })
}

/// Atomically update `IRORI_GAMESCOPE_BIN` in the active `session.conf`.
pub fn write_gamescope_bin(bin: Option<&str>) -> Result<()> {
    write_gamescope_bin_to(&session_config_path(), bin)
}

/// Atomically set or clear `IRORI_GAMESCOPE_HDR=1` in `path`.
pub(crate) fn write_gamescope_hdr_to(path: &Path, enabled: bool) -> Result<()> {
    mutate_session_conf(path, |entries| {
        if enabled {
            entries.insert(GAMESCOPE_HDR_KEY.to_string(), "1".to_string());
        } else {
            entries.remove(GAMESCOPE_HDR_KEY);
        }
        Ok(())
    })
}

/// Atomically update `IRORI_GAMESCOPE_HDR` in the active `session.conf`.
pub fn write_gamescope_hdr(enabled: bool) -> Result<()> {
    write_gamescope_hdr_to(&session_config_path(), enabled)
}

/// Atomically set or clear `IRORI_GAMESCOPE_VRR=1` in `path`.
pub(crate) fn write_gamescope_vrr_to(path: &Path, enabled: bool) -> Result<()> {
    mutate_session_conf(path, |entries| {
        if enabled {
            entries.insert(GAMESCOPE_VRR_KEY.to_string(), "1".to_string());
        } else {
            entries.remove(GAMESCOPE_VRR_KEY);
        }
        Ok(())
    })
}

/// Atomically update `IRORI_GAMESCOPE_VRR` in the active `session.conf`.
pub fn write_gamescope_vrr(enabled: bool) -> Result<()> {
    write_gamescope_vrr_to(&session_config_path(), enabled)
}

/// Atomically set or clear `IRORI_GAMESCOPE_REFRESH` (`24..=500`) in `path`.
pub(crate) fn write_gamescope_refresh_to(path: &Path, hz: Option<u32>) -> Result<()> {
    mutate_session_conf(path, |entries| {
        match hz {
            Some(v) => {
                ensure!(
                    (crate::gamescope_caps::MIN_GAMESCOPE_REFRESH_HZ
                        ..=crate::gamescope_caps::MAX_GAMESCOPE_REFRESH_HZ)
                        .contains(&v),
                    "invalid IRORI_GAMESCOPE_REFRESH value: {v} (expected 24..=500)"
                );
                entries.insert(GAMESCOPE_REFRESH_KEY.to_string(), v.to_string());
            }
            None => {
                entries.remove(GAMESCOPE_REFRESH_KEY);
            }
        }
        Ok(())
    })
}

/// Atomically update `IRORI_GAMESCOPE_REFRESH` in the active `session.conf`.
pub fn write_gamescope_refresh(hz: Option<u32>) -> Result<()> {
    write_gamescope_refresh_to(&session_config_path(), hz)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_reads_preserves_other_keys_and_clears_session_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.conf");
        std::fs::write(&path, "# user comment\nIRORI_POWER_BUTTON=suspend\n").unwrap();

        write_session_output_to(&path, Some("DP-1")).unwrap();
        assert_eq!(read_session_output_from(&path).as_deref(), Some("DP-1"));
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("IRORI_POWER_BUTTON=suspend"));
        assert!(raw.contains("IRORI_SESSION_OUTPUT=DP-1"));

        // Clearing removes only IRORI_SESSION_OUTPUT.
        write_session_output_to(&path, None).unwrap();
        assert_eq!(read_session_output_from(&path), None);
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("IRORI_POWER_BUTTON=suspend"));
        assert!(!raw.contains("IRORI_SESSION_OUTPUT"));
    }

    #[test]
    fn rejects_invalid_output_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.conf");
        assert!(write_session_output_to(&path, Some("DP-1\nEVIL=1")).is_err());
        assert!(write_session_output_to(&path, Some("DP 1")).is_err());
        assert!(is_valid_output_name("HDMI-A-1"));
        assert!(is_valid_output_name("DP-2"));
    }

    #[test]
    fn gamescope_integration_round_trip_preserves_session_output_and_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.conf");
        assert!(!read_gamescope_integration_from(&path));

        write_session_output_to(&path, Some("HDMI-A-1")).unwrap();
        write_gamescope_integration_to(&path, true).unwrap();
        assert!(read_gamescope_integration_from(&path));
        assert_eq!(read_session_output_from(&path).as_deref(), Some("HDMI-A-1"));
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("IRORI_GAMESCOPE_INTEGRATION=1"));
        assert!(raw.contains("IRORI_SESSION_OUTPUT=HDMI-A-1"));

        write_gamescope_integration_to(&path, false).unwrap();
        assert!(!read_gamescope_integration_from(&path));
        assert_eq!(read_session_output_from(&path).as_deref(), Some("HDMI-A-1"));
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("IRORI_GAMESCOPE_INTEGRATION"));
    }

    #[test]
    fn handheld_session_config_keys_round_trip_and_validate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.conf");
        std::fs::write(&path, "IRORI_POWER_BUTTON=suspend\n").unwrap();

        write_session_compositor_to(&path, "gamescope").unwrap();
        write_gamescope_bin_to(&path, Some("/opt/anatase/bin/gamescope")).unwrap();
        write_gamescope_hdr_to(&path, true).unwrap();
        write_gamescope_vrr_to(&path, true).unwrap();
        write_gamescope_refresh_to(&path, Some(90)).unwrap();

        let cfg = read_session_config_from(&path);
        assert_eq!(cfg.compositor, "gamescope");
        assert_eq!(cfg.gamescope_bin, "/opt/anatase/bin/gamescope");
        assert!(cfg.gamescope_hdr);
        assert!(cfg.gamescope_vrr);
        assert_eq!(cfg.gamescope_refresh, Some(90));

        // Reject unsafe binary paths, bad compositors, and out-of-range refresh.
        assert!(write_gamescope_bin_to(&path, Some("/bin/gs\nEVIL=1")).is_err());
        assert!(write_gamescope_bin_to(&path, Some("/bin/gs\r")).is_err());
        assert!(write_gamescope_bin_to(&path, Some("/bin/gs\0")).is_err());
        assert!(write_gamescope_bin_to(&path, Some("-flag")).is_err());
        assert!(write_session_compositor_to(&path, "labwc").is_err());
        assert!(write_gamescope_refresh_to(&path, Some(10)).is_err());
        assert!(write_gamescope_refresh_to(&path, Some(600)).is_err());

        // Clear fields while preserving unrelated keys.
        write_session_compositor_to(&path, "auto").unwrap();
        write_gamescope_bin_to(&path, None).unwrap();
        write_gamescope_hdr_to(&path, false).unwrap();
        write_gamescope_vrr_to(&path, false).unwrap();
        write_gamescope_refresh_to(&path, None).unwrap();
        let cfg = read_session_config_from(&path);
        assert_eq!(cfg, SessionConfig::default());
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("IRORI_POWER_BUTTON=suspend"));
    }
}

//! Windows RTSS (RivaTuner Statistics Server) domain types and version helpers.
//!
//! Syncable user preferences live in [`RtssSettings`] (stored under
//! `AppSettings.hud.rtss`), while machine-local installation metadata and
//! crash-recovery session markers live outside `settings.json` in
//! `<data>/state/rtss-install.json` and `<data>/state/rtss-session.json` so
//! cross-device cloud sync never churns on per-PC paths or versions.

use serde::{Deserialize, Serialize};

/// Where Irori locates `RTSS.exe` on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RtssSource {
    /// Irori-managed portable installation under `<data>/tools/rtss/` (zero UAC,
    /// automatic SHA-256 verified updates).
    #[default]
    Managed,
    /// Existing system installation (for example under `Program Files (x86)` or
    /// a user-specified directory).
    System,
}

/// RTSS frame-rate limiter synchronization mode (`[Framerate] SyncLimiter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RtssFramePacing {
    /// Asynchronous (`0`, RTSS default): balanced pacing and latency.
    #[default]
    Async,
    /// Front edge sync (`1`): flattest frametime graph, slightly higher latency.
    FrontEdge,
    /// Back edge sync (`2`): lower latency and faster recovery after stutters.
    BackEdge,
    /// NVIDIA Reflex limiter (`3`): lowest latency (NVIDIA GPUs only).
    Reflex,
}

impl RtssFramePacing {
    /// Numeric value expected by RTSS `[Framerate] SyncLimiter` and `RTSSHooks64`.
    pub const fn as_rtss_value(self) -> u32 {
        match self {
            Self::Async => 0,
            Self::FrontEdge => 1,
            Self::BackEdge => 2,
            Self::Reflex => 3,
        }
    }

    /// Step through available modes (hiding `Reflex` on non-NVIDIA GPUs unless already active).
    pub fn step(self, delta: isize, has_nvidia: bool) -> Self {
        let all: &[Self] = if has_nvidia || self == Self::Reflex {
            &[Self::Async, Self::FrontEdge, Self::BackEdge, Self::Reflex]
        } else {
            &[Self::Async, Self::FrontEdge, Self::BackEdge]
        };
        let ix = all.iter().position(|&m| m == self).unwrap_or(0) as isize;
        let len = all.len() as isize;
        all[(ix + delta).rem_euclid(len) as usize]
    }
}

/// Effective RTSS frame-limiter pacing and wait-precision options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RtssLimiterOptions {
    pub pacing: RtssFramePacing,
    /// When `true`, writes `PassiveWait=0` (busy-wait) for tighter frametimes.
    /// When `false` (default), writes `PassiveWait=1` to save CPU/power.
    pub max_precision: bool,
}

impl RtssLimiterOptions {
    pub const fn passive_wait_value(self) -> u8 {
        if self.max_precision { 0 } else { 1 }
    }
}

/// RTSS application hook detection level (`[Hooking] DetectionLevel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RtssDetectionLevel {
    /// Low (`1`, RTSS default): best anti-cheat compatibility.
    #[default]
    Low,
    /// Medium (`2`).
    Medium,
    /// High (`3`): fallback when a specific game does not hook on Low.
    High,
}

impl RtssDetectionLevel {
    /// Numeric value expected by RTSS profile `DetectionLevel`.
    pub const fn as_rtss_value(self) -> u8 {
        match self {
            Self::Low => 1,
            Self::Medium => 2,
            Self::High => 3,
        }
    }
}

const fn default_true() -> bool {
    true
}

/// Syncable RTSS preferences stored inside [`crate::GlobalHudSettings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RtssSettings {
    pub source: RtssSource,
    pub detection_level: RtssDetectionLevel,
    pub stealth_mode: bool,
    #[serde(default = "default_true")]
    pub auto_update: bool,
}

impl Default for RtssSettings {
    fn default() -> Self {
        Self {
            source: RtssSource::Managed,
            detection_level: RtssDetectionLevel::Low,
            stealth_mode: false,
            auto_update: true,
        }
    }
}

/// Machine-local RTSS installation state persisted in `<data>/state/rtss-install.json`.
/// Kept outside `settings.json` so cloud sync between PCs never conflicts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RtssLocalState {
    /// Installed version of Irori's managed RTSS copy (e.g. `"7.3.7"`).
    pub installed_version: String,
    /// Unix timestamp (seconds) of the last automatic update check.
    pub last_update_check_unix: u64,
    /// Latest version seen in the official WinGet manifest (e.g. `"7.3.8"`).
    pub last_known_latest_version: String,
    /// Optional custom path when [`RtssSource::System`] is selected.
    pub system_path: String,
}

/// Crash-recovery marker persisted in `<data>/state/rtss-session.json` while
/// Irori owns a running managed `RTSS.exe` process.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RtssSessionMarker {
    pub pid: u32,
    /// Windows `FILETIME` creation timestamp (100-ns intervals since 1601) used to
    /// guard against PID reuse after a crash or reboot.
    pub process_creation_time_100ns: u64,
    pub owned_by_irori: bool,
    pub managed_dir: String,
}

/// Parse a dotted numeric RTSS version such as `"7.3.7"` or `"7.3.7.28314"` into
/// comparable numeric components. Rejects prerelease tags or non-numeric segments.
pub fn parse_rtss_version(raw: &str) -> Option<Vec<u32>> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for seg in trimmed.split('.') {
        if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts.push(seg.parse::<u32>().ok()?);
    }
    (!parts.is_empty()).then_some(parts)
}

/// Return `true` when `candidate` is strictly newer than `current`.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let Some(cur) = parse_rtss_version(current) else {
        return parse_rtss_version(candidate).is_some();
    };
    let Some(cand) = parse_rtss_version(candidate) else {
        return false;
    };
    let max_len = cur.len().max(cand.len());
    for i in 0..max_len {
        let a = cur.get(i).copied().unwrap_or(0);
        let b = cand.get(i).copied().unwrap_or(0);
        if b != a {
            return b > a;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares_rtss_versions() {
        assert_eq!(parse_rtss_version("7.3.7"), Some(vec![7, 3, 7]));
        assert_eq!(
            parse_rtss_version("v7.3.7.28314"),
            Some(vec![7, 3, 7, 28314])
        );
        assert_eq!(parse_rtss_version("7.3.7-beta1"), None);
        assert_eq!(parse_rtss_version(""), None);

        assert!(is_newer_version("7.3.6", "7.3.7"));
        assert!(is_newer_version("7.3.7", "7.3.10"));
        assert!(is_newer_version("7.3.7", "7.4"));
        assert!(!is_newer_version("7.3.7", "7.3.7"));
        assert!(!is_newer_version("7.3.7", "7.3.6"));
        assert!(!is_newer_version("7.3.7", "7.3.7.0"));
        assert!(is_newer_version("", "7.3.7"));
        assert!(!is_newer_version("7.3.7", "7.3.8-beta"));
    }

    #[test]
    fn rtss_settings_round_trip_and_defaults() {
        let def: RtssSettings = serde_json::from_str("{}").expect("default json");
        assert_eq!(def.source, RtssSource::Managed);
        assert_eq!(def.detection_level, RtssDetectionLevel::Low);
        assert!(!def.stealth_mode);
        assert!(def.auto_update);
        assert_eq!(RtssDetectionLevel::Low.as_rtss_value(), 1);
        assert_eq!(RtssDetectionLevel::Medium.as_rtss_value(), 2);
        assert_eq!(RtssDetectionLevel::High.as_rtss_value(), 3);
        assert_eq!(RtssFramePacing::Async.as_rtss_value(), 0);
        assert_eq!(RtssFramePacing::FrontEdge.as_rtss_value(), 1);
        assert_eq!(RtssFramePacing::BackEdge.as_rtss_value(), 2);
        assert_eq!(RtssFramePacing::Reflex.as_rtss_value(), 3);
        assert_eq!(
            RtssFramePacing::BackEdge.step(1, false),
            RtssFramePacing::Async
        );
        assert_eq!(
            RtssFramePacing::BackEdge.step(1, true),
            RtssFramePacing::Reflex
        );
        assert_eq!(RtssLimiterOptions::default().passive_wait_value(), 1);
        assert_eq!(
            RtssLimiterOptions {
                pacing: RtssFramePacing::BackEdge,
                max_precision: true,
            }
            .passive_wait_value(),
            0
        );

        let custom = RtssSettings {
            source: RtssSource::System,
            detection_level: RtssDetectionLevel::Medium,
            stealth_mode: true,
            auto_update: false,
        };
        let encoded = serde_json::to_string(&custom).expect("encode");
        let decoded: RtssSettings = serde_json::from_str(&encoded).expect("decode");
        assert_eq!(decoded, custom);
    }
}

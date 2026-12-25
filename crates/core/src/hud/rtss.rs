//! Windows RTSS (RivaTuner Statistics Server) domain types.
//!
//! Irori connects exclusively to an external, user-managed RTSS installation
//! via `RTSSSharedMemoryV2`. Syncable preferences live in [`RtssSettings`]
//! (stored under `AppSettings.hud.rtss`), while machine-local external path
//! overrides live outside `settings.json` in `<data>/state/rtss-install.json`
//! so cross-device cloud sync never churns on per-PC paths.

use serde::{Deserialize, Serialize};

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
    /// Numeric value expected by RTSS `[Framerate] SyncLimiter`.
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
    /// When `true`, requests `PassiveWait=0` (busy-wait).
    /// When `false` (default), requests `PassiveWait=1` to save CPU/power.
    pub max_precision: bool,
}

impl RtssLimiterOptions {
    pub const fn passive_wait_value(self) -> u8 {
        if self.max_precision { 0 } else { 1 }
    }
}

/// Syncable RTSS preferences stored inside [`crate::GlobalHudSettings`].
///
/// Legacy managed-RTSS fields (`source`, `detectionLevel`, `stealthMode`,
/// `autoUpdate`) are intentionally accepted and ignored on deserialization so
/// existing `settings.json` files continue to load without errors.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RtssSettings {}

/// Machine-local external RTSS state persisted in `<data>/state/rtss-install.json`.
/// Kept outside `settings.json` so cloud sync between PCs never conflicts.
///
/// Legacy managed-RTSS fields (`installedVersion`, `lastUpdateCheckUnix`,
/// `lastKnownLatestVersion`) are ignored on deserialization.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RtssLocalState {
    /// Optional user-specified path to an external RTSS installation directory
    /// (must never point inside Irori's own data directory).
    pub system_path: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_rtss_settings_json_deserializes_cleanly() {
        let legacy = r#"{
            "source": "managed",
            "detectionLevel": "high",
            "stealthMode": true,
            "autoUpdate": false
        }"#;
        let decoded: RtssSettings =
            serde_json::from_str(legacy).expect("legacy RtssSettings must deserialize");
        assert_eq!(decoded, RtssSettings::default());

        let legacy_system = r#"{
            "source": "system",
            "detectionLevel": "low",
            "stealthMode": false,
            "autoUpdate": true
        }"#;
        let decoded_sys: RtssSettings =
            serde_json::from_str(legacy_system).expect("legacy system RtssSettings");
        assert_eq!(decoded_sys, RtssSettings::default());

        let empty: RtssSettings = serde_json::from_str("{}").expect("empty json");
        assert_eq!(empty, RtssSettings::default());
    }

    #[test]
    fn legacy_rtss_local_state_json_deserializes_and_keeps_system_path() {
        let legacy = r#"{
            "installedVersion": "7.3.7",
            "lastUpdateCheckUnix": 1700000000,
            "lastKnownLatestVersion": "7.3.8",
            "systemPath": "C:\\Program Files (x86)\\RivaTuner Statistics Server"
        }"#;
        let decoded: RtssLocalState =
            serde_json::from_str(legacy).expect("legacy RtssLocalState must deserialize");
        assert_eq!(
            decoded.system_path,
            r"C:\Program Files (x86)\RivaTuner Statistics Server"
        );
    }

    #[test]
    fn rtss_limiter_options_and_frame_pacing_step() {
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
    }
}

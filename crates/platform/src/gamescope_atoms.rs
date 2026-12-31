//! Pure-Rust Gamescope X11 atom client (`x11rb`) for live overlay plane
//! coordination and real-time compositor tuning (FPS limit, scaling filter,
//! sharpness, tearing, HDR/VRR state).
//!
//! Discovers Gamescope's X11 display both inside a standalone `gamescope`
//! session (`in_gamescope_session()`) and when Irori launched a game wrapped
//! in a child `gamescope` process on a desktop session.

use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Gamescope root-window X11 atom names (32-bit `CARDINAL` properties).
pub const ATOM_STEAM_OVERLAY: &str = "STEAM_OVERLAY";
pub const ATOM_GAMESCOPE_EXTERNAL_OVERLAY: &str = "GAMESCOPE_EXTERNAL_OVERLAY";
pub const ATOM_GAMESCOPE_FOCUSED_APP: &str = "GAMESCOPE_FOCUSED_APP";
pub const ATOM_GAMESCOPE_FPS_LIMIT: &str = "GAMESCOPE_FPS_LIMIT";
pub const ATOM_GAMESCOPE_SCALING_FILTER: &str = "GAMESCOPE_SCALING_FILTER";
pub const ATOM_GAMESCOPE_SCALING_SHARPNESS: &str = "GAMESCOPE_SCALING_SHARPNESS";
pub const ATOM_GAMESCOPE_ALLOW_TEARING: &str = "GAMESCOPE_ALLOW_TEARING";
pub const ATOM_GAMESCOPE_HDR_ENABLED: &str = "GAMESCOPE_HDR_ENABLED";
pub const ATOM_GAMESCOPE_VRR_ENABLED: &str = "GAMESCOPE_VRR_ENABLED";
pub const ATOM_GAMESCOPE_DYNAMIC_REFRESH: &str = "GAMESCOPE_DYNAMIC_REFRESH";
pub const ATOM_GAMESCOPE_SHARPNESS: &str = "GAMESCOPE_SHARPNESS";
pub const ATOM_GAMESCOPE_FSR_SHARPNESS: &str = "GAMESCOPE_FSR_SHARPNESS";
pub const ATOM_GAMESCOPE_FRAME_GENERATION_ENABLED: &str = "GAMESCOPE_FRAME_GENERATION_ENABLED";
pub const ATOM_GAMESCOPE_FRAME_GENERATION_FLOW_SCALE: &str =
    "GAMESCOPE_FRAME_GENERATION_FLOW_SCALE";
pub const ATOM_GAMESCOPE_FRAME_GENERATION_FEEDBACK: &str = "GAMESCOPE_FRAME_GENERATION_FEEDBACK";

/// Maximum sharpness value accepted by `GAMESCOPE_SCALING_SHARPNESS` (`0..=20`).
pub const MAX_SHARPNESS: u32 = 20;
/// Valid display refresh range (`24..=500` Hz) for `GAMESCOPE_DYNAMIC_REFRESH` (`0` = default).
pub const MIN_DYNAMIC_REFRESH: u32 = 24;
pub const MAX_DYNAMIC_REFRESH: u32 = 500;
/// Valid Anatase optical-flow scale range (`10..=100`%).
pub const MIN_FLOW_SCALE: u32 = 10;
pub const MAX_FLOW_SCALE: u32 = 100;
pub const DEFAULT_FLOW_SCALE: u32 = 75;

/// Convert a 1..=10 frame-generation quality level to an Anatase flow scale (`10..=100`%).
pub const fn quality_to_flow_scale(quality: u8) -> u32 {
    let clamped = if quality < 1 {
        1
    } else if quality > 10 {
        10
    } else {
        quality
    };
    (clamped as u32) * 10
}

/// Convert an Anatase flow scale (`10..=100`%) to the nearest 1..=10 quality level.
pub const fn flow_scale_to_quality(flow_scale: u32) -> u8 {
    let clamped = if flow_scale < MIN_FLOW_SCALE {
        MIN_FLOW_SCALE
    } else if flow_scale > MAX_FLOW_SCALE {
        MAX_FLOW_SCALE
    } else {
        flow_scale
    };
    let q = (clamped + 5) / 10;
    if q < 1 {
        1
    } else if q > 10 {
        10
    } else {
        q as u8
    }
}

/// Read-only runtime status reported by `GAMESCOPE_FRAME_GENERATION_FEEDBACK`
/// on `anatase-org/gamescope`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamescopeFrameGenFeedback {
    #[default]
    Disabled,
    WarmingUp,
    Active,
    UnsupportedFormat,
    UnsupportedGpu,
    DeadlineMiss,
}

impl GamescopeFrameGenFeedback {
    /// Decode a `GAMESCOPE_FRAME_GENERATION_FEEDBACK` `CARDINAL` property value.
    pub const fn from_atom_value(raw: u32) -> Self {
        match raw {
            1 => Self::WarmingUp,
            2 => Self::Active,
            3 => Self::UnsupportedFormat,
            4 => Self::UnsupportedGpu,
            5 => Self::DeadlineMiss,
            _ => Self::Disabled,
        }
    }
}

/// Live upscaling filter values accepted by `GAMESCOPE_SCALING_FILTER`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamescopeScalingFilter {
    #[default]
    Linear,
    Nearest,
    Fsr,
    Nis,
    Pixel,
    /// Snapdragon Game Super Resolution (`anatase-org/gamescope`, atom value `5`).
    Sgsr,
}

impl GamescopeScalingFilter {
    pub const ALL: [Self; 5] = [
        Self::Linear,
        Self::Nearest,
        Self::Fsr,
        Self::Nis,
        Self::Pixel,
    ];

    pub const ALL_WITH_SGSR: [Self; 6] = [
        Self::Linear,
        Self::Nearest,
        Self::Fsr,
        Self::Nis,
        Self::Pixel,
        Self::Sgsr,
    ];

    /// Numeric `CARDINAL` value defined by gamescope's `GamescopeUpscaleFilter`.
    pub const fn to_atom_value(self) -> u32 {
        match self {
            Self::Linear => 0,
            Self::Nearest => 1,
            Self::Fsr => 2,
            Self::Nis => 3,
            Self::Pixel => 4,
            Self::Sgsr => 5,
        }
    }

    /// Decode a `GAMESCOPE_SCALING_FILTER` `CARDINAL` property value.
    pub const fn from_atom_value(raw: u32) -> Self {
        match raw {
            1 => Self::Nearest,
            2 => Self::Fsr,
            3 => Self::Nis,
            4 => Self::Pixel,
            5 => Self::Sgsr,
            _ => Self::Linear,
        }
    }

    /// Whether sharpness tuning (`GAMESCOPE_SCALING_SHARPNESS`) applies to this filter.
    pub const fn supports_sharpness(self) -> bool {
        matches!(self, Self::Fsr | Self::Nis | Self::Sgsr)
    }

    /// Cycle through [`Self::ALL`] by `delta`.
    pub fn step(self, delta: isize) -> Self {
        self.step_for(delta, false)
    }

    /// Cycle through supported scaling filters, including [`Self::Sgsr`] when
    /// `sgsr_supported` is true.
    pub fn step_for(self, delta: isize, sgsr_supported: bool) -> Self {
        let choices: &[Self] = if sgsr_supported {
            &Self::ALL_WITH_SGSR
        } else {
            &Self::ALL
        };
        let cur = choices.iter().position(|&f| f == self).unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(choices.len() as isize) as usize;
        choices.get(next).copied().unwrap_or(self)
    }

    /// Short display label for the filter.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Nearest => "Nearest",
            Self::Fsr => "FSR",
            Self::Nis => "NIS",
            Self::Pixel => "Pixel",
            Self::Sgsr => "SGSR",
        }
    }
}

/// Snapshot of live Gamescope X11 atoms read from the active Gamescope display.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GamescopeLiveState {
    /// True when a Gamescope X11 root window responded with Gamescope atoms.
    pub available: bool,
    /// X11 `DISPLAY` identifier (for example `":0"` or `":1"`).
    pub display: Option<String>,
    /// Live frame limit (`0` = unlimited).
    pub fps_limit: u32,
    /// Live dynamic display refresh rate (`GAMESCOPE_DYNAMIC_REFRESH`), if exposed.
    pub dynamic_refresh: Option<u32>,
    /// Active upscaling filter (`GAMESCOPE_SCALING_FILTER`).
    pub scaling_filter: GamescopeScalingFilter,
    /// Active upscaling sharpness (`0..=20`, higher = sharper).
    pub scaling_sharpness: u32,
    /// Allow screen tearing (`GAMESCOPE_ALLOW_TEARING`).
    pub allow_tearing: bool,
    /// Reported HDR state when exposed by the compositor.
    pub hdr_enabled: Option<bool>,
    /// Reported VRR state when exposed by the compositor.
    pub vrr_enabled: Option<bool>,
    /// Focused Gamescope AppID (`GAMESCOPE_FOCUSED_APP`), if present.
    pub focused_app: Option<u32>,
    /// True when `GAMESCOPE_FRAME_GENERATION_FEEDBACK` is already interned by
    /// the compositor (`only_if_exists = true`), indicating `anatase-org/gamescope`.
    pub frame_gen_supported: bool,
    /// True when SGSR (`-F sgsr` / atom value `5`) is supported by this compositor.
    pub sgsr_supported: bool,
    /// Live 2x frame generation enabled state (`GAMESCOPE_FRAME_GENERATION_ENABLED`).
    pub frame_gen_enabled: bool,
    /// Live optical-flow scale (`10..=100`%, `GAMESCOPE_FRAME_GENERATION_FLOW_SCALE`).
    pub frame_gen_flow_scale: Option<u32>,
    /// Read-only status from `GAMESCOPE_FRAME_GENERATION_FEEDBACK`.
    pub frame_gen_feedback: Option<GamescopeFrameGenFeedback>,
}

/// Partial live update written atomically to Gamescope's X11 root window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GamescopeLiveUpdate {
    pub fps_limit: Option<u32>,
    pub dynamic_refresh: Option<u32>,
    pub scaling_filter: Option<GamescopeScalingFilter>,
    pub scaling_sharpness: Option<u32>,
    pub allow_tearing: Option<bool>,
    pub hdr_enabled: Option<bool>,
    pub vrr_enabled: Option<bool>,
    pub frame_gen_enabled: Option<bool>,
    pub frame_gen_flow_scale: Option<u32>,
}

impl GamescopeLiveUpdate {
    /// Clamp numeric values to valid Gamescope ranges before writing X11 atoms.
    pub fn normalized(mut self) -> Self {
        if let Some(sharpness) = self.scaling_sharpness {
            self.scaling_sharpness = Some(sharpness.min(MAX_SHARPNESS));
        }
        if let Some(fps) = self.fps_limit {
            self.fps_limit = Some(fps.min(1000));
        }
        if let Some(hz) = self.dynamic_refresh {
            self.dynamic_refresh = Some(if hz == 0 {
                0
            } else {
                hz.clamp(MIN_DYNAMIC_REFRESH, MAX_DYNAMIC_REFRESH)
            });
        }
        if let Some(scale) = self.frame_gen_flow_scale {
            self.frame_gen_flow_scale = Some(scale.clamp(MIN_FLOW_SCALE, MAX_FLOW_SCALE));
        }
        self
    }

    /// Encode this update as `(atom_name, u32_cardinal)` pairs ready for `ChangeProperty`.
    pub fn into_atom_writes(self) -> Vec<(&'static str, u32)> {
        self.into_atom_writes_for(true)
    }

    /// Encode this update while gating Anatase-only atoms (`frame_gen_*`, `Sgsr`)
    /// strictly on `anatase_supported` so mainline Gamescope servers are never
    /// polluted with unknown atoms.
    pub fn into_atom_writes_for(self, anatase_supported: bool) -> Vec<(&'static str, u32)> {
        let u = self.normalized();
        let mut writes = Vec::new();
        if let Some(fps) = u.fps_limit {
            writes.push((ATOM_GAMESCOPE_FPS_LIMIT, fps));
        }
        if let Some(hz) = u.dynamic_refresh {
            writes.push((ATOM_GAMESCOPE_DYNAMIC_REFRESH, hz));
        }
        if let Some(filter) = u.scaling_filter {
            let effective = if filter == GamescopeScalingFilter::Sgsr && !anatase_supported {
                GamescopeScalingFilter::Fsr
            } else {
                filter
            };
            writes.push((ATOM_GAMESCOPE_SCALING_FILTER, effective.to_atom_value()));
        }
        if let Some(sharpness) = u.scaling_sharpness {
            writes.push((ATOM_GAMESCOPE_SCALING_SHARPNESS, sharpness));
        }
        if let Some(tearing) = u.allow_tearing {
            writes.push((ATOM_GAMESCOPE_ALLOW_TEARING, u32::from(tearing)));
        }
        if let Some(hdr) = u.hdr_enabled {
            writes.push((ATOM_GAMESCOPE_HDR_ENABLED, u32::from(hdr)));
        }
        if let Some(vrr) = u.vrr_enabled {
            writes.push((ATOM_GAMESCOPE_VRR_ENABLED, u32::from(vrr)));
        }
        if anatase_supported {
            if let Some(fg) = u.frame_gen_enabled {
                writes.push((ATOM_GAMESCOPE_FRAME_GENERATION_ENABLED, u32::from(fg)));
            }
            if let Some(scale) = u.frame_gen_flow_scale {
                writes.push((ATOM_GAMESCOPE_FRAME_GENERATION_FLOW_SCALE, scale));
            }
        }
        writes
    }
}

/// Parse a Linux `/proc/<pid>/environ` NUL-delimited byte slice for an X11
/// `DISPLAY` value and whether Gamescope environment markers are present.
pub fn parse_proc_environ_display(raw: &[u8]) -> Option<(String, bool)> {
    let mut display: Option<String> = None;
    let mut has_gamescope = false;
    for entry in raw.split(|&b| b == 0) {
        let Ok(text) = std::str::from_utf8(entry) else {
            continue;
        };
        if let Some(val) = text.strip_prefix("DISPLAY=") {
            let trimmed = val.trim();
            if is_valid_x11_display(trimmed) {
                display = Some(trimmed.to_owned());
            }
        } else if text.starts_with("GAMESCOPE_WAYLAND_DISPLAY=")
            || text.starts_with("GAMESCOPE_NV12_COLORSPACE=")
            || text.starts_with("STEAM_GAMEPADUI=")
        {
            has_gamescope = true;
        }
    }
    display.map(|d| (d, has_gamescope))
}

/// Validate a local X11 display identifier (e.g. `":0"`, `":1.0"`).
pub fn is_valid_x11_display(raw: &str) -> bool {
    let Some(rest) = raw.strip_prefix(':') else {
        return false;
    };
    if rest.is_empty() || rest.len() > 16 {
        return false;
    }
    rest.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

/// Decode a single 32-bit `CARDINAL` value from native-endian X11 property bytes.
pub fn decode_cardinal_u32(bytes: &[u8]) -> Option<u32> {
    let chunk: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
    Some(u32::from_ne_bytes(chunk))
}

/// Probe the live Gamescope X11 atoms for the standalone session or for a game
/// running inside a child Gamescope wrapper (`game_pid`).
pub fn probe_live_state(game_pid: Option<u32>) -> GamescopeLiveState {
    platform::probe_live_state(game_pid)
}

/// Apply one or more live Gamescope atom updates and return the refreshed state.
pub fn apply_live_update(
    game_pid: Option<u32>,
    update: GamescopeLiveUpdate,
) -> Result<GamescopeLiveState> {
    platform::apply_live_update(game_pid, update)
}

/// Validate an X11 overlay window ID before writing `STEAM_OVERLAY` /
/// `GAMESCOPE_EXTERNAL_OVERLAY` window properties.
pub fn overlay_plane_target_window(window_id: Option<u32>) -> Option<u32> {
    window_id.filter(|&id| id != 0)
}

/// Signal Gamescope's overlay plane (`STEAM_OVERLAY` / `GAMESCOPE_EXTERNAL_OVERLAY`)
/// on the overlay's own X11 window when opening or closing the interactive
/// overlay drawer under `gamescope -e`.
/// Returns `true` if a Gamescope X11 server accepted the window property update.
pub fn set_overlay_plane(game_pid: Option<u32>, overlay_window: Option<u32>, active: bool) -> bool {
    platform::set_overlay_plane(game_pid, overlay_window, active)
}

#[cfg(target_os = "linux")]
mod platform {
    use std::collections::BTreeSet;
    use std::path::Path;

    use anyhow::{Context as _, Result};
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
    use x11rb::rust_connection::RustConnection;

    use super::{
        ATOM_GAMESCOPE_ALLOW_TEARING, ATOM_GAMESCOPE_DYNAMIC_REFRESH,
        ATOM_GAMESCOPE_EXTERNAL_OVERLAY, ATOM_GAMESCOPE_FOCUSED_APP, ATOM_GAMESCOPE_FPS_LIMIT,
        ATOM_GAMESCOPE_FRAME_GENERATION_ENABLED, ATOM_GAMESCOPE_FRAME_GENERATION_FEEDBACK,
        ATOM_GAMESCOPE_FRAME_GENERATION_FLOW_SCALE, ATOM_GAMESCOPE_FSR_SHARPNESS,
        ATOM_GAMESCOPE_HDR_ENABLED, ATOM_GAMESCOPE_SCALING_FILTER,
        ATOM_GAMESCOPE_SCALING_SHARPNESS, ATOM_GAMESCOPE_SHARPNESS, ATOM_GAMESCOPE_VRR_ENABLED,
        ATOM_STEAM_OVERLAY, GamescopeFrameGenFeedback, GamescopeLiveState, GamescopeLiveUpdate,
        GamescopeScalingFilter, MAX_FLOW_SCALE, MAX_SHARPNESS, MIN_FLOW_SCALE, decode_cardinal_u32,
        is_valid_x11_display, parse_proc_environ_display,
    };

    fn collect_descendant_pids(root_pid: u32, max_depth: usize) -> Vec<u32> {
        let mut visited = BTreeSet::new();
        let mut frontier = vec![root_pid];
        let mut out = Vec::new();
        for _ in 0..=max_depth {
            if frontier.is_empty() {
                break;
            }
            let mut next = Vec::new();
            for pid in frontier {
                if !visited.insert(pid) {
                    continue;
                }
                out.push(pid);
                let task_dir = format!("/proc/{pid}/task");
                let Ok(entries) = std::fs::read_dir(task_dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let children_path = entry.path().join("children");
                    if let Ok(text) = std::fs::read_to_string(children_path) {
                        for tok in text.split_whitespace() {
                            if let Ok(child_pid) = tok.parse::<u32>() {
                                next.push(child_pid);
                            }
                        }
                    }
                }
            }
            frontier = next;
        }
        out
    }

    fn candidate_displays(game_pid: Option<u32>) -> Vec<String> {
        let mut out = Vec::new();
        let mut push_unique = |disp: String| {
            if is_valid_x11_display(&disp) && !out.contains(&disp) {
                out.push(disp);
            }
        };
        let host_display = std::env::var("DISPLAY").ok();
        if irori_core::platform::in_gamescope_session()
            && let Some(ref disp) = host_display
        {
            push_unique(disp.clone());
        }
        if let Some(pid) = game_pid {
            for descendant in collect_descendant_pids(pid, 3) {
                let env_path = Path::new("/proc")
                    .join(descendant.to_string())
                    .join("environ");
                let Ok(raw) = std::fs::read(env_path) else {
                    continue;
                };
                if let Some((disp, has_gs)) = parse_proc_environ_display(&raw)
                    && (has_gs || host_display.as_deref() != Some(disp.as_str()))
                {
                    push_unique(disp);
                }
            }
        }
        out
    }

    fn intern_existing_atom(conn: &RustConnection, name: &str) -> Option<u32> {
        let atom = conn
            .intern_atom(true, name.as_bytes())
            .ok()?
            .reply()
            .ok()?
            .atom;
        (atom != 0).then_some(atom)
    }

    fn intern_or_create_atom(conn: &RustConnection, name: &str) -> Result<u32> {
        let atom = conn
            .intern_atom(false, name.as_bytes())
            .with_context(|| format!("interning X11 atom {name}"))?
            .reply()
            .with_context(|| format!("reading intern reply for {name}"))?
            .atom;
        anyhow::ensure!(atom != 0, "X11 server returned atom 0 for {name}");
        Ok(atom)
    }

    fn read_root_u32(conn: &RustConnection, root: u32, atom_name: &str) -> Option<u32> {
        let atom = intern_existing_atom(conn, atom_name)?;
        let reply = conn
            .get_property(false, root, atom, AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        if reply.format != 32 || reply.value.len() < 4 {
            return None;
        }
        decode_cardinal_u32(&reply.value)
    }

    fn write_root_u32(conn: &RustConnection, root: u32, atom_name: &str, value: u32) -> Result<()> {
        let atom = intern_or_create_atom(conn, atom_name)?;
        let bytes = value.to_ne_bytes();
        conn.change_property(
            PropMode::REPLACE,
            root,
            atom,
            AtomEnum::CARDINAL,
            32,
            1,
            &bytes,
        )
        .with_context(|| format!("writing X11 atom {atom_name}"))?;
        Ok(())
    }

    fn is_gamescope_server(conn: &RustConnection, root: u32) -> bool {
        // Confirm at least one gamescope-specific atom is registered on the server
        // so we never write properties onto a non-gamescope desktop Xwayland root.
        intern_existing_atom(conn, ATOM_GAMESCOPE_FOCUSED_APP).is_some()
            || intern_existing_atom(conn, ATOM_GAMESCOPE_FPS_LIMIT).is_some()
            || intern_existing_atom(conn, ATOM_GAMESCOPE_SCALING_FILTER).is_some()
            || read_root_u32(conn, root, ATOM_GAMESCOPE_FOCUSED_APP).is_some()
    }

    fn connect_gamescope(game_pid: Option<u32>) -> Option<(String, RustConnection, u32)> {
        for display in candidate_displays(game_pid) {
            let Ok((conn, screen_num)) = RustConnection::connect(Some(&display)) else {
                continue;
            };
            let Some(screen) = conn.setup().roots.get(screen_num) else {
                continue;
            };
            let root = screen.root;
            if is_gamescope_server(&conn, root) {
                return Some((display, conn, root));
            }
        }
        None
    }

    fn is_anatase_server(conn: &RustConnection) -> bool {
        // Anatase Gamescope interns `GAMESCOPE_FRAME_GENERATION_FEEDBACK` at
        // startup (`only_if_exists = true`), so probing it detects Anatase
        // cleanly without creating any atoms on mainline Gamescope.
        intern_existing_atom(conn, ATOM_GAMESCOPE_FRAME_GENERATION_FEEDBACK).is_some()
    }

    fn write_existing_root_u32(
        conn: &RustConnection,
        root: u32,
        atom_name: &str,
        value: u32,
    ) -> Result<()> {
        let Some(atom) = intern_existing_atom(conn, atom_name) else {
            return Ok(());
        };
        let bytes = value.to_ne_bytes();
        conn.change_property(
            PropMode::REPLACE,
            root,
            atom,
            AtomEnum::CARDINAL,
            32,
            1,
            &bytes,
        )
        .with_context(|| format!("writing existing X11 atom {atom_name}"))?;
        Ok(())
    }

    fn resolve_sharpness_atom_name(conn: &RustConnection) -> &'static str {
        for name in [
            ATOM_GAMESCOPE_SCALING_SHARPNESS,
            ATOM_GAMESCOPE_SHARPNESS,
            ATOM_GAMESCOPE_FSR_SHARPNESS,
        ] {
            if intern_existing_atom(conn, name).is_some() {
                return name;
            }
        }
        ATOM_GAMESCOPE_SCALING_SHARPNESS
    }

    fn read_state(display: String, conn: &RustConnection, root: u32) -> GamescopeLiveState {
        let fps_limit = read_root_u32(conn, root, ATOM_GAMESCOPE_FPS_LIMIT).unwrap_or(0);
        let dynamic_refresh = read_root_u32(conn, root, ATOM_GAMESCOPE_DYNAMIC_REFRESH);
        let scaling_filter = read_root_u32(conn, root, ATOM_GAMESCOPE_SCALING_FILTER)
            .map(GamescopeScalingFilter::from_atom_value)
            .unwrap_or_default();
        let scaling_sharpness = read_root_u32(conn, root, ATOM_GAMESCOPE_SCALING_SHARPNESS)
            .or_else(|| read_root_u32(conn, root, ATOM_GAMESCOPE_SHARPNESS))
            .or_else(|| read_root_u32(conn, root, ATOM_GAMESCOPE_FSR_SHARPNESS))
            .unwrap_or(0)
            .min(MAX_SHARPNESS);
        let allow_tearing =
            read_root_u32(conn, root, ATOM_GAMESCOPE_ALLOW_TEARING).is_some_and(|v| v != 0);
        let hdr_enabled = read_root_u32(conn, root, ATOM_GAMESCOPE_HDR_ENABLED).map(|v| v != 0);
        let vrr_enabled = read_root_u32(conn, root, ATOM_GAMESCOPE_VRR_ENABLED).map(|v| v != 0);
        let focused_app = read_root_u32(conn, root, ATOM_GAMESCOPE_FOCUSED_APP);
        let frame_gen_supported = is_anatase_server(conn);
        let sgsr_supported = frame_gen_supported || scaling_filter == GamescopeScalingFilter::Sgsr;
        let (frame_gen_enabled, frame_gen_flow_scale, frame_gen_feedback) = if frame_gen_supported {
            let enabled = read_root_u32(conn, root, ATOM_GAMESCOPE_FRAME_GENERATION_ENABLED)
                .is_some_and(|v| v != 0);
            let flow = read_root_u32(conn, root, ATOM_GAMESCOPE_FRAME_GENERATION_FLOW_SCALE)
                .map(|v| v.clamp(MIN_FLOW_SCALE, MAX_FLOW_SCALE));
            let feedback = read_root_u32(conn, root, ATOM_GAMESCOPE_FRAME_GENERATION_FEEDBACK)
                .map(GamescopeFrameGenFeedback::from_atom_value);
            (enabled, flow, feedback)
        } else {
            (false, None, None)
        };
        GamescopeLiveState {
            available: true,
            display: Some(display),
            fps_limit,
            dynamic_refresh,
            scaling_filter,
            scaling_sharpness,
            allow_tearing,
            hdr_enabled,
            vrr_enabled,
            focused_app,
            frame_gen_supported,
            sgsr_supported,
            frame_gen_enabled,
            frame_gen_flow_scale,
            frame_gen_feedback,
        }
    }

    pub(super) fn probe_live_state(game_pid: Option<u32>) -> GamescopeLiveState {
        let Some((display, conn, root)) = connect_gamescope(game_pid) else {
            return GamescopeLiveState::default();
        };
        read_state(display, &conn, root)
    }

    pub(super) fn apply_live_update(
        game_pid: Option<u32>,
        update: GamescopeLiveUpdate,
    ) -> Result<GamescopeLiveState> {
        let (display, conn, root) = connect_gamescope(game_pid)
            .context("No active Gamescope X11 display found for live controls")?;
        let anatase = is_anatase_server(&conn);
        let sharpness_atom = resolve_sharpness_atom_name(&conn);
        for (atom_name, value) in update.into_atom_writes_for(anatase) {
            if matches!(
                atom_name,
                ATOM_GAMESCOPE_FRAME_GENERATION_ENABLED
                    | ATOM_GAMESCOPE_FRAME_GENERATION_FLOW_SCALE
            ) {
                write_existing_root_u32(&conn, root, atom_name, value)?;
            } else if atom_name == ATOM_GAMESCOPE_SCALING_SHARPNESS {
                write_root_u32(&conn, root, sharpness_atom, value)?;
            } else {
                write_root_u32(&conn, root, atom_name, value)?;
            }
        }
        conn.flush().context("flushing Gamescope X11 updates")?;
        Ok(read_state(display, &conn, root))
    }

    pub(super) fn set_overlay_plane(
        game_pid: Option<u32>,
        overlay_window: Option<u32>,
        active: bool,
    ) -> bool {
        let Some(target_win) = super::overlay_plane_target_window(overlay_window) else {
            return false;
        };
        let Some((_display, conn, _root)) = connect_gamescope(game_pid) else {
            return false;
        };
        let flag = u32::from(active);
        // Gamescope (`steamcompmgr`) reads `STEAM_OVERLAY` and
        // `GAMESCOPE_EXTERNAL_OVERLAY` on the overlay client window itself,
        // never on the X11 root window.
        let ok_steam = write_root_u32(&conn, target_win, ATOM_STEAM_OVERLAY, flag).is_ok();
        let ok_ext =
            write_root_u32(&conn, target_win, ATOM_GAMESCOPE_EXTERNAL_OVERLAY, flag).is_ok();
        if let Err(err) = conn.flush() {
            tracing::debug!("flushing Gamescope overlay plane atom failed: {err:#}");
            return false;
        }
        ok_steam || ok_ext
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use anyhow::{Result, bail};

    use super::{GamescopeLiveState, GamescopeLiveUpdate};

    pub(super) fn probe_live_state(_game_pid: Option<u32>) -> GamescopeLiveState {
        GamescopeLiveState::default()
    }

    pub(super) fn apply_live_update(
        _game_pid: Option<u32>,
        _update: GamescopeLiveUpdate,
    ) -> Result<GamescopeLiveState> {
        bail!("Gamescope live X11 atoms are only supported on Linux")
    }

    pub(super) fn set_overlay_plane(
        _game_pid: Option<u32>,
        _overlay_window: Option<u32>,
        _active: bool,
    ) -> bool {
        false
    }
}

#[cfg(test)]
#[path = "gamescope_atoms_tests.rs"]
mod tests;

//! Windows Performance HUD integration backed by an external, user-managed
//! RivaTuner Statistics Server (`RTSS`).
//!
//! Coordinates:
//! - External installation detection rejecting Irori's data directory (`detect`)
//! - `RTSSSharedMemoryV2` dedicated OSD slot rendering (`shared_memory`)
//! - User-mode GPU/CPU/RAM/battery + optional HWiNFO telemetry loop (`telemetry`)
//! - Anti-cheat safe edge-triggered in-game hotkeys (`hotkeys`)
//! - MangoHud-compatible benchmark CSV export (`irori_runtime::hud::rtss_csv`)
//!
//! Irori never downloads, installs, updates, starts, or stops `RTSS.exe`
//! automatically, never modifies the Windows registry, and never writes
//! `Profiles/Global` or `Profiles/irori*.exe.cfg`.

pub mod detect;
pub mod hardware_windows;
mod helpers;
pub mod hotkeys;
pub mod installer;
mod manifest;
pub mod shared_memory;
pub mod telemetry;
mod worker;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context as _, Result};
use irori_core::GameId;
use irori_runtime::hud::rtss_csv::BenchmarkCsvRow;
use irori_runtime::hud::rtss_osd::IRORI_RTSS_SLOT_OWNER;
use irori_runtime::mangohud::MangoState;
use irori_settings_schema::{
    AppSettings, GameSettings, HudBackend, MangoHudProfile, ResolvedHud, RtssLimiterOptions,
    ThemeHudColors,
};
use parking_lot::Mutex;

use self::detect::{detect_external_rtss_dir, load_local_state};
use self::hardware_windows::detect_windows_hud_env;
use self::helpers::flush_benchmark_csv;
use self::shared_memory::{
    RtssAccessState, clear_osd_slot, open_rtss_ui_executable, probe_rtss_process_elevated,
    probe_rtss_shared_memory,
};

/// Clear high-level external RTSS runtime state surfaced to Desktop and Big Screen UIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RtssState {
    /// No external RTSS installation detected and RTSS is not running.
    #[default]
    NotInstalled,
    /// External RTSS installation detected, but `RTSS.exe` is not running.
    InstalledNotRunning,
    /// External RTSS is running at standard (non-elevated) privilege.
    RunningStandard,
    /// External RTSS is running elevated (as Administrator).
    RunningElevated,
    /// A tracked game session is elevated while external RTSS is running at
    /// standard privilege and cannot hook it.
    ElevationMismatchForGame,
}

/// Raw probe inputs for [`classify_rtss_state`], enabling deterministic offline
/// state-matrix testing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RtssProbeInputs {
    pub external_installed: bool,
    pub shared_memory: RtssAccessState,
    pub rtss_process_elevated: Option<bool>,
    pub tracked_game_elevated: bool,
}

/// Classify raw detection, shared-memory, and privilege probes into [`RtssState`].
pub fn classify_rtss_state(inputs: RtssProbeInputs) -> RtssState {
    let running = inputs.shared_memory != RtssAccessState::NotRunning
        || inputs.rtss_process_elevated.is_some();
    if !running {
        return if inputs.external_installed {
            RtssState::InstalledNotRunning
        } else {
            RtssState::NotInstalled
        };
    }

    let rtss_elevated = inputs.rtss_process_elevated == Some(true)
        || inputs.shared_memory == RtssAccessState::ElevationBlocked;

    if inputs.tracked_game_elevated && !rtss_elevated {
        return RtssState::ElevationMismatchForGame;
    }

    if rtss_elevated {
        RtssState::RunningElevated
    } else {
        RtssState::RunningStandard
    }
}

/// Non-intrusive notice emitted when a game launch hits a Windows RTSS
/// privilege or isolation constraint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtssSessionNotice {
    /// Game runs inside the isolated Windows Sandbox account.
    Sandboxed,
    /// External RTSS is elevated and blocked non-admin Irori's OSD slot write.
    ElevationBlocked,
    /// Game process is elevated while external RTSS is standard-privilege.
    GameElevationMismatch,
}

/// Snapshot of external RTSS detection and live runtime status for UI cards.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RtssStatusSnapshot {
    pub state: RtssState,
    pub installed: bool,
    pub running: bool,
    pub osd_writable: bool,
    pub rtss_elevated: bool,
    pub elevation_blocked: bool,
    pub game_elevation_mismatch: bool,
    pub detected_path: Option<PathBuf>,
    pub custom_path: String,
    pub hwinfo_connected: bool,
    pub logging_active: bool,
}

impl RtssStatusSnapshot {
    /// Build a snapshot from explicit probe inputs (used live and in tests).
    pub fn from_probes(
        detected_path: Option<PathBuf>,
        custom_path: String,
        shared_memory: RtssAccessState,
        rtss_process_elevated: Option<bool>,
        tracked_game_elevated: bool,
        hwinfo_connected: bool,
        logging_active: bool,
    ) -> Self {
        let installed = detected_path.is_some();
        let state = classify_rtss_state(RtssProbeInputs {
            external_installed: installed,
            shared_memory,
            rtss_process_elevated,
            tracked_game_elevated,
        });
        let running = matches!(
            state,
            RtssState::RunningStandard
                | RtssState::RunningElevated
                | RtssState::ElevationMismatchForGame
        );
        let rtss_elevated = state == RtssState::RunningElevated;
        let elevation_blocked = shared_memory == RtssAccessState::ElevationBlocked;
        let osd_writable = shared_memory == RtssAccessState::Connected;
        let game_elevation_mismatch = state == RtssState::ElevationMismatchForGame;
        Self {
            state,
            installed,
            running,
            osd_writable,
            rtss_elevated,
            elevation_blocked,
            game_elevation_mismatch,
            detected_path,
            custom_path,
            hwinfo_connected,
            logging_active,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ActiveGameSession {
    pub(crate) game_name: String,
    pub(crate) pid: u32,
    pub(crate) elevated: bool,
    pub(crate) launch_refs: u32,
    pub(crate) profile: MangoHudProfile,
    pub(crate) fps_limit: Option<u32>,
    pub(crate) limiter: RtssLimiterOptions,
    pub(crate) hidden: bool,
    pub(crate) uses_global: bool,
}

pub(crate) struct BenchmarkSession {
    pub(crate) game_name: String,
    pub(crate) started: Instant,
    pub(crate) output_folder: String,
    pub(crate) api: String,
    pub(crate) rows: Vec<BenchmarkCsvRow>,
}

pub(crate) struct RtssRuntimeInner {
    pub(crate) sessions: HashMap<GameId, ActiveGameSession>,
    pub(crate) last_access: RtssAccessState,
    pub(crate) elevation_blocked: bool,
    pub(crate) hwinfo_connected: bool,
    pub(crate) logging_active: bool,
    pub(crate) theme_colors: Option<ThemeHudColors>,
    worker_stop: Option<Arc<AtomicBool>>,
    pub(crate) benchmark: Option<BenchmarkSession>,
    pub(crate) pending_hotkey_toggle: bool,
    pub(crate) pending_hotkey_preset: bool,
    pub(crate) pending_hotkey_log: bool,
}

impl Default for RtssRuntimeInner {
    fn default() -> Self {
        Self {
            sessions: HashMap::new(),
            last_access: RtssAccessState::NotRunning,
            elevation_blocked: false,
            hwinfo_connected: false,
            logging_active: false,
            theme_colors: None,
            worker_stop: None,
            benchmark: None,
            pending_hotkey_toggle: false,
            pending_hotkey_preset: false,
            pending_hotkey_log: false,
        }
    }
}

/// Thread-safe supervisor for external Windows RTSS OSD slot output.
pub struct RtssService {
    pub(crate) inner: Arc<Mutex<RtssRuntimeInner>>,
}

impl Default for RtssService {
    fn default() -> Self {
        Self::new()
    }
}

impl RtssService {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(RtssRuntimeInner::default())),
        }
    }

    /// Compute the current external RTSS status snapshot without blocking
    /// network I/O or mutating any files.
    pub fn status(&self) -> RtssStatusSnapshot {
        let local = load_local_state();
        let detected_path = detect_external_rtss_dir(&local.system_path);
        let access = probe_rtss_shared_memory();
        let rtss_proc_elevated = probe_rtss_process_elevated();
        let st = self.inner.lock();
        let tracked_game_elevated = st.sessions.values().any(|s| s.elevated);
        let effective_access = if access == RtssAccessState::NotRunning && st.elevation_blocked {
            RtssAccessState::ElevationBlocked
        } else {
            access
        };
        RtssStatusSnapshot::from_probes(
            detected_path,
            local.system_path,
            effective_access,
            rtss_proc_elevated,
            tracked_game_elevated,
            st.hwinfo_connected,
            st.logging_active,
        )
    }

    /// Explicitly open the detected external RTSS UI when triggered by the user.
    ///
    /// Never invoked automatically during startup, settings edits, or game launch.
    pub fn open_rtss_ui(&self) -> Result<()> {
        let local = load_local_state();
        let dir = detect_external_rtss_dir(&local.system_path)
            .context("No external RTSS installation was detected")?;
        open_rtss_ui_executable(&dir)
    }

    /// Stop the telemetry thread and clear Irori's OSD slot.
    /// Never terminates an external `RTSS.exe` process.
    pub fn shutdown(&self) {
        let stop_flag = {
            let mut st = self.inner.lock();
            st.sessions.clear();
            st.benchmark = None;
            st.logging_active = false;
            st.elevation_blocked = false;
            st.last_access = RtssAccessState::NotRunning;
            st.worker_stop.take()
        };
        if let Some(flag) = stop_flag {
            flag.store(true, Ordering::Relaxed);
        }
        clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
    }

    pub(crate) fn effective_fps_cap(
        settings: &GameSettings,
        profile: &MangoHudProfile,
    ) -> Option<u32> {
        if settings.enable_dxvk_fps_limit
            && let Ok(v) = settings.dxvk_fps_cap.trim().parse::<u32>()
            && v > 0
        {
            return Some(v);
        }
        profile.fps_limit.filter(|&v| v > 0)
    }

    /// Begin tracking a launched game session on Windows (including Steam).
    ///
    /// Connects passively to an already-running external RTSS via
    /// `RTSSSharedMemoryV2`. Never spawns `RTSS.exe` and never mutates
    /// `Profiles/Global` or `Profiles/irori*.exe.cfg`.
    pub fn begin_session(
        &self,
        id: &GameId,
        game_name: &str,
        pid: u32,
        app: &AppSettings,
        settings: &GameSettings,
        sandboxed: bool,
    ) -> Option<RtssSessionNotice> {
        if !cfg!(target_os = "windows") {
            return None;
        }
        self.begin_session_with_access(
            (id, game_name, pid),
            app,
            settings,
            sandboxed,
            probe_rtss_shared_memory(),
        )
    }

    pub(crate) fn begin_session_with_access(
        &self,
        (id, game_name, pid): (&GameId, &str, u32),
        app: &AppSettings,
        settings: &GameSettings,
        sandboxed: bool,
        access: RtssAccessState,
    ) -> Option<RtssSessionNotice> {
        let resolved = irori_settings_schema::hud::resolve_effective_hud(
            &app.hud,
            &settings.game_hud,
            false,
            false,
            HudBackend::Rtss,
        );
        let (profile, hidden, fps_limit, uses_global) = match resolved {
            ResolvedHud::RtssProfile(p) => {
                let cap = Self::effective_fps_cap(settings, &p);
                let hidden = p.no_display;
                let uses_global =
                    settings.game_hud.mode != irori_settings_schema::GameHudMode::Custom;
                (*p, hidden, cap, uses_global)
            }
            ResolvedHud::Off | ResolvedHud::Disabled => return None,
            _ => return None,
        };

        if sandboxed {
            tracing::warn!(
                game = %id.key(),
                "skipping un-elevated RTSS HUD for Windows-sandboxed game (isolated account SID)"
            );
            return Some(RtssSessionNotice::Sandboxed);
        }

        let limiter = RtssLimiterOptions {
            pacing: settings.rtss_frame_pacing,
            max_precision: settings.rtss_max_precision,
        };
        let notice = (access == RtssAccessState::ElevationBlocked)
            .then_some(RtssSessionNotice::ElevationBlocked);

        {
            let mut st = self.inner.lock();
            st.theme_colors = app.hud.cached_theme_colors.clone();
            st.last_access = access;
            st.elevation_blocked = access == RtssAccessState::ElevationBlocked;
            let launch_refs = st
                .sessions
                .get(id)
                .map(|s| s.launch_refs.saturating_add(1))
                .unwrap_or(1);
            st.sessions.insert(
                id.clone(),
                ActiveGameSession {
                    game_name: game_name.to_string(),
                    pid,
                    elevated: false,
                    launch_refs,
                    profile,
                    fps_limit,
                    limiter,
                    hidden,
                    uses_global,
                },
            );
        }

        if access == RtssAccessState::Connected {
            self.ensure_worker_running();
        }
        notice
    }

    /// End a game session; when the last session finishes, stops the telemetry
    /// worker and clears Irori's OSD slot without touching any external `RTSS.exe`
    /// process or profile file.
    pub fn end_session(&self, id: &GameId) {
        let (should_stop, stop_flag, bench_to_flush) = {
            let mut st = self.inner.lock();
            let remove = if let Some(sess) = st.sessions.get_mut(id) {
                sess.launch_refs = sess.launch_refs.saturating_sub(1);
                sess.launch_refs == 0
            } else {
                false
            };
            if remove {
                st.sessions.remove(id);
            }
            if remove && st.sessions.is_empty() {
                let bench = st.benchmark.take();
                st.logging_active = false;
                st.elevation_blocked = false;
                (true, st.worker_stop.take(), bench)
            } else {
                (false, None, None)
            }
        };

        if let Some(bench) = bench_to_flush {
            flush_benchmark_csv(bench);
        }

        if should_stop {
            if let Some(flag) = stop_flag {
                flag.store(true, Ordering::Relaxed);
            }
            clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
        }
    }

    /// Read the active live state (`MangoState`) of a running session on Windows.
    ///
    /// `limits` is `false` because Irori never mutates external RTSS's
    /// `Profiles/Global` frame-rate limiter.
    pub fn session_state(&self, id: &GameId) -> Option<MangoState> {
        let st = self.inner.lock();
        let sess = st.sessions.get(id)?;
        Some(MangoState {
            visible: !sess.hidden,
            fps_limit: sess.fps_limit,
            limits: false,
        })
    }

    /// Mutate OSD visibility (`visible`) live on a running session via
    /// `RTSSSharedMemoryV2`.
    pub fn set_session_state(&self, id: &GameId, state: MangoState) -> Result<MangoState> {
        let hidden = !state.visible;
        let fps_limit = {
            let mut st = self.inner.lock();
            let sess = st
                .sessions
                .get_mut(id)
                .context("RTSS session is not active for this game")?;
            sess.hidden = hidden;
            sess.profile.no_display = hidden;
            sess.fps_limit
        };
        if hidden {
            clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
        }
        Ok(MangoState {
            visible: state.visible,
            fps_limit,
            limits: false,
        })
    }

    /// Push updated global HUD settings live to all running sessions inheriting
    /// global (OSD slot only; never spawns RTSS or writes profiles).
    pub fn sync_global_live(
        &self,
        app: &AppSettings,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) {
        let global_limiter = RtssLimiterOptions {
            pacing: app.game.rtss_frame_pacing,
            max_precision: app.game.rtss_max_precision,
        };
        let global_active = app.hud.mode == irori_settings_schema::GlobalHudMode::IroriProfile;
        let (active_hidden, has_sessions) = {
            let mut st = self.inner.lock();
            st.theme_colors = app.hud.cached_theme_colors.clone();
            let mut latest_hidden =
                !global_active || no_display_update.unwrap_or(app.hud.mangohud.no_display);
            for sess in st.sessions.values_mut() {
                if sess.uses_global {
                    let mut p = app.hud.mangohud.clone();
                    app.hud.hydrate_profile(&mut p);
                    if let Some(cap) = fps_limit_update {
                        sess.fps_limit = cap.filter(|&v| v > 0);
                        p.fps_limit = sess.fps_limit;
                    } else {
                        p.fps_limit = sess.fps_limit;
                    }
                    sess.limiter = global_limiter;
                    if !global_active {
                        sess.hidden = true;
                        p.no_display = true;
                    } else if let Some(h) = no_display_update {
                        sess.hidden = h;
                        p.no_display = h;
                    } else {
                        sess.hidden = p.no_display;
                    }
                    sess.profile = p;
                    latest_hidden = sess.hidden;
                }
            }
            (latest_hidden, !st.sessions.is_empty())
        };

        if active_hidden {
            clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
        } else if has_sessions && probe_rtss_shared_memory() == RtssAccessState::Connected {
            self.ensure_worker_running();
        }
    }

    /// Push updated per-game HUD settings live to a specific running session
    /// (OSD slot only; never spawns RTSS or writes profiles).
    pub fn sync_game_live(
        &self,
        id: &GameId,
        app: &AppSettings,
        settings: &GameSettings,
        profile: &MangoHudProfile,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) {
        let resolved = irori_settings_schema::hud::resolve_effective_hud(
            &app.hud,
            &settings.game_hud,
            false,
            false,
            HudBackend::Rtss,
        );
        let hidden = {
            let mut st = self.inner.lock();
            let Some(sess) = st.sessions.get_mut(id) else {
                return;
            };
            sess.uses_global = settings.game_hud.mode != irori_settings_schema::GameHudMode::Custom;
            match resolved {
                ResolvedHud::RtssProfile(resolved_profile) => {
                    let mut p =
                        if settings.game_hud.mode == irori_settings_schema::GameHudMode::Custom {
                            profile.clone()
                        } else {
                            *resolved_profile
                        };
                    if let Some(cap) = fps_limit_update {
                        sess.fps_limit = cap.filter(|&v| v > 0);
                        p.fps_limit = sess.fps_limit;
                    } else {
                        p.fps_limit = sess.fps_limit;
                    }
                    if let Some(h) = no_display_update {
                        sess.hidden = h;
                        p.no_display = h;
                    } else {
                        sess.hidden = p.no_display;
                    }
                    sess.profile = p;
                    sess.hidden
                }
                _ => {
                    sess.hidden = true;
                    sess.profile.no_display = true;
                    true
                }
            }
        };

        if hidden {
            clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
        } else if probe_rtss_shared_memory() == RtssAccessState::Connected {
            self.ensure_worker_running();
        }
    }

    fn ensure_worker_running(&self) {
        let stop = {
            let mut st = self.inner.lock();
            if st.worker_stop.is_some() {
                return;
            }
            let flag = Arc::new(AtomicBool::new(false));
            st.worker_stop = Some(flag.clone());
            flag
        };

        let inner = self.inner.clone();
        let env = detect_windows_hud_env().clone();
        if let Err(e) = std::thread::Builder::new()
            .name("irori-rtss-hud".into())
            .spawn(move || worker::telemetry_loop(inner, env, stop))
        {
            tracing::warn!("spawning RTSS HUD worker thread: {e}");
        }
    }
}

#[cfg(test)]
mod tests;

//! Windows Performance HUD & FPS Limiter service backed by RivaTuner
//! Statistics Server (`RTSS`).
//!
//! Coordinates:
//! - One-click SHA-256 verified managed installation + idle auto-updates (`installer`)
//! - On-demand single-instance process lifecycle & crash recovery (`lifecycle`)
//! - `RTSSSharedMemoryV2` OSD rendering + `RTSSHooks64.dll` live FPS cap (`shared_memory`)
//! - User-mode GPU/CPU/RAM/battery + optional HWiNFO telemetry loop (`telemetry`)
//! - Anti-cheat safe edge-triggered in-game hotkeys (`hotkeys`)
//! - MangoHud-compatible benchmark CSV export (`irori_runtime::hud::rtss_csv`)

pub mod hardware_windows;
mod helpers;
pub mod hotkeys;
pub mod installer;
mod installer_win;
pub mod lifecycle;
pub mod shared_memory;
pub mod telemetry;
mod worker;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context as _, Result};
use irori_core::{
    AppSettings, GameId, GameSettings, HudBackend, MangoHudProfile, ResolvedHud,
    RtssLimiterOptions, RtssSessionMarker, RtssSource, ThemeHudColors, json_store,
};
use irori_runtime::hud::rtss_cfg::render_global_profile;
use irori_runtime::hud::rtss_csv::BenchmarkCsvRow;
use irori_runtime::hud::rtss_osd::IRORI_RTSS_SLOT_OWNER;
use irori_runtime::mangohud::MangoState;
use parking_lot::Mutex;

use self::hardware_windows::detect_windows_hud_env;
use self::helpers::{build_live_props, flush_benchmark_csv};
use self::installer::{
    detect_system_rtss_dir, has_pending_update, is_valid_rtss_dir, load_local_state, managed_dir,
    resolve_active_rtss_dir,
};
use self::lifecycle::{
    OwnedRtssJob, ensure_rtss_running, reconcile_stale_session_on_startup, stop_rtss_if_owned,
};
use self::shared_memory::{
    RtssAccessState, apply_live_profile_via_hooks, clear_osd_slot, probe_rtss_shared_memory,
};

/// Snapshot of RTSS installation, update, and live runtime status for UI panels.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RtssStatusSnapshot {
    pub installed: bool,
    pub managed_installed: bool,
    pub system_detected: bool,
    pub system_path: Option<PathBuf>,
    pub custom_system_path: String,
    pub active_source: RtssSource,
    pub installed_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub running: bool,
    pub owned_by_irori: bool,
    pub elevation_blocked: bool,
    pub hwinfo_connected: bool,
    pub logging_active: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct ActiveGameSession {
    pub(crate) game_name: String,
    pub(crate) pid: u32,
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
    pub(crate) active_rtss_dir: Option<PathBuf>,
    owned_marker: Option<RtssSessionMarker>,
    owned_job: Option<OwnedRtssJob>,
    pub(crate) elevation_blocked: bool,
    pub(crate) hwinfo_connected: bool,
    pub(crate) logging_active: bool,
    pub(crate) theme_colors: Option<ThemeHudColors>,
    pub(crate) rtss_settings: irori_core::RtssSettings,
    pub(crate) last_viewport: (u32, u32),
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
            active_rtss_dir: None,
            owned_marker: None,
            owned_job: None,
            elevation_blocked: false,
            hwinfo_connected: false,
            logging_active: false,
            theme_colors: None,
            rtss_settings: irori_core::RtssSettings::default(),
            last_viewport: (1920, 1080),
            worker_stop: None,
            benchmark: None,
            pending_hotkey_toggle: false,
            pending_hotkey_preset: false,
            pending_hotkey_log: false,
        }
    }
}

/// Thread-safe supervisor for Windows RTSS overlay, frame limiting, and auto-updates.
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

    /// Reconcile any orphaned Irori-managed `RTSS.exe` from a previous crash.
    pub fn reconcile_on_startup(&self) {
        if cfg!(target_os = "windows") {
            reconcile_stale_session_on_startup();
        }
    }

    /// Compute the current status snapshot for UI display without blocking network I/O.
    pub fn status(&self, app: &AppSettings) -> RtssStatusSnapshot {
        let local = load_local_state();
        let managed_installed = is_valid_rtss_dir(&managed_dir());
        let system_path = detect_system_rtss_dir(&local.system_path);
        let system_detected = system_path.is_some();
        let installed = match app.hud.rtss.source {
            RtssSource::Managed => managed_installed,
            RtssSource::System => system_detected,
        };
        let access = probe_rtss_shared_memory();
        let st = self.inner.lock();
        let update_available = app.hud.rtss.source == RtssSource::Managed
            && managed_installed
            && has_pending_update(&local);

        RtssStatusSnapshot {
            installed,
            managed_installed,
            system_detected,
            system_path,
            custom_system_path: local.system_path,
            active_source: app.hud.rtss.source,
            installed_version: local.installed_version,
            latest_version: local.last_known_latest_version,
            update_available,
            running: access != RtssAccessState::NotRunning,
            owned_by_irori: st.owned_marker.is_some(),
            elevation_blocked: st.elevation_blocked || access == RtssAccessState::ElevationBlocked,
            hwinfo_connected: st.hwinfo_connected,
            logging_active: st.logging_active,
        }
    }

    /// Return whether an active RTSS installation exists for the current source.
    pub fn is_available(&self, app: &AppSettings) -> bool {
        let local = load_local_state();
        resolve_active_rtss_dir(&app.hud.rtss, &local).is_some()
    }

    /// Stop the telemetry thread and shut down an Irori-owned `RTSS.exe`.
    pub fn shutdown(&self) {
        let (stop_flag, marker, job) = {
            let mut st = self.inner.lock();
            st.sessions.clear();
            st.benchmark = None;
            st.logging_active = false;
            (
                st.worker_stop.take(),
                st.owned_marker.take(),
                st.owned_job.take(),
            )
        };
        if let Some(flag) = stop_flag {
            flag.store(true, Ordering::Relaxed);
        }
        clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
        if let Some(m) = marker {
            stop_rtss_if_owned(&m, job);
        }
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
    pub fn begin_session(
        &self,
        id: &GameId,
        game_name: &str,
        pid: u32,
        app: &AppSettings,
        settings: &GameSettings,
        sandboxed: bool,
    ) -> Option<String> {
        if !cfg!(target_os = "windows") {
            return None;
        }
        let resolved = irori_core::hud::resolve_effective_hud(
            &app.hud,
            &settings.game_hud,
            false,
            false,
            HudBackend::Rtss,
        );
        let fallback_cap = Self::effective_fps_cap(settings, &app.hud.mangohud);
        let (profile, hidden, fps_limit, uses_global) = match resolved {
            ResolvedHud::RtssProfile(p) => {
                let cap = Self::effective_fps_cap(settings, &p);
                let hidden = p.no_display;
                let uses_global = settings.game_hud.mode != irori_core::GameHudMode::Custom;
                (*p, hidden, cap, uses_global)
            }
            ResolvedHud::Off | ResolvedHud::Disabled => {
                // Even with HUD off/disabled, honor a configured FPS cap via headless RTSS.
                let cap = fallback_cap?;
                let mut p = app.hud.mangohud.clone();
                p.no_display = true;
                p.fps_limit = Some(cap);
                (p, true, Some(cap), true)
            }
            _ => return None,
        };

        if sandboxed {
            tracing::warn!(
                game = %id.key(),
                "skipping un-elevated RTSS HUD for Windows-sandboxed game (isolated account SID)"
            );
            return Some(
                "Performance HUD (RTSS) cannot attach to games running inside the isolated Windows Sandbox account.".into(),
            );
        }

        let local = load_local_state();
        let (rtss_dir, is_managed) = resolve_active_rtss_dir(&app.hud.rtss, &local)?;

        // Write Global profile baseline before starting RTSS so hooks pick up settings immediately.
        let global_path = rtss_dir.join("Profiles").join("Global");
        let existing_global = std::fs::read_to_string(&global_path).unwrap_or_default();
        let limiter = RtssLimiterOptions {
            pacing: settings.rtss_frame_pacing,
            max_precision: settings.rtss_max_precision,
        };
        let global_body = render_global_profile(
            &existing_global,
            &profile,
            &app.hud.rtss,
            app.hud.cached_theme_colors.as_ref(),
            fps_limit,
            limiter,
            (1920, 1080),
        );
        if let Err(e) = json_store::write_bytes(&global_path, global_body.as_bytes()) {
            tracing::warn!("writing RTSS global profile: {e:#}");
        }

        let started = match ensure_rtss_running(&rtss_dir, is_managed) {
            Ok(s) => s,
            Err(err) => {
                tracing::warn!("could not start RTSS for {}: {err:#}", id.key());
                return Some(format!("Could not start RTSS: {err:#}"));
            }
        };

        let mut elevation_notice = None;
        {
            let mut st = self.inner.lock();
            st.active_rtss_dir = Some(rtss_dir.clone());
            st.theme_colors = app.hud.cached_theme_colors.clone();
            st.rtss_settings = app.hud.rtss.clone();
            if st.owned_marker.is_none() {
                st.owned_marker = started.marker;
                st.owned_job = started.job;
            }
            st.elevation_blocked = started.access == RtssAccessState::ElevationBlocked;
            if st.elevation_blocked {
                elevation_notice = Some(
                    "External RTSS is running as Administrator and blocked Irori's HUD slot."
                        .into(),
                );
            }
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
                    launch_refs,
                    profile: profile.clone(),
                    fps_limit,
                    limiter,
                    hidden,
                    uses_global,
                },
            );
        }

        self.apply_profile_props_now(
            &rtss_dir,
            &profile,
            fps_limit,
            limiter,
            hidden,
            (1920, 1080),
        );
        self.ensure_worker_running();
        elevation_notice
    }

    /// End a game session; when the last session finishes, clears the OSD slot
    /// and stops `RTSS.exe` if Irori started it.
    pub fn end_session(&self, id: &GameId) {
        let (should_stop, stop_flag, marker, job, rtss_dir, bench_to_flush) = {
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
                (
                    true,
                    st.worker_stop.take(),
                    st.owned_marker.take(),
                    st.owned_job.take(),
                    st.active_rtss_dir.take(),
                    bench,
                )
            } else {
                (false, None, None, None, None, None)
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
            if let Some(dir) = rtss_dir.as_deref()
                && !apply_live_profile_via_hooks(
                    dir,
                    build_live_props(
                        &MangoHudProfile::default(),
                        None,
                        None,
                        RtssLimiterOptions::default(),
                        false,
                        (1920, 1080),
                    ),
                )
            {
                tracing::debug!("RTSS hooks unavailable while clearing session profile");
            }
            if let Some(m) = marker {
                stop_rtss_if_owned(&m, job);
            }
        }
    }

    /// Read the active live state (`MangoState`) of a running session on Windows
    /// so `background_game.rs`, `frame_rate.rs`, and Big Picture work uniformly.
    pub fn session_state(&self, id: &GameId) -> Option<MangoState> {
        let st = self.inner.lock();
        let sess = st.sessions.get(id)?;
        Some(MangoState {
            visible: !sess.hidden,
            fps_limit: sess.fps_limit,
            limits: true,
        })
    }

    /// Mutate visibility (`visible`) and/or `fps_limit` live on a running session.
    pub fn set_session_state(&self, id: &GameId, state: MangoState) -> Result<MangoState> {
        let hidden = !state.visible;
        let (dir, profile, limiter, viewport) = {
            let mut st = self.inner.lock();
            let sess = st
                .sessions
                .get_mut(id)
                .context("RTSS session is not active for this game")?;
            sess.hidden = hidden;
            sess.fps_limit = state.fps_limit.filter(|&v| v > 0);
            sess.profile.no_display = hidden;
            sess.profile.fps_limit = sess.fps_limit;
            let profile = sess.profile.clone();
            let limiter = sess.limiter;
            (
                st.active_rtss_dir.clone(),
                profile,
                limiter,
                st.last_viewport,
            )
        };
        if hidden {
            clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
        }
        if let Some(dir) = dir.as_deref() {
            self.apply_profile_props_now(dir, &profile, state.fps_limit, limiter, hidden, viewport);
        }
        Ok(MangoState {
            visible: state.visible,
            fps_limit: state.fps_limit.filter(|&v| v > 0),
            limits: true,
        })
    }

    /// Push updated global HUD settings live to all running sessions inheriting global.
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
        let (dir, active_profile, active_fps, active_limiter, active_hidden, viewport) = {
            let mut st = self.inner.lock();
            st.theme_colors = app.hud.cached_theme_colors.clone();
            st.rtss_settings = app.hud.rtss.clone();
            let mut latest = None;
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
                    if let Some(h) = no_display_update {
                        sess.hidden = h;
                        p.no_display = h;
                    } else {
                        sess.hidden = p.no_display;
                    }
                    sess.profile = p.clone();
                    latest = Some((p, sess.fps_limit, sess.limiter, sess.hidden));
                }
            }
            let (p, f, l, h) = latest.unwrap_or_else(|| {
                (
                    app.hud.mangohud.clone(),
                    fps_limit_update.flatten().filter(|&v| v > 0),
                    global_limiter,
                    no_display_update.unwrap_or(app.hud.mangohud.no_display),
                )
            });
            let dir = st.active_rtss_dir.clone().or_else(|| {
                let local = load_local_state();
                resolve_active_rtss_dir(&app.hud.rtss, &local).map(|(d, _)| d)
            });
            (dir, p, f, l, h, st.last_viewport)
        };

        if active_hidden {
            clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
        }
        if let Some(dir) = dir.as_deref() {
            self.apply_profile_props_now(
                dir,
                &active_profile,
                active_fps,
                active_limiter,
                active_hidden,
                viewport,
            );
        }
    }

    /// Push updated per-game HUD settings live to a specific running session.
    pub fn sync_game_live(
        &self,
        id: &GameId,
        profile: &MangoHudProfile,
        fps_limit_update: Option<Option<u32>>,
        no_display_update: Option<bool>,
    ) {
        let (dir, updated_profile, fps, limiter, hidden, viewport) = {
            let mut st = self.inner.lock();
            let Some(sess) = st.sessions.get_mut(id) else {
                return;
            };
            sess.uses_global = false;
            let mut p = profile.clone();
            if let Some(cap) = fps_limit_update {
                sess.fps_limit = cap.filter(|&v| v > 0);
                p.fps_limit = sess.fps_limit;
            } else {
                // Keep the session's active cap when only visual HUD fields change
                // (on Windows the cap lives in `GameSettings.dxvk_fps_cap`, not `profile`).
                p.fps_limit = sess.fps_limit;
            }
            if let Some(h) = no_display_update {
                sess.hidden = h;
                p.no_display = h;
            } else {
                sess.hidden = p.no_display;
            }
            sess.profile = p.clone();
            let fps_limit = sess.fps_limit;
            let limiter = sess.limiter;
            let hidden = sess.hidden;
            (
                st.active_rtss_dir.clone(),
                p,
                fps_limit,
                limiter,
                hidden,
                st.last_viewport,
            )
        };

        if hidden {
            clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
        }
        if let Some(dir) = dir.as_deref() {
            self.apply_profile_props_now(dir, &updated_profile, fps, limiter, hidden, viewport);
        }
    }

    pub(crate) fn apply_profile_props_now(
        &self,
        rtss_dir: &std::path::Path,
        profile: &MangoHudProfile,
        fps_limit: Option<u32>,
        limiter: RtssLimiterOptions,
        hidden: bool,
        viewport: (u32, u32),
    ) {
        let (rtss_settings, theme_colors) = {
            let st = self.inner.lock();
            (st.rtss_settings.clone(), st.theme_colors.clone())
        };
        let global_path = rtss_dir.join("Profiles").join("Global");
        let existing = std::fs::read_to_string(&global_path).unwrap_or_default();
        let body = render_global_profile(
            &existing,
            profile,
            &rtss_settings,
            theme_colors.as_ref(),
            fps_limit,
            limiter,
            viewport,
        );
        if let Err(e) = json_store::write_bytes(&global_path, body.as_bytes()) {
            tracing::warn!("writing RTSS global profile: {e:#}");
        }

        let props = build_live_props(
            profile,
            theme_colors.as_ref(),
            fps_limit,
            limiter,
            hidden,
            viewport,
        );
        if !apply_live_profile_via_hooks(rtss_dir, props) {
            tracing::debug!("RTSS live hook profile update skipped");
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
mod tests {
    use super::*;

    #[test]
    fn sync_game_live_preserves_active_fps_cap_when_toggling_metrics() {
        let svc = RtssService::default();
        let id = GameId::new(irori_core::Runner::Steam, "test-app");
        let initial_profile = MangoHudProfile {
            gpu_fan: true,
            fps_limit: None,
            ..Default::default()
        };
        svc.inner.lock().sessions.insert(
            id.clone(),
            ActiveGameSession {
                game_name: "Test".into(),
                pid: 1234,
                launch_refs: 1,
                profile: initial_profile,
                fps_limit: Some(40),
                limiter: RtssLimiterOptions::default(),
                hidden: false,
                uses_global: false,
            },
        );

        let edited = MangoHudProfile {
            gpu_fan: false,
            fps_limit: None,
            ..Default::default()
        };
        svc.sync_game_live(&id, &edited, None, None);

        let st = svc.inner.lock();
        let sess = st.sessions.get(&id).expect("session");
        assert_eq!(sess.fps_limit, Some(40));
        assert_eq!(sess.profile.fps_limit, Some(40));
        assert!(!sess.profile.gpu_fan);
        drop(st);

        // Explicit cap update still changes it cleanly.
        svc.sync_game_live(&id, &edited, Some(Some(60)), None);
        assert_eq!(
            svc.inner.lock().sessions.get(&id).unwrap().fps_limit,
            Some(60)
        );
    }

    #[test]
    fn end_session_keeps_active_session_until_last_overlapping_launch_exits() {
        let svc = RtssService::default();
        let id = GameId::new(irori_core::Runner::Steam, "relaunch-game");
        svc.inner.lock().sessions.insert(
            id.clone(),
            ActiveGameSession {
                game_name: "Relaunch".into(),
                pid: 2000,
                launch_refs: 2,
                profile: MangoHudProfile::default(),
                fps_limit: Some(60),
                limiter: RtssLimiterOptions::default(),
                hidden: false,
                uses_global: false,
            },
        );

        // First (stale) launch exits -> session must remain alive for launch #2.
        svc.end_session(&id);
        assert_eq!(svc.inner.lock().sessions.get(&id).unwrap().launch_refs, 1);

        // Second launch exits -> session is removed cleanly.
        svc.end_session(&id);
        assert!(svc.inner.lock().sessions.is_empty());
    }
}

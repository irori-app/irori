//! Background telemetry, edge-triggered hotkey, and OSD push loop for RTSS.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use irori_core::HudPreset;
use irori_core::hud::{DEFAULT_TOGGLE_HUD, DEFAULT_TOGGLE_LOGGING, DEFAULT_TOGGLE_PRESET};
use irori_runtime::hud::rtss_csv::BenchmarkCsvRow;
use irori_runtime::hud::rtss_osd::{
    IRORI_RTSS_SLOT_OWNER, MAX_GRAPH_SAMPLES, RtssTelemetrySample, compute_frametime_stats,
    format_rtss_osd,
};
use parking_lot::Mutex;

use super::backend::{build_live_props, flush_benchmark_csv};
use super::hardware_windows::WindowsHudEnv;
use super::hotkeys::{HotkeyEdgeTracker, RtssHotkeyAction, RtssHotkeyBindings};
use super::shared_memory::{
    RtssAccessState, apply_live_profile_via_hooks, clear_osd_slot, foreground_window_pid,
    read_active_app_entry, write_osd_slot,
};
use super::telemetry::WindowsTelemetryCollector;
use super::{BenchmarkSession, RtssRuntimeInner};

const FRAMETIME_WINDOW_SAMPLES: usize = 300;
const STATS_WARMUP: Duration = Duration::from_secs(3);

struct LoopSessionSnapshot {
    sess: super::ActiveGameSession,
    theme_colors: Option<irori_core::ThemeHudColors>,
    rtss_dir: Option<std::path::PathBuf>,
    prev_vp: (u32, u32),
    toggle_log: bool,
    visibility_changed: bool,
}

fn take_session_snapshot(
    inner: &Mutex<RtssRuntimeInner>,
    fg_pid: Option<u32>,
) -> Option<LoopSessionSnapshot> {
    let mut st = inner.lock();
    if st.sessions.is_empty() {
        return None;
    }
    let active_id = fg_pid
        .and_then(|pid| {
            st.sessions
                .iter()
                .find(|(_, s)| s.pid != 0 && s.pid == pid)
                .map(|(id, _)| id.clone())
        })
        .or_else(|| st.sessions.keys().next().cloned())?;

    let mut visibility_changed = false;
    if st.pending_hotkey_toggle {
        st.pending_hotkey_toggle = false;
        if let Some(s) = st.sessions.get_mut(&active_id) {
            s.hidden = !s.hidden;
            s.profile.no_display = s.hidden;
            visibility_changed = true;
        }
    }
    if st.pending_hotkey_preset {
        st.pending_hotkey_preset = false;
        if let Some(s) = st.sessions.get_mut(&active_id) {
            let cycle = s.profile.preset_cycle();
            let next = cycle.get(1).copied().unwrap_or(HudPreset::BalancedGaming);
            s.profile.apply_preset(next);
            if s.hidden {
                visibility_changed = true;
            }
            s.hidden = false;
            s.profile.no_display = false;
        }
    }
    let toggle_log = std::mem::take(&mut st.pending_hotkey_log);
    let sess = st.sessions.get(&active_id).cloned()?;
    Some(LoopSessionSnapshot {
        sess,
        theme_colors: st.theme_colors.clone(),
        rtss_dir: st.active_rtss_dir.clone(),
        prev_vp: st.last_viewport,
        toggle_log,
        visibility_changed,
    })
}

fn push_osd_frame(
    inner: &Mutex<RtssRuntimeInner>,
    sess: &super::ActiveGameSession,
    theme_colors: Option<&irori_core::ThemeHudColors>,
    frametimes: &VecDeque<f32>,
    sample: &mut RtssTelemetrySample,
    was_rtss_down: &mut bool,
) {
    let ft_slice: Vec<f32> = frametimes.iter().copied().collect();
    if let Some(stats) = compute_frametime_stats(&ft_slice) {
        sample.fps_avg = Some(stats.avg_fps);
        sample.fps_1_low = Some(stats.low_1_fps);
        sample.fps_0_1_low = Some(stats.low_0_1_fps);
    }
    let start = ft_slice.len().saturating_sub(MAX_GRAPH_SAMPLES);
    sample.frametime_history_ms = ft_slice[start..].to_vec();

    {
        let mut st = inner.lock();
        if let Some(bench) = st.benchmark.as_mut() {
            if bench.api.is_empty() && !sample.graphics_api.is_empty() {
                bench.api = sample.graphics_api.clone();
            }
            let elapsed_ms = bench.started.elapsed().as_millis() as u64;
            bench
                .rows
                .push(BenchmarkCsvRow::from_sample(elapsed_ms, sample));
        }
    }

    if sess.hidden {
        clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
    } else {
        let formatted = format_rtss_osd(&sess.profile, sample, theme_colors);
        match write_osd_slot(IRORI_RTSS_SLOT_OWNER, &formatted) {
            RtssAccessState::ElevationBlocked => {
                inner.lock().elevation_blocked = true;
                *was_rtss_down = false;
            }
            RtssAccessState::NotRunning => {
                if !*was_rtss_down {
                    tracing::warn!(
                        "RTSSSharedMemoryV2 became unreachable while game session is active"
                    );
                    *was_rtss_down = true;
                }
            }
            RtssAccessState::Connected => {
                if *was_rtss_down {
                    tracing::info!("RTSSSharedMemoryV2 reconnected");
                    *was_rtss_down = false;
                }
            }
        }
    }
}

pub(super) fn telemetry_loop(
    inner: Arc<Mutex<RtssRuntimeInner>>,
    env: WindowsHudEnv,
    stop: Arc<AtomicBool>,
) {
    let mut collector = WindowsTelemetryCollector::new(env);
    let mut hotkeys = HotkeyEdgeTracker::default();
    let mut frametimes: VecDeque<f32> = VecDeque::with_capacity(FRAMETIME_WINDOW_SAMPLES);
    let mut stats_pid: u32 = 0;
    let mut first_frame_at: Option<Instant> = None;
    let mut sample = RtssTelemetrySample::default();
    let mut last_hw_poll = Instant::now() - Duration::from_secs(10);
    let mut last_osd_push = Instant::now() - Duration::from_secs(10);
    let mut was_rtss_down = false;

    while !stop.load(Ordering::Relaxed) {
        let fg_pid = foreground_window_pid();
        let app_tel = read_active_app_entry(fg_pid);

        let Some(LoopSessionSnapshot {
            sess,
            theme_colors,
            rtss_dir,
            prev_vp,
            toggle_log,
            visibility_changed,
        }) = take_session_snapshot(&inner, fg_pid)
        else {
            break;
        };

        if visibility_changed {
            if sess.hidden {
                clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
            } else {
                last_osd_push = Instant::now() - Duration::from_secs(10);
            }
            if let Some(ref dir) = rtss_dir {
                let props = build_live_props(
                    &sess.profile,
                    theme_colors.as_ref(),
                    sess.fps_limit,
                    sess.limiter,
                    sess.hidden,
                    prev_vp,
                );
                if !apply_live_profile_via_hooks(dir, props) {
                    tracing::debug!("RTSS hooks unavailable on visibility toggle");
                }
            }
        }

        let app_tel_pid = app_tel.as_ref().map(|t| t.pid);
        let game_focused = fg_pid.is_some_and(|pid| {
            pid != std::process::id()
                && ((sess.pid != 0 && pid == sess.pid) || app_tel_pid == Some(pid))
        });

        // 1. Poll edge-triggered hotkeys (30 ms cadence), ignoring presses when
        //    neither the tracked game nor the hooked RTSS app is focused (so
        //    keys like Delete inside Irori never hide the in-game HUD).
        let bindings = RtssHotkeyBindings::from_strings(
            if sess.profile.toggle_hud.trim().is_empty() {
                DEFAULT_TOGGLE_HUD
            } else {
                &sess.profile.toggle_hud
            },
            if sess.profile.toggle_preset.trim().is_empty() {
                DEFAULT_TOGGLE_PRESET
            } else {
                &sess.profile.toggle_preset
            },
            if sess.profile.toggle_logging.trim().is_empty() {
                DEFAULT_TOGGLE_LOGGING
            } else {
                &sess.profile.toggle_logging
            },
            sess.profile.benchmark_logging,
        );
        let fired = hotkeys.poll_os(&bindings);
        if game_focused {
            for action in fired {
                let mut st = inner.lock();
                match action {
                    RtssHotkeyAction::ToggleHud => st.pending_hotkey_toggle = true,
                    RtssHotkeyAction::CyclePreset => st.pending_hotkey_preset = true,
                    RtssHotkeyAction::ToggleLogging => st.pending_hotkey_log = true,
                }
            }
        }

        if toggle_log {
            let finished = {
                let mut st = inner.lock();
                if let Some(b) = st.benchmark.take() {
                    st.logging_active = false;
                    Some(b)
                } else {
                    st.logging_active = true;
                    st.benchmark = Some(BenchmarkSession {
                        game_name: sess.game_name.clone(),
                        started: Instant::now(),
                        output_folder: sess.profile.log_output_folder.clone(),
                        api: sample.graphics_api.clone(),
                        rows: Vec::with_capacity(4096),
                    });
                    None
                }
            };
            if let Some(b) = finished {
                flush_benchmark_csv(b);
            }
        }

        // 2. Capture frame timing from RTSSSharedMemoryV2.
        if let Some(tel) = app_tel {
            sample.fps = tel.fps;
            sample.frametime_ms = tel.frametime_ms;
            sample.graphics_api = tel.graphics_api;
            sample.resolution_w = tel.resolution_w;
            sample.resolution_h = tel.resolution_h;

            if tel.pid != stats_pid {
                stats_pid = tel.pid;
                first_frame_at = Some(Instant::now());
                frametimes.clear();
                sample.fps_avg = None;
                sample.fps_1_low = None;
                sample.fps_0_1_low = None;
            }

            let warmed_up = first_frame_at.is_some_and(|t| t.elapsed() >= STATS_WARMUP);
            if warmed_up && tel.frametime_ms > 0.05 && tel.frametime_ms < 5000.0 {
                if frametimes.len() >= FRAMETIME_WINDOW_SAMPLES {
                    frametimes.pop_front();
                }
                frametimes.push_back(tel.frametime_ms);
            }

            // Update dynamic center anchor when game viewport changes.
            if tel.resolution_w > 0
                && tel.resolution_h > 0
                && (tel.resolution_w, tel.resolution_h) != prev_vp
            {
                inner.lock().last_viewport = (tel.resolution_w, tel.resolution_h);
                if let Some(ref dir) = rtss_dir {
                    let props = build_live_props(
                        &sess.profile,
                        theme_colors.as_ref(),
                        sess.fps_limit,
                        sess.limiter,
                        sess.hidden,
                        (tel.resolution_w, tel.resolution_h),
                    );
                    if !apply_live_profile_via_hooks(dir, props) {
                        tracing::debug!("RTSS hooks unavailable on viewport update");
                    }
                }
            }
        }

        // 3. Poll hardware sensors at 500 ms cadence.
        if last_hw_poll.elapsed() >= Duration::from_millis(500) {
            collector.sample_hardware(&sess.profile.gpu_selection, &mut sample);
            let mut st = inner.lock();
            st.hwinfo_connected = collector.hwinfo_connected;
            sample.logging_active = st.logging_active;
            last_hw_poll = Instant::now();
        }

        // 4. Push OSD & record CSV at ~100 ms cadence.
        if last_osd_push.elapsed() >= Duration::from_millis(100) {
            push_osd_frame(
                &inner,
                &sess,
                theme_colors.as_ref(),
                &frametimes,
                &mut sample,
                &mut was_rtss_down,
            );
            last_osd_push = Instant::now();
        }

        std::thread::sleep(Duration::from_millis(30));
    }

    clear_osd_slot(IRORI_RTSS_SLOT_OWNER);
}

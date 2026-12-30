//! Helper methods and benchmark CSV export for [`RtssService`].

use std::path::PathBuf;

use irori_core::{GameId, Paths};
use irori_core_io::json_store;
use irori_runtime::hud::rtss_csv::{BenchmarkHeader, render_benchmark_csv};
use irori_settings_schema::{AppSettings, RtssLimiterOptions, hud::sanitize_game_id_for_filename};

use crate::hardware_windows::detect_windows_hud_env;
use crate::shared_memory::{RtssAccessState, probe_process_elevated, probe_rtss_process_elevated};
use crate::{BenchmarkSession, RtssService, RtssSessionNotice};

impl RtssService {
    /// Update the active game's process ID once known and check whether an
    /// elevated game cannot be hooked by a standard-privilege external RTSS.
    pub fn set_session_pid(&self, id: &GameId, pid: u32) -> Option<RtssSessionNotice> {
        let elevated = probe_process_elevated(pid).unwrap_or(false);
        self.set_session_pid_with_elevation(id, pid, elevated)
    }

    /// Update the active game's process ID with an explicit elevation flag
    /// (used both on Windows after probing and in deterministic offline tests).
    pub fn set_session_pid_with_elevation(
        &self,
        id: &GameId,
        pid: u32,
        elevated: bool,
    ) -> Option<RtssSessionNotice> {
        let mut st = self.inner.lock();
        let sess = st.sessions.get_mut(id)?;
        sess.pid = pid;
        sess.elevated = elevated;
        if elevated {
            let rtss_elevated = probe_rtss_process_elevated() == Some(true)
                || st.last_access == RtssAccessState::ElevationBlocked;
            if !rtss_elevated && st.last_access != RtssAccessState::NotRunning {
                return Some(RtssSessionNotice::GameElevationMismatch);
            }
        }
        None
    }

    /// Whether any RTSS session is currently active.
    pub fn has_active_session(&self) -> bool {
        !self.inner.lock().sessions.is_empty()
    }

    /// Record updated RTSS frame pacing and wait-precision options in memory.
    ///
    /// Irori never writes `Profiles/Global` or mutates user-managed RTSS
    /// profile files.
    pub fn update_limiter_live(
        &self,
        id: Option<&GameId>,
        _app: &AppSettings,
        limiter: RtssLimiterOptions,
    ) {
        let mut st = self.inner.lock();
        match id {
            Some(gid) => {
                if let Some(sess) = st.sessions.get_mut(gid) {
                    sess.limiter = limiter;
                }
            }
            None => {
                for sess in st.sessions.values_mut() {
                    sess.limiter = limiter;
                }
            }
        }
    }
}

pub(crate) fn flush_benchmark_csv(bench: BenchmarkSession) {
    if bench.rows.is_empty() {
        return;
    }
    let dir = if !bench.output_folder.trim().is_empty() {
        PathBuf::from(bench.output_folder.trim())
    } else {
        Paths::get().benchmarks_dir()
    };
    let env = detect_windows_hud_env();
    let ram_kb = match sysinfo::System::new() {
        Ok(mut sys) => {
            sys.refresh_memory();
            sys.total_memory() / 1024
        }
        Err(e) => {
            tracing::warn!("reading total memory for RTSS benchmark header: {e}");
            0
        }
    };
    let header = BenchmarkHeader {
        os: format!(
            "Windows {}",
            sysinfo::System::os_version().unwrap_or_default()
        ),
        cpu: env.cpu_label.clone(),
        gpu: env
            .gpus
            .first()
            .map(|g| g.name.clone())
            .unwrap_or_else(|| "GPU".into()),
        ram_kb,
        game_name: bench.game_name.clone(),
        api: bench.api.clone(),
    };
    let csv = render_benchmark_csv(&header, &bench.rows);
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let stem = sanitize_game_id_for_filename(&bench.game_name);
    let path = dir.join(format!("{stem}_{stamp}.csv"));
    if let Err(err) = json_store::write_bytes(&path, csv.as_bytes()) {
        tracing::warn!(
            "could not save RTSS benchmark CSV {}: {err:#}",
            path.display()
        );
    } else {
        tracing::info!("saved RTSS benchmark CSV to {}", path.display());
    }
}

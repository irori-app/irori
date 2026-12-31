//! [`irori_services::Backend`] entry points for external, user-managed Windows
//! RTSS Performance HUD integration.

use std::sync::Arc;

use anyhow::Result;
use irori_core::{
    GameId, Notice, NoticeLevel, Paths, cmd_spec::CancellationToken, install::ProgressSink,
};
pub use irori_rtss::*;
use irori_settings_schema::{AppSettings, GameSettings, RtssLimiterOptions};

use crate::Svc;

use irori_rtss::detect::{load_local_state, save_local_state, validate_custom_external_rtss_path};
use irori_rtss::hardware_windows::{WindowsHudEnv, detect_windows_hud_env};

impl Svc {
    /// Current external Windows RTSS detection and runtime snapshot.
    pub fn rtss_status(&self) -> RtssStatusSnapshot {
        self.rtss().status()
    }

    /// Cached Windows hardware environment for `HudPanel` and `HudPreview`.
    pub fn windows_hud_env(&self) -> WindowsHudEnv {
        detect_windows_hud_env().clone()
    }

    /// Record updated RTSS frame pacing and wait-precision options in memory.
    pub fn set_rtss_limiter_live(&self, game_id: Option<GameId>, limiter: RtssLimiterOptions) {
        if !cfg!(target_os = "windows") {
            return;
        }
        let app = self.settings.app();
        let rtss = self.rtss().clone();
        self.spawn(async move {
            if let Err(e) = irori_core::task::spawn_blocking(move || {
                rtss.update_limiter_live(game_id.as_ref(), &app, limiter);
            })
            .await
            {
                tracing::warn!("updating RTSS limiter live: {e}");
            }
        });
    }

    /// Update the machine-local custom external RTSS path (`state/rtss-install.json`).
    ///
    /// Rejects any path inside Irori's own data directory (`Paths::get().data`).
    pub fn set_rtss_custom_system_path(&self, path: String) -> Result<()> {
        let normalized = validate_custom_external_rtss_path(&path, &Paths::get().data)?;
        let mut local = load_local_state();
        local.system_path = normalized
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        save_local_state(&local)
    }

    /// Explicitly open the detected external RTSS UI when triggered by the user.
    ///
    /// Never invoked automatically during startup, settings edits, or game launch.
    pub fn open_rtss_ui(&self) -> Result<()> {
        self.rtss().open_rtss_ui()
    }

    /// Explicitly download, SHA-256 verify, install into Windows' standard
    /// Program Files directory via UAC, and start external RTSS when no RTSS
    /// installation exists on the machine.
    pub async fn install_external_rtss(
        &self,
        cancel: CancellationToken,
        progress: ProgressSink,
        on_stage: Arc<dyn Fn(installer::RtssInstallStage) + Send + Sync>,
    ) -> Result<String> {
        installer::install_external_rtss(&cancel, &progress, on_stage.as_ref()).await
    }

    pub(crate) fn emit_rtss_notice(&self, notice: RtssSessionNotice) {
        let (key, fallback) = match notice {
            RtssSessionNotice::Sandboxed => (
                "shell.notice.rtss_sandboxed",
                "Performance HUD (RTSS) cannot attach to games running inside the isolated Windows Sandbox account.",
            ),
            RtssSessionNotice::ElevationBlocked => (
                "shell.notice.rtss_elevation_blocked",
                "External RTSS is running as administrator and blocked Irori's HUD slot.",
            ),
            RtssSessionNotice::GameElevationMismatch => (
                "shell.notice.rtss_game_elevation_mismatch",
                "HUD unavailable for this elevated game. Start RTSS as administrator outside Irori to overlay elevated games.",
            ),
        };
        self.bus
            .notice(Notice::new(NoticeLevel::Warning, fallback).keys(key, None, &[]));
    }

    /// End an active Windows RTSS session cleanly off the async runtime.
    pub(crate) async fn end_rtss_session(&self, id: &GameId) {
        if !cfg!(target_os = "windows") {
            return;
        }
        let rtss = self.rtss().clone();
        let id_rtss = id.clone();
        if let Err(e) = self
            .spawn_blocking(move || rtss.end_session(&id_rtss))
            .await
        {
            tracing::warn!("ending RTSS session: {e}");
        }
    }

    /// Register a launched Windows game session with the external RTSS shared
    /// memory worker (if RTSS is already running and writable). Never spawns
    /// `RTSS.exe` or writes RTSS profile files.
    pub(crate) async fn prepare_rtss_for_launch(
        &self,
        id: &GameId,
        title: &str,
        app: &AppSettings,
        settings: &GameSettings,
        sandboxed: bool,
    ) {
        if !cfg!(target_os = "windows") || self.is_isolated() {
            return;
        }
        let rtss = self.rtss().clone();
        let id = id.clone();
        let title = title.to_string();
        let app = app.clone();
        let settings = settings.clone();
        let notice = irori_core::task::spawn_blocking(move || {
            rtss.begin_session(&id, &title, 0, &app, &settings, sandboxed)
        })
        .await
        .ok()
        .flatten();
        if let Some(n) = notice {
            self.emit_rtss_notice(n);
        }
    }

    /// Record the spawned game PID and emit a non-intrusive notice when an
    /// elevated game cannot be hooked by standard-privilege RTSS.
    pub(crate) fn on_rtss_session_pid(&self, id: &GameId, pid: u32) {
        if !cfg!(target_os = "windows") || self.is_isolated() {
            return;
        }
        if let Some(notice) = self.rtss().set_session_pid(id, pid) {
            self.emit_rtss_notice(notice);
        }
    }
}

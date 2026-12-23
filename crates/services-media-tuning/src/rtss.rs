//! [`irori_services::Backend`] entry points for the Windows RTSS Performance HUD and FPS limiter service.

use anyhow::Result;
use irori_core::github_releases::CheckKind;
use irori_core::install::{ProgressSink, ignore_progress};
use irori_core::process::CancellationToken;
use irori_core::{
    AppSettings, GameId, GameSettings, Notice, NoticeLevel, RtssLimiterOptions, RtssSource,
};
pub use irori_rtss::*;

use crate::Svc;

use irori_rtss::hardware_windows::{WindowsHudEnv, detect_windows_hud_env};
use irori_rtss::installer::{
    fetch_latest_release, has_pending_update, install_managed_rtss, is_auto_update_check_due,
    is_valid_rtss_dir, load_local_state, managed_dir, save_local_state, uninstall_managed_rtss,
};

impl Svc {
    /// Current Windows RTSS installation/runtime snapshot.
    pub fn rtss_status(&self) -> RtssStatusSnapshot {
        let app = self.settings.app();
        self.rtss().status(&app)
    }

    /// Current fine-grained managed RTSS installation stage.
    pub fn rtss_install_stage(&self) -> irori_rtss::installer::RtssInstallStage {
        irori_rtss::installer::current_install_stage()
    }

    /// Cached Windows hardware environment for `HudPanel` and `HudPreview`.
    pub fn windows_hud_env(&self) -> WindowsHudEnv {
        detect_windows_hud_env().clone()
    }

    /// Apply updated RTSS frame pacing and wait-precision options live.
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

    /// Update the machine-local custom system RTSS path (`state/rtss-install.json`).
    pub fn set_rtss_custom_system_path(&self, path: String) -> Result<()> {
        let mut local = load_local_state();
        local.system_path = path;
        save_local_state(&local)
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

    /// Start RTSS synchronously before spawning a Windows game so the 64-bit
    /// hook loader is ready before the game creates its D3D/Vulkan swapchain.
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
        if let Some(msg) = notice {
            self.bus.notice(Notice::new(NoticeLevel::Warning, msg));
        }
    }

    /// If the user enables HUD or an FPS cap while a Windows game is already
    /// running and RTSS wasn't started yet, start RTSS now and inform the user
    /// that some games require a restart for the overlay to appear.
    pub(crate) async fn ensure_rtss_started_mid_game(&self) {
        if !cfg!(target_os = "windows") || self.is_isolated() || self.rtss().has_active_session() {
            return;
        }
        let running = self.running_games();
        let Some(first_id) = running.into_iter().next() else {
            return;
        };
        let app = self.settings.app();
        let settings = self.settings.game(&first_id);
        let title = self
            .game(&first_id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| first_id.app_name.to_string());
        self.prepare_rtss_for_launch(&first_id, &title, &app, &settings, false)
            .await;
        if self.rtss().has_active_session() {
            self.bus.notice(Notice::new(
                NoticeLevel::Info,
                "RTSS started. Some games need a restart for the overlay to appear.",
            ));
        }
    }

    /// Download and install (or update) Irori's managed portable RTSS copy.
    pub async fn install_or_update_rtss(
        &self,
        cancel: CancellationToken,
        progress: ProgressSink,
    ) -> Result<String> {
        if !self.running_games().is_empty() {
            anyhow::bail!("Close running games before installing or updating RTSS");
        }
        self.rtss().shutdown();
        let ver = install_managed_rtss(&cancel, &progress).await?;
        self.settings.update_app(|app| {
            app.hud.rtss.source = RtssSource::Managed;
        });
        Ok(ver)
    }

    /// Remove Irori's managed RTSS folder safely.
    pub async fn uninstall_managed_rtss(&self) -> Result<()> {
        if !self.running_games().is_empty() {
            anyhow::bail!("Close running games before removing RTSS");
        }
        self.rtss().shutdown();
        let app = self.settings.app();
        uninstall_managed_rtss(&app).await
    }

    /// Check the official WinGet manifest for a newer RTSS release.
    pub async fn check_rtss_update(&self, kind: CheckKind) -> Result<Option<String>> {
        let Some(asset) = fetch_latest_release(kind).await? else {
            return Ok(None);
        };
        let local = load_local_state();
        if irori_core::hud::is_newer_version(&local.installed_version, &asset.version) {
            Ok(Some(asset.version))
        } else {
            Ok(None)
        }
    }

    /// Background startup check: silently updates managed RTSS once per day
    /// when `auto_update` is enabled and no game is currently running.
    pub(crate) fn spawn_rtss_auto_update_if_due(&self) {
        if !cfg!(target_os = "windows") || self.is_isolated() {
            return;
        }
        let b = self.clone();
        self.spawn(async move {
            let app = b.settings.app();
            if app.hud.rtss.source != RtssSource::Managed || !app.hud.rtss.auto_update {
                return;
            }
            if !is_valid_rtss_dir(&managed_dir()) {
                return;
            }
            let local = load_local_state();
            if !is_auto_update_check_due(&local) && !has_pending_update(&local) {
                return;
            }
            if !b.is_online() {
                return;
            }
            match b.check_rtss_update(CheckKind::Automatic).await {
                Ok(Some(new_ver)) => {
                    if !b.running_games().is_empty() {
                        tracing::info!(
                            version = %new_ver,
                            "RTSS update available; deferring until games exit"
                        );
                        return;
                    }
                    tracing::info!(version = %new_ver, "auto-updating managed RTSS in background");
                    let cancel = CancellationToken::new();
                    match install_managed_rtss(&cancel, &ignore_progress()).await {
                        Ok(installed) => {
                            tracing::info!(version = %installed, "managed RTSS updated silently");
                            b.bus.notice(Notice::new(
                                NoticeLevel::Info,
                                format!("RTSS updated to {installed}"),
                            ));
                        }
                        Err(err) => {
                            tracing::warn!("managed RTSS auto-update failed: {err:#}");
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::debug!("RTSS automatic update check skipped: {err:#}");
                }
            }
        });
    }
}

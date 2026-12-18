//! [`Backend`] entry points and benchmark CSV export for the Windows RTSS service.

use std::path::PathBuf;

use anyhow::Result;
use irori_core::github_releases::CheckKind;
use irori_core::hud::sanitize_game_id_for_filename;
use irori_core::install::{ProgressSink, ignore_progress};
use irori_core::process::CancellationToken;
use irori_core::{
    AppSettings, GameId, GameSettings, MangoHudProfile, Notice, NoticeLevel, Paths,
    RtssLimiterOptions, RtssSource, ThemeHudColors, json_store,
};
use irori_runtime::hud::mangohud_conf::resolve_palette_colors;
use irori_runtime::hud::rtss_cfg::{
    DEFAULT_RTSS_FONT_FACE, DEFAULT_RTSS_FONT_WEIGHT, font_scale_to_font_height,
    font_scale_to_zoom_ratio, parse_rtss_argb_u32, resolve_rtss_position,
};
use irori_runtime::hud::rtss_csv::{BenchmarkHeader, render_benchmark_csv};

use crate::Backend;

use super::hardware_windows::{WindowsHudEnv, detect_windows_hud_env};
use super::installer::{
    fetch_latest_release, has_pending_update, install_managed_rtss, is_auto_update_check_due,
    is_valid_rtss_dir, load_local_state, managed_dir, resolve_active_rtss_dir, save_local_state,
    uninstall_managed_rtss,
};
use super::shared_memory::RtssLiveProfileProps;
use super::{BenchmarkSession, RtssService, RtssStatusSnapshot};

impl RtssService {
    pub(crate) fn set_session_pid(&self, id: &GameId, pid: u32) {
        if let Some(sess) = self.inner.lock().sessions.get_mut(id) {
            sess.pid = pid;
        }
    }

    pub(crate) fn has_active_session(&self) -> bool {
        !self.inner.lock().sessions.is_empty()
    }

    pub(super) fn update_limiter_live(
        &self,
        id: Option<&GameId>,
        app: &AppSettings,
        limiter: RtssLimiterOptions,
    ) {
        let (dir, profile, fps, hidden, viewport) = {
            let mut st = self.inner.lock();
            let mut target = None;
            match id {
                Some(gid) => {
                    if let Some(sess) = st.sessions.get_mut(gid) {
                        sess.limiter = limiter;
                        target = Some((sess.profile.clone(), sess.fps_limit, sess.hidden));
                    }
                }
                None => {
                    for sess in st.sessions.values_mut() {
                        sess.limiter = limiter;
                        target = Some((sess.profile.clone(), sess.fps_limit, sess.hidden));
                    }
                }
            }
            let (p, f, h) = target.unwrap_or_else(|| {
                let cap = Self::effective_fps_cap(&app.game, &app.hud.mangohud);
                (app.hud.mangohud.clone(), cap, app.hud.mangohud.no_display)
            });
            let dir = st.active_rtss_dir.clone().or_else(|| {
                resolve_active_rtss_dir(&app.hud.rtss, &load_local_state()).map(|(d, _)| d)
            });
            (dir, p, f, h, st.last_viewport)
        };
        if let Some(dir) = dir.as_deref() {
            self.apply_profile_props_now(dir, &profile, fps, limiter, hidden, viewport);
        }
    }
}

pub(super) fn build_live_props(
    profile: &MangoHudProfile,
    theme: Option<&ThemeHudColors>,
    fps_limit: Option<u32>,
    limiter: RtssLimiterOptions,
    hidden: bool,
    viewport: (u32, u32),
) -> RtssLiveProfileProps {
    let pos = resolve_rtss_position(
        profile.position,
        profile.hud_no_margin,
        viewport.0,
        viewport.1,
        260,
        140,
    );
    let colors = resolve_palette_colors(profile, theme).unwrap_or_default();
    let has_fill = profile.background_alpha > 0.01;
    RtssLiveProfileProps {
        fps_limit: fps_limit.unwrap_or(0),
        sync_limiter: limiter.pacing.as_rtss_value(),
        position_x: pos.x,
        position_y: pos.y,
        zoom_ratio: font_scale_to_zoom_ratio(profile.font_scale),
        enable_osd: !hidden,
        enable_fill: has_fill,
        fill_color: parse_rtss_argb_u32(&colors.background_color, profile.background_alpha),
        base_color: parse_rtss_argb_u32(&colors.text_color, profile.alpha),
        enable_bgnd: !has_fill,
        font_height: font_scale_to_font_height(profile.font_scale),
        font_weight: DEFAULT_RTSS_FONT_WEIGHT,
        font_face: DEFAULT_RTSS_FONT_FACE,
    }
}

pub(super) fn flush_benchmark_csv(bench: BenchmarkSession) {
    if bench.rows.is_empty() {
        return;
    }
    let dir = if !bench.output_folder.trim().is_empty() {
        PathBuf::from(bench.output_folder.trim())
    } else {
        Paths::get().benchmarks_dir()
    };
    let env = detect_windows_hud_env();
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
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
        ram_kb: sys.total_memory() / 1024,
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

impl Backend {
    /// Current Windows RTSS installation/runtime snapshot.
    pub fn rtss_status(&self) -> RtssStatusSnapshot {
        let app = self.settings.app();
        self.rtss.status(&app)
    }

    /// Current fine-grained managed RTSS installation stage.
    pub fn rtss_install_stage(&self) -> super::installer::RtssInstallStage {
        super::installer::current_install_stage()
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
        let rtss = self.rtss.clone();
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
        let rtss = self.rtss.clone();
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
        app: &std::sync::Arc<AppSettings>,
        settings: &GameSettings,
        sandboxed: bool,
    ) {
        if !cfg!(target_os = "windows") || self.isolated {
            return;
        }
        let rtss = self.rtss.clone();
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
        if !cfg!(target_os = "windows") || self.isolated || self.rtss.has_active_session() {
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
        if self.rtss.has_active_session() {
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
        self.rtss.shutdown();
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
        self.rtss.shutdown();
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
        if !cfg!(target_os = "windows") || self.isolated {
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

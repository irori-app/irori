//! Helper methods and benchmark CSV export for [`RtssService`].

use std::path::PathBuf;

use irori_core::hud::sanitize_game_id_for_filename;
use irori_core::{
    AppSettings, GameId, MangoHudProfile, Paths, RtssLimiterOptions, ThemeHudColors, json_store,
};
use irori_runtime::hud::mangohud_conf::resolve_palette_colors;
use irori_runtime::hud::rtss_cfg::{
    DEFAULT_RTSS_FONT_FACE, DEFAULT_RTSS_FONT_WEIGHT, font_scale_to_font_height,
    font_scale_to_zoom_ratio, parse_rtss_argb_u32, resolve_rtss_position,
};
use irori_runtime::hud::rtss_csv::{BenchmarkHeader, render_benchmark_csv};

use crate::hardware_windows::detect_windows_hud_env;
use crate::installer::{load_local_state, resolve_active_rtss_dir};
use crate::shared_memory::RtssLiveProfileProps;
use crate::{BenchmarkSession, RtssService};

impl RtssService {
    /// Update the active game's process ID once known.
    pub fn set_session_pid(&self, id: &GameId, pid: u32) {
        if let Some(sess) = self.inner.lock().sessions.get_mut(id) {
            sess.pid = pid;
        }
    }

    /// Whether any RTSS session is currently active.
    pub fn has_active_session(&self) -> bool {
        !self.inner.lock().sessions.is_empty()
    }

    /// Push updated RTSS frame pacing and wait-precision options live.
    pub fn update_limiter_live(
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

pub(crate) fn build_live_props(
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

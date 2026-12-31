//! Per-session live Gamescope X11 atom coordinator (strictly `pub(crate)`).
//!
//! - Inside an outer Gamescope session (`in_gamescope_session()`), applies
//!   per-game live Gamescope tuning (FPS cap, refresh rate, scaling filter,
//!   sharpness, HDR, VRR, and Anatase 2x frame generation + flow scale) at
//!   launch and restores the pre-launch compositor state on game exit.
//! - Outside an outer Gamescope session, when a game runs inside a nested
//!   Gamescope wrapper with `enable_frame_gen` enabled, runs a cancellable
//!   bounded backoff (at most 6 probes, zero idle polling) to enable Anatase
//!   frame-generation atoms once the child XWayland root is ready.

use std::time::Duration;

use irori_core::CancellationToken;
use irori_platform::gamescope_atoms::{
    GamescopeLiveState, GamescopeLiveUpdate, GamescopeScalingFilter, MAX_SHARPNESS,
};
use irori_settings_schema::GamescopeSettings;

use crate::Backend;

/// Bounded probe schedule for nested Gamescope XWayland startup (max 6 probes).
const NESTED_FG_BACKOFF_MS: [u64; 6] = [250, 400, 600, 800, 1000, 1200];

/// Map a Gamescope settings `upscale_method` token to a live scaling filter.
pub(crate) fn scaling_filter_from_setting(
    method: &str,
    sgsr_supported: bool,
) -> Option<GamescopeScalingFilter> {
    match method.trim().to_ascii_lowercase().as_str() {
        "fsr" => Some(GamescopeScalingFilter::Fsr),
        "nis" => Some(GamescopeScalingFilter::Nis),
        "sgsr" if sgsr_supported => Some(GamescopeScalingFilter::Sgsr),
        "sgsr" => Some(GamescopeScalingFilter::Fsr),
        "integer" | "pixel" => Some(GamescopeScalingFilter::Pixel),
        "nearest" => Some(GamescopeScalingFilter::Nearest),
        "linear" => Some(GamescopeScalingFilter::Linear),
        _ => None,
    }
}

/// Pure launch-time [`GamescopeLiveUpdate`] builder for an active outer
/// Gamescope session. Returns `None` when no atom needs to be modified.
pub(crate) fn build_launch_live_update(
    gs: &GamescopeSettings,
    live: &GamescopeLiveState,
) -> Option<GamescopeLiveUpdate> {
    if !live.available {
        return None;
    }
    let mut update = GamescopeLiveUpdate::default();
    let mut any = false;

    if gs.enable_limiter
        && let Ok(cap) = gs.fps_limiter.trim().parse::<u32>()
    {
        update.fps_limit = Some(cap);
        any = true;
    }
    if let Some(hz) = gs.parsed_refresh_rate() {
        update.dynamic_refresh = Some(hz);
        any = true;
    }
    if gs.enable_upscaling
        && let Some(filter) = scaling_filter_from_setting(&gs.upscale_method, live.sgsr_supported)
    {
        update.scaling_filter = Some(filter);
        any = true;
        if filter.supports_sharpness()
            && let Ok(sharp) = gs.sharpness.trim().parse::<u32>()
        {
            update.scaling_sharpness = Some(sharp.min(MAX_SHARPNESS));
        }
    }
    if gs.enable_hdr {
        update.hdr_enabled = Some(true);
        any = true;
    }
    if gs.enable_adaptive_sync {
        update.vrr_enabled = Some(true);
        any = true;
    }
    if live.frame_gen_supported && gs.enable_frame_gen {
        update.frame_gen_enabled = Some(true);
        update.frame_gen_flow_scale = Some(gs.frame_gen_flow_scale());
        any = true;
    }

    any.then_some(update)
}

/// Build the minimal restore update that reverts only the atoms touched by
/// `applied` back to their pre-launch values in `before`.
pub(crate) fn build_restore_update(
    applied: &GamescopeLiveUpdate,
    before: &GamescopeLiveState,
) -> GamescopeLiveUpdate {
    GamescopeLiveUpdate {
        fps_limit: applied.fps_limit.map(|_| before.fps_limit),
        dynamic_refresh: applied
            .dynamic_refresh
            .and_then(|_| before.dynamic_refresh.or(Some(0))),
        scaling_filter: applied.scaling_filter.map(|_| before.scaling_filter),
        scaling_sharpness: applied.scaling_sharpness.map(|_| before.scaling_sharpness),
        allow_tearing: applied.allow_tearing.map(|_| before.allow_tearing),
        hdr_enabled: applied.hdr_enabled.and(before.hdr_enabled),
        vrr_enabled: applied.vrr_enabled.and(before.vrr_enabled),
        frame_gen_enabled: applied.frame_gen_enabled.map(|_| before.frame_gen_enabled),
        frame_gen_flow_scale: applied
            .frame_gen_flow_scale
            .and(before.frame_gen_flow_scale),
    }
}

/// Per-session guard that restores outer Gamescope atoms on exit or cancels a
/// bounded nested Gamescope frame-generation probe task.
pub(crate) struct GamescopeLiveSessionGuard {
    backend: Backend,
    restore: Option<GamescopeLiveUpdate>,
    nested_cancel: Option<CancellationToken>,
    nested_task: Option<irori_core::task::TaskHandle<()>>,
}

impl GamescopeLiveSessionGuard {
    /// Start live Gamescope coordination for a newly spawned game session.
    pub(crate) async fn start_for_session(
        backend: &Backend,
        pid: u32,
        gs: &GamescopeSettings,
    ) -> Option<Self> {
        if !cfg!(target_os = "linux") || backend.isolated {
            return None;
        }
        if irori_core::platform::in_gamescope_session() {
            let gs_clone = gs.clone();
            let restore = backend
                .spawn_blocking(move || {
                    let before = irori_platform::gamescope_atoms::probe_live_state(None);
                    let update = build_launch_live_update(&gs_clone, &before)?;
                    match irori_platform::gamescope_atoms::apply_live_update(None, update.clone()) {
                        Ok(_) => Some(build_restore_update(&update, &before)),
                        Err(err) => {
                            tracing::debug!(?err, "applying outer Gamescope launch atoms failed");
                            None
                        }
                    }
                })
                .await
                .ok()
                .flatten();
            return restore.map(|r| Self {
                backend: backend.clone(),
                restore: Some(r),
                nested_cancel: None,
                nested_task: None,
            });
        }
        if gs.is_enabled() && gs.enable_frame_gen && pid != 0 {
            let cancel = CancellationToken::new();
            let flow_scale = gs.frame_gen_flow_scale();
            let token = cancel.clone();
            let b = backend.clone();
            let task = backend.spawn(async move {
                for delay_ms in NESTED_FG_BACKOFF_MS {
                    tokio::select! {
                        () = token.cancelled() => return,
                        () = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
                    }
                    let applied = b
                        .spawn_blocking(move || {
                            let state =
                                irori_platform::gamescope_atoms::probe_live_state(Some(pid));
                            if !state.available {
                                return None;
                            }
                            if !state.frame_gen_supported {
                                return Some(false);
                            }
                            let update = GamescopeLiveUpdate {
                                frame_gen_enabled: Some(true),
                                frame_gen_flow_scale: Some(flow_scale),
                                ..Default::default()
                            };
                            if let Err(err) = irori_platform::gamescope_atoms::apply_live_update(
                                Some(pid),
                                update,
                            ) {
                                tracing::debug!(
                                    ?err,
                                    "applying nested Anatase frame-gen atoms failed"
                                );
                            }
                            Some(true)
                        })
                        .await
                        .ok()
                        .flatten();
                    if applied.is_some() {
                        return;
                    }
                }
            });
            return Some(Self {
                backend: backend.clone(),
                restore: None,
                nested_cancel: Some(cancel),
                nested_task: Some(task),
            });
        }
        None
    }

    /// Restore pre-launch outer Gamescope atoms or cancel the nested probe task.
    pub(crate) async fn stop(mut self) {
        if let Some(cancel) = self.nested_cancel.take() {
            cancel.cancel();
        }
        if let Some(task) = self.nested_task.take()
            && let Err(err) = task.await
        {
            tracing::debug!(?err, "nested Anatase probe task join ended");
        }
        if let Some(restore) = self.restore.take()
            && let Err(err) = self
                .backend
                .spawn_blocking(move || {
                    if let Err(err) =
                        irori_platform::gamescope_atoms::apply_live_update(None, restore)
                    {
                        tracing::debug!(?err, "restoring outer Gamescope atoms on exit failed");
                    }
                })
                .await
        {
            tracing::debug!(?err, "outer Gamescope restore task join ended");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_update_and_restore_respect_anatase_capabilities() {
        let gs = GamescopeSettings {
            enabled: Some(true),
            enable_limiter: true,
            fps_limiter: "45".into(),
            refresh_rate: "90".into(),
            enable_upscaling: true,
            upscale_method: "sgsr".into(),
            sharpness: "8".into(),
            enable_hdr: true,
            enable_adaptive_sync: true,
            enable_frame_gen: true,
            frame_gen_quality: 7,
            ..Default::default()
        };

        let before_anatase = GamescopeLiveState {
            available: true,
            display: Some(":0".into()),
            fps_limit: 0,
            dynamic_refresh: Some(60),
            scaling_filter: GamescopeScalingFilter::Linear,
            scaling_sharpness: 5,
            hdr_enabled: Some(false),
            vrr_enabled: Some(false),
            frame_gen_supported: true,
            sgsr_supported: true,
            frame_gen_enabled: false,
            frame_gen_flow_scale: Some(75),
            ..Default::default()
        };
        let update = build_launch_live_update(&gs, &before_anatase).unwrap();
        assert_eq!(update.fps_limit, Some(45));
        assert_eq!(update.dynamic_refresh, Some(90));
        assert_eq!(update.scaling_filter, Some(GamescopeScalingFilter::Sgsr));
        assert_eq!(update.scaling_sharpness, Some(8));
        assert_eq!(update.hdr_enabled, Some(true));
        assert_eq!(update.vrr_enabled, Some(true));
        assert_eq!(update.frame_gen_enabled, Some(true));
        assert_eq!(update.frame_gen_flow_scale, Some(70));

        let restore = build_restore_update(&update, &before_anatase);
        assert_eq!(restore.fps_limit, Some(0));
        assert_eq!(restore.dynamic_refresh, Some(60));
        assert_eq!(restore.scaling_filter, Some(GamescopeScalingFilter::Linear));
        assert_eq!(restore.scaling_sharpness, Some(5));
        assert_eq!(restore.hdr_enabled, Some(false));
        assert_eq!(restore.vrr_enabled, Some(false));
        assert_eq!(restore.frame_gen_enabled, Some(false));
        assert_eq!(restore.frame_gen_flow_scale, Some(75));

        // On mainline Gamescope, SGSR falls back to FSR and frame_gen atoms are omitted.
        let before_mainline = GamescopeLiveState {
            available: true,
            frame_gen_supported: false,
            sgsr_supported: false,
            ..Default::default()
        };
        let mainline_update = build_launch_live_update(&gs, &before_mainline).unwrap();
        assert_eq!(
            mainline_update.scaling_filter,
            Some(GamescopeScalingFilter::Fsr)
        );
        assert_eq!(mainline_update.frame_gen_enabled, None);
        assert_eq!(mainline_update.frame_gen_flow_scale, None);
    }
}

//! Per-session live Gamescope X11 atom coordinator (strictly `pub(crate)`).
//!
//! Inside an outer Gamescope session (`in_gamescope_session()`), applies
//! per-game live Gamescope tuning (FPS cap, refresh rate, scaling filter,
//! sharpness, HDR, and VRR) at launch and restores the pre-launch compositor
//! state on game exit.

use irori_platform::gamescope_atoms::{
    GamescopeLiveState, GamescopeLiveUpdate, GamescopeScalingFilter, MAX_SHARPNESS,
};
use irori_settings_schema::GamescopeSettings;

use crate::Backend;

/// Map a Gamescope settings `upscale_method` token to a live scaling filter.
pub(crate) fn scaling_filter_from_setting(method: &str) -> Option<GamescopeScalingFilter> {
    match method.trim().to_ascii_lowercase().as_str() {
        "fsr" => Some(GamescopeScalingFilter::Fsr),
        "nis" => Some(GamescopeScalingFilter::Nis),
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
        && let Some(filter) = scaling_filter_from_setting(&gs.upscale_method)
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
    }
}

/// Per-session guard that restores outer Gamescope atoms on game exit.
pub(crate) struct GamescopeLiveSessionGuard {
    backend: Backend,
    restore: Option<GamescopeLiveUpdate>,
}

impl GamescopeLiveSessionGuard {
    /// Start live Gamescope coordination for a newly spawned game session.
    pub(crate) async fn start_for_session(
        backend: &Backend,
        gs: &GamescopeSettings,
    ) -> Option<Self> {
        if !cfg!(target_os = "linux")
            || backend.isolated
            || !irori_core::platform::in_gamescope_session()
        {
            return None;
        }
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
            .flatten()?;
        Some(Self {
            backend: backend.clone(),
            restore: Some(restore),
        })
    }

    /// Restore pre-launch outer Gamescope atoms.
    pub(crate) async fn stop(mut self) {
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
    fn launch_update_and_restore_apply_and_revert_mainline_atoms() {
        let gs = GamescopeSettings {
            enabled: Some(true),
            enable_limiter: true,
            fps_limiter: "45".into(),
            refresh_rate: "90".into(),
            enable_upscaling: true,
            upscale_method: "fsr".into(),
            sharpness: "8".into(),
            enable_hdr: true,
            enable_adaptive_sync: true,
            ..Default::default()
        };

        let before = GamescopeLiveState {
            available: true,
            display: Some(":0".into()),
            fps_limit: 0,
            dynamic_refresh: Some(60),
            scaling_filter: GamescopeScalingFilter::Linear,
            scaling_sharpness: 5,
            hdr_enabled: Some(false),
            vrr_enabled: Some(false),
            ..Default::default()
        };
        let update = build_launch_live_update(&gs, &before).unwrap();
        assert_eq!(update.fps_limit, Some(45));
        assert_eq!(update.dynamic_refresh, Some(90));
        assert_eq!(update.scaling_filter, Some(GamescopeScalingFilter::Fsr));
        assert_eq!(update.scaling_sharpness, Some(8));
        assert_eq!(update.hdr_enabled, Some(true));
        assert_eq!(update.vrr_enabled, Some(true));

        let restore = build_restore_update(&update, &before);
        assert_eq!(restore.fps_limit, Some(0));
        assert_eq!(restore.dynamic_refresh, Some(60));
        assert_eq!(restore.scaling_filter, Some(GamescopeScalingFilter::Linear));
        assert_eq!(restore.scaling_sharpness, Some(5));
        assert_eq!(restore.hdr_enabled, Some(false));
        assert_eq!(restore.vrr_enabled, Some(false));
    }
}

//! Live Gamescope and Anatase X11 atom drawer rows, steppers, and relaxed
//! read-back confirmation for the in-game overlay drawer.

use gpui_kit::assets::IconName;
use gpui_kit::{Context, SharedString};
use irori_services::gamescope_atoms::{
    GamescopeFrameGenFeedback, GamescopeLiveState, GamescopeLiveUpdate, MAX_SHARPNESS,
    flow_scale_to_quality, quality_to_flow_scale,
};
use irori_ui::i18n::{t, t_args};
use irori_ui_dialogs::perf::perf_domain::{GAMESCOPE_REFRESH_RATES, fps_cap_options, step_slice};

use super::OverlayDrawerView;
use super::perf_pane::fps_limit_label;
use super::rows::DrawerRowSpec;
use super::state::{DrawerItem, DrawerRow};

/// Build the ordered list of live Gamescope / Anatase rows for `state`.
pub(super) fn push_gamescope_live_rows(state: &GamescopeLiveState, items: &mut Vec<DrawerItem>) {
    if !state.available {
        return;
    }
    items.push(DrawerItem::plain(DrawerRow::GsRefreshRate));
    items.push(DrawerItem::plain(DrawerRow::GsScalingFilter));
    if state.scaling_filter.supports_sharpness() {
        items.push(DrawerItem::plain(DrawerRow::GsSharpness));
    }
    items.push(DrawerItem::plain(DrawerRow::GsAllowTearing));
    if state.hdr_enabled.is_some() {
        items.push(DrawerItem::plain(DrawerRow::GsHdr));
    }
    if state.frame_gen_supported {
        items.push(DrawerItem::plain(DrawerRow::GsFrameGen));
        if state.frame_gen_enabled {
            items.push(DrawerItem::plain(DrawerRow::GsFrameGenQuality));
        }
    }
}

/// Confirm that a live Gamescope update landed on the expected X11 display.
///
/// `dynamic_refresh` and `hdr_enabled` use relaxed confirmation because panels
/// may clamp refresh rates to the nearest supported mode or decline HDR on
/// non-HDR outputs without indicating a broken X11 connection.
pub(super) fn confirm_gamescope_live_update(
    display: Option<&str>,
    update: &GamescopeLiveUpdate,
    live: &GamescopeLiveState,
) -> bool {
    live.available
        && live.display.as_deref() == display
        && update.fps_limit.is_none_or(|v| v == live.fps_limit)
        && update
            .scaling_filter
            .is_none_or(|v| v == live.scaling_filter)
        && update
            .scaling_sharpness
            .is_none_or(|v| v == live.scaling_sharpness)
        && update.allow_tearing.is_none_or(|v| v == live.allow_tearing)
        && update
            .frame_gen_enabled
            .is_none_or(|v| v == live.frame_gen_enabled)
        && update
            .frame_gen_flow_scale
            .is_none_or(|v| live.frame_gen_flow_scale.is_none_or(|got| got == v))
}

fn refresh_rate_options(current: Option<u32>) -> Vec<Option<u32>> {
    let mut opts = GAMESCOPE_REFRESH_RATES.to_vec();
    if let Some(hz) = current.filter(|&v| v > 0)
        && !opts.contains(&Some(hz))
    {
        opts.push(Some(hz));
        opts.sort_by_key(|o| o.unwrap_or(0));
    }
    opts
}

fn refresh_label(hz: Option<u32>) -> SharedString {
    match hz {
        Some(v) if v > 0 => format!("{v} Hz").into(),
        _ => t("bigpicture.perf.auto"),
    }
}

fn frame_gen_status_label(live: &GamescopeLiveState) -> SharedString {
    if !live.frame_gen_enabled {
        return t("bigpicture.toggle.off");
    }
    match live.frame_gen_feedback {
        Some(GamescopeFrameGenFeedback::Active) => t("bigpicture.overlay.drawer.gs_fg_active"),
        Some(GamescopeFrameGenFeedback::WarmingUp) => t("bigpicture.overlay.drawer.gs_fg_warming"),
        Some(GamescopeFrameGenFeedback::DeadlineMiss) => {
            t("bigpicture.overlay.drawer.gs_fg_deadline_miss")
        }
        Some(
            GamescopeFrameGenFeedback::UnsupportedFormat
            | GamescopeFrameGenFeedback::UnsupportedGpu,
        ) => t("bigpicture.overlay.drawer.gs_fg_unsupported"),
        _ => t("bigpicture.toggle.on"),
    }
}

fn quality_label(flow_scale: Option<u32>) -> SharedString {
    let q = flow_scale_to_quality(flow_scale.unwrap_or(80));
    let pct = quality_to_flow_scale(q);
    t_args(
        "bigpicture.overlay.drawer.gs_fg_quality_value",
        &[("quality", &q.to_string()), ("percent", &pct.to_string())],
    )
}

impl OverlayDrawerView {
    pub(super) fn gamescope_row_spec(&self, row: &DrawerRow) -> Option<DrawerRowSpec> {
        use IconName as I;
        let live = &self.gamescope_live;
        Some(match row {
            DrawerRow::GsFpsLimit => DrawerRowSpec::stepper(
                "ov-gs-fps-limit",
                I::Gauge,
                t("bigpicture.overlay.drawer.gs_fps_limit"),
                fps_limit_label(Some(live.fps_limit).filter(|&v| v > 0)),
            ),
            DrawerRow::GsRefreshRate => DrawerRowSpec::stepper(
                "ov-gs-refresh-rate",
                I::Monitor,
                t("bigpicture.overlay.drawer.gs_refresh_rate"),
                refresh_label(live.dynamic_refresh),
            ),
            DrawerRow::GsScalingFilter => DrawerRowSpec::stepper(
                "ov-gs-scaling",
                I::Scaling,
                t("bigpicture.overlay.drawer.gs_scaling"),
                SharedString::new_static(live.scaling_filter.label()),
            ),
            DrawerRow::GsSharpness => DrawerRowSpec::stepper(
                "ov-gs-sharpness",
                I::SlidersHorizontal,
                t("bigpicture.overlay.drawer.gs_sharpness"),
                SharedString::from(format!("{}", live.scaling_sharpness)),
            ),
            DrawerRow::GsAllowTearing => DrawerRowSpec::toggle(
                "ov-gs-tearing",
                I::Zap,
                t("bigpicture.overlay.drawer.gs_tearing"),
                live.allow_tearing,
            ),
            DrawerRow::GsHdr => DrawerRowSpec::toggle(
                "ov-gs-hdr",
                I::Sun,
                SharedString::new_static("HDR"),
                live.hdr_enabled.unwrap_or(false),
            ),
            DrawerRow::GsFrameGen => DrawerRowSpec::stepper(
                "ov-gs-frame-gen",
                I::Sparkles,
                t("bigpicture.overlay.drawer.gs_frame_gen"),
                frame_gen_status_label(live),
            ),
            DrawerRow::GsFrameGenQuality => DrawerRowSpec::stepper(
                "ov-gs-frame-gen-quality",
                I::SlidersHorizontal,
                t("bigpicture.overlay.drawer.gs_frame_gen_quality"),
                quality_label(live.frame_gen_flow_scale),
            ),
            _ => return None,
        })
    }

    pub(super) fn step_gamescope_row(
        &mut self,
        row: &DrawerRow,
        step: isize,
        cx: &mut Context<Self>,
    ) -> bool {
        let update = match row {
            DrawerRow::GsFpsLimit => {
                let current = Some(self.gamescope_live.fps_limit).filter(|&fps| fps != 0);
                let next = step_slice(&fps_cap_options(current), current, step).unwrap_or_default();
                GamescopeLiveUpdate {
                    fps_limit: Some(next),
                    ..Default::default()
                }
            }
            DrawerRow::GsRefreshRate => {
                let cur = self.gamescope_live.dynamic_refresh.filter(|&v| v > 0);
                let opts = refresh_rate_options(cur);
                let next = step_slice(&opts, cur, step).unwrap_or(0);
                GamescopeLiveUpdate {
                    dynamic_refresh: Some(next),
                    ..Default::default()
                }
            }
            DrawerRow::GsScalingFilter => {
                let next = self
                    .gamescope_live
                    .scaling_filter
                    .step_for(step, self.gamescope_live.sgsr_supported);
                GamescopeLiveUpdate {
                    scaling_filter: Some(next),
                    ..Default::default()
                }
            }
            DrawerRow::GsSharpness => {
                let cur = self.gamescope_live.scaling_sharpness as i32;
                let next =
                    (cur + if step > 0 { 1 } else { -1 }).clamp(0, MAX_SHARPNESS as i32) as u32;
                GamescopeLiveUpdate {
                    scaling_sharpness: Some(next),
                    ..Default::default()
                }
            }
            DrawerRow::GsAllowTearing => GamescopeLiveUpdate {
                allow_tearing: Some(!self.gamescope_live.allow_tearing),
                ..Default::default()
            },
            DrawerRow::GsHdr => GamescopeLiveUpdate {
                hdr_enabled: Some(!self.gamescope_live.hdr_enabled.unwrap_or(false)),
                ..Default::default()
            },
            DrawerRow::GsFrameGen => {
                if !self.gamescope_live.frame_gen_supported {
                    return true;
                }
                GamescopeLiveUpdate {
                    frame_gen_enabled: Some(!self.gamescope_live.frame_gen_enabled),
                    ..Default::default()
                }
            }
            DrawerRow::GsFrameGenQuality => {
                if !self.gamescope_live.frame_gen_supported {
                    return true;
                }
                let cur_q =
                    flow_scale_to_quality(self.gamescope_live.frame_gen_flow_scale.unwrap_or(80))
                        as i32;
                let next_q = (cur_q + if step > 0 { 1 } else { -1 }).clamp(1, 10) as u8;
                GamescopeLiveUpdate {
                    frame_gen_flow_scale: Some(quality_to_flow_scale(next_q)),
                    ..Default::default()
                }
            }
            _ => return false,
        };
        self.apply_gamescope_live_update(update, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_services::gamescope_atoms::GamescopeScalingFilter;

    #[test]
    fn mainline_gamescope_hides_anatase_frame_gen_rows() {
        let state = GamescopeLiveState {
            available: true,
            display: Some(":1".into()),
            scaling_filter: GamescopeScalingFilter::Fsr,
            hdr_enabled: Some(false),
            frame_gen_supported: false,
            frame_gen_enabled: false,
            ..Default::default()
        };
        let mut items = Vec::new();
        push_gamescope_live_rows(&state, &mut items);
        let rows: Vec<_> = items.into_iter().map(|i| i.row).collect();
        assert!(rows.contains(&DrawerRow::GsRefreshRate));
        assert!(rows.contains(&DrawerRow::GsScalingFilter));
        assert!(rows.contains(&DrawerRow::GsSharpness));
        assert!(rows.contains(&DrawerRow::GsHdr));
        assert!(!rows.contains(&DrawerRow::GsFrameGen));
        assert!(!rows.contains(&DrawerRow::GsFrameGenQuality));
    }

    #[test]
    fn anatase_gamescope_shows_frame_gen_and_quality_when_active() {
        let mut state = GamescopeLiveState {
            available: true,
            display: Some(":1".into()),
            scaling_filter: GamescopeScalingFilter::Sgsr,
            frame_gen_supported: true,
            sgsr_supported: true,
            frame_gen_enabled: false,
            ..Default::default()
        };
        let mut off_items = Vec::new();
        push_gamescope_live_rows(&state, &mut off_items);
        let off_rows: Vec<_> = off_items.into_iter().map(|i| i.row).collect();
        assert!(off_rows.contains(&DrawerRow::GsSharpness));
        assert!(off_rows.contains(&DrawerRow::GsFrameGen));
        assert!(!off_rows.contains(&DrawerRow::GsFrameGenQuality));

        state.frame_gen_enabled = true;
        let mut on_items = Vec::new();
        push_gamescope_live_rows(&state, &mut on_items);
        let on_rows: Vec<_> = on_items.into_iter().map(|i| i.row).collect();
        assert!(on_rows.contains(&DrawerRow::GsFrameGenQuality));
    }

    #[test]
    fn relaxed_confirmation_accepts_clamped_refresh_and_declined_hdr() {
        let live = GamescopeLiveState {
            available: true,
            display: Some(":1".into()),
            dynamic_refresh: Some(60),
            hdr_enabled: Some(false),
            frame_gen_supported: true,
            frame_gen_enabled: true,
            frame_gen_flow_scale: Some(80),
            ..Default::default()
        };
        // Requested 90 Hz -> display clamped to 60 Hz; requested HDR true -> panel declined.
        let update = GamescopeLiveUpdate {
            dynamic_refresh: Some(90),
            hdr_enabled: Some(true),
            frame_gen_enabled: Some(true),
            frame_gen_flow_scale: Some(80),
            ..Default::default()
        };
        assert!(confirm_gamescope_live_update(Some(":1"), &update, &live));

        // Deterministic mismatch (frame_gen_enabled differs) still fails confirmation.
        let bad = GamescopeLiveUpdate {
            frame_gen_enabled: Some(false),
            ..Default::default()
        };
        assert!(!confirm_gamescope_live_update(Some(":1"), &bad, &live));
    }
}

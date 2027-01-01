//! Live Gamescope X11 atom drawer rows, steppers, and relaxed read-back
//! confirmation for the in-game overlay drawer.

use gpui_kit::assets::IconName;
use gpui_kit::{Context, SharedString};
use irori_services::gamescope_atoms::{GamescopeLiveState, GamescopeLiveUpdate, MAX_SHARPNESS};
use irori_ui::i18n::t;
use irori_ui_dialogs::perf::perf_domain::{GAMESCOPE_REFRESH_RATES, fps_cap_options, step_slice};

use super::OverlayDrawerView;
use super::perf_pane::fps_limit_label;
use super::rows::DrawerRowSpec;
use super::state::{DrawerItem, DrawerRow};

/// Build the ordered list of live Gamescope rows for `state`.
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
                let next = self.gamescope_live.scaling_filter.step(step);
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
    fn gamescope_rows_include_refresh_sharpness_and_hdr_when_exposed() {
        let state = GamescopeLiveState {
            available: true,
            display: Some(":1".into()),
            scaling_filter: GamescopeScalingFilter::Fsr,
            hdr_enabled: Some(false),
            ..Default::default()
        };
        let mut items = Vec::new();
        push_gamescope_live_rows(&state, &mut items);
        let rows: Vec<_> = items.into_iter().map(|i| i.row).collect();
        assert!(rows.contains(&DrawerRow::GsRefreshRate));
        assert!(rows.contains(&DrawerRow::GsScalingFilter));
        assert!(rows.contains(&DrawerRow::GsSharpness));
        assert!(rows.contains(&DrawerRow::GsAllowTearing));
        assert!(rows.contains(&DrawerRow::GsHdr));
    }

    #[test]
    fn relaxed_confirmation_accepts_clamped_refresh_and_declined_hdr() {
        let live = GamescopeLiveState {
            available: true,
            display: Some(":1".into()),
            fps_limit: 60,
            dynamic_refresh: Some(60),
            hdr_enabled: Some(false),
            ..Default::default()
        };
        // Requested 90 Hz -> display clamped to 60 Hz; requested HDR true -> panel declined.
        let update = GamescopeLiveUpdate {
            fps_limit: Some(60),
            dynamic_refresh: Some(90),
            hdr_enabled: Some(true),
            ..Default::default()
        };
        assert!(confirm_gamescope_live_update(Some(":1"), &update, &live));

        // Deterministic mismatch (fps_limit differs) still fails confirmation.
        let bad = GamescopeLiveUpdate {
            fps_limit: Some(45),
            ..Default::default()
        };
        assert!(!confirm_gamescope_live_update(Some(":1"), &bad, &live));
    }
}

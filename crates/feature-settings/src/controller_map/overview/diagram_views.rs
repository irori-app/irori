//! Navigation controller diagram for `Overview` (`Big Picture` and `Overlay open`).

use gpui_kit::{AnyElement, Context, ElementId};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::drawing::{self, Part, Shape};
use irori_bigpicture::gamepad::{ControllerKind, PadButton};

use super::super::{ButtonMapPanel, Job};

use super::diagram_stage::*;
use super::*;

impl ButtonMapPanel {
    /// Purely visual Big Picture controller diagram with hover-synchronized
    /// dotted callouts.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_nav_diagram(
        &mut self,
        rows: &'static [NavBindingRow],
        top_label_key: &'static str,
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        live: &irori_bigpicture::gamepad::LivePadSnapshot,
        compact_stage: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(shown);
        let active_hover = self.resolved_overview_hover(rows, map, actual);
        let mut lit_parts: Vec<Part> = vec![
            Part::Button(PadButton::Select),
            Part::Button(PadButton::Start),
        ];
        let mut left_items: Vec<(f32, NavBindingRow, Part, (f32, f32))> = Vec::new();
        let mut right_items: Vec<(f32, NavBindingRow, Part, (f32, f32))> = Vec::new();

        for &row in rows {
            match row.job {
                Job::Move => {
                    lit_parts.push(Part::LeftStick);
                    lit_parts.push(Part::Button(PadButton::DPadUp));
                    let (ux, uy) = drawing::spot(shape, Part::Button(PadButton::DPadUp));
                    let (_, dy) = drawing::spot(shape, Part::Button(PadButton::DPadDown));
                    let spot = (ux, (uy + dy) * 0.5);
                    left_items.push((spot.1, row, Part::Button(PadButton::DPadLeft), spot));
                }
                Job::Input(input) => {
                    if let Some(btn) = map.button_for(input, actual) {
                        let part = Part::Button(btn);
                        lit_parts.push(part);
                        let spot = drawing::spot(shape, part);
                        if spot.0 < 0.50 {
                            left_items.push((spot.1, row, part, spot));
                        } else {
                            right_items.push((spot.1, row, part, spot));
                        }
                    }
                }
            }
        }

        irori_core::util::sort_by(&mut left_items, |a, b| a.0.total_cmp(&b.0));
        irori_core::util::sort_by(&mut right_items, |a, b| a.0.total_cmp(&b.0));

        let mut active_parts: Vec<Part> = Vec::new();
        match active_hover {
            Some(HoveredShortcut::SwitchTop) => {
                active_parts.push(Part::Button(PadButton::Select));
                active_parts.push(Part::Button(PadButton::Start));
            }
            Some(HoveredShortcut::Nav(Job::Move)) => {
                active_parts.push(Part::LeftStick);
                active_parts.push(Part::Button(PadButton::DPadUp));
            }
            Some(HoveredShortcut::Nav(Job::Input(input))) => {
                if let Some(btn) = map.button_for(input, actual) {
                    active_parts.push(Part::Button(btn));
                }
            }
            None => {}
        }

        let mut connectors: Vec<ConnectorLine> = Vec::new();
        let (sx_sel, sy_sel) = drawing::spot(shape, Part::Button(PadButton::Select));
        let (sx_sta, sy_sta) = drawing::spot(shape, Part::Button(PadButton::Start));
        let mid_x = SVG_X_REM + ((sx_sel + sx_sta) * 0.5) * SVG_W_REM;
        let mid_y = SVG_Y_REM + ((sy_sel + sy_sta) * 0.5) * SVG_H_REM - 0.55;
        let top_pill_x = (STAGE_W_REM - TOP_PILL_W_REM) * 0.5;
        connectors.push(ConnectorLine {
            from: (mid_x, mid_y),
            to: (mid_x, TOP_PILL_Y_REM + PILL_H_REM),
            elbow_x: None,
            active: active_hover == Some(HoveredShortcut::SwitchTop),
            dimmed: false,
        });

        let stage_h = stage_height_for_pills(left_items.len().max(right_items.len()));
        let left_desired: Vec<f32> = left_items
            .iter()
            .map(|(sy, ..)| SVG_Y_REM + sy * SVG_H_REM)
            .collect();
        let left_tops = arrange_pill_tops(&left_desired, SVG_Y_REM + 0.15, stage_h - 0.15);

        let right_desired: Vec<f32> = right_items
            .iter()
            .map(|(sy, ..)| SVG_Y_REM + sy * SVG_H_REM)
            .collect();
        let right_tops = arrange_pill_tops(&right_desired, SVG_Y_REM + 0.15, stage_h - 0.15);

        for (idx, (_, row, part, (sx, sy))) in left_items.iter().enumerate() {
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let from = button_perimeter_point(*part, center, -1.0, 0.0);
            let pill_cy = left_tops[idx] + PILL_H_REM * 0.5;
            let elbow_x = (SVG_X_REM - 0.5 - idx as f32 * 0.28).max(PILL_W_REM + 0.35);
            connectors.push(ConnectorLine {
                from,
                to: (PILL_W_REM, pill_cy),
                elbow_x: Some(elbow_x),
                active: active_hover == Some(HoveredShortcut::Nav(row.job)),
                dimmed: false,
            });
        }

        for (idx, (_, row, part, (sx, sy))) in right_items.iter().enumerate() {
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let from = button_perimeter_point(*part, center, 1.0, 0.0);
            let pill_cy = right_tops[idx] + PILL_H_REM * 0.5;
            let elbow_x =
                (SVG_X_REM + SVG_W_REM + 0.5 + idx as f32 * 0.28).min(RIGHT_PILL_X_REM - 0.35);
            connectors.push(ConnectorLine {
                from,
                to: (RIGHT_PILL_X_REM, pill_cy),
                elbow_x: Some(elbow_x),
                active: active_hover == Some(HoveredShortcut::Nav(row.job)),
                dimmed: false,
            });
        }

        let svg_layer = self.render_clean_svg(shape, shown, &lit_parts, &active_parts, live, cx);
        if compact_stage {
            return self.render_compact_stage(
                svg_layer,
                "overview-nav-guide",
                top_label_key,
                active_hover,
                shown,
                cx,
            );
        }
        let connector_canvas = self.render_connector_canvas(connectors, cx);
        let top_pill = self.render_top_switch_pill(
            "overview-nav-guide",
            top_pill_x,
            top_label_key,
            active_hover,
            shown,
            cx,
        );

        let mut pills: Vec<AnyElement> = vec![top_pill];
        for (idx, (_, row, ..)) in left_items.into_iter().enumerate() {
            pills.push(self.render_nav_callout_pill(
                ElementId::Name(format!("overview-nav-left-{idx}").into()),
                0.0,
                left_tops[idx],
                row,
                active_hover,
                false,
                map,
                actual,
                shown,
                cx,
            ));
        }
        for (idx, (_, row, ..)) in right_items.into_iter().enumerate() {
            pills.push(self.render_nav_callout_pill(
                ElementId::Name(format!("overview-nav-right-{idx}").into()),
                RIGHT_PILL_X_REM,
                right_tops[idx],
                row,
                active_hover,
                false,
                map,
                actual,
                shown,
                cx,
            ));
        }

        self.wrap_centered_stage(stage_h, svg_layer, connector_canvas, pills)
    }
}

//! Navigation controller diagram for `Settings -> Controller -> Overview`:
//! dynamically buckets and Y-sorts all Big Picture navigation actions (including
//! fixed `LT`/`RT` collection triggers) with family-aware leader line routing.

use gpui_kit::{AnyElement, Context, ElementId, Styled as _, rems};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::drawing::{self, Part, Shape};
use irori_bigpicture::gamepad::{ControllerKind, PadButton};

use super::super::{ButtonMapPanel, Job};

use super::diagram_stage::*;
use super::*;

/// Effective Y anchor used to sort and place right-side cards so every routed
/// corridor (`Start` below `A` on Xbox, `Start` above `North` on Nintendo, and
/// `West` through the `East`/`South` gap) lands strictly in vertical order.
fn effective_sort_y(shape: Shape, part: Part, spot_y: f32) -> f32 {
    match (shape, part) {
        (Shape::Offset, Part::Button(PadButton::Start)) => 0.596,
        (Shape::Nintendo, Part::Button(PadButton::Start)) => 0.256,
        (_, Part::Button(PadButton::West)) => spot_y + 0.048,
        _ => spot_y,
    }
}

/// Build chamfered connector waypoints from button perimeter `from` to card edge
/// `to`, avoiding face buttons and thumbsticks on `Start` and `West`.
fn build_connector_points(
    metrics: StageMetrics,
    shape: Shape,
    part: Part,
    is_left: bool,
    idx: usize,
    from: (f32, f32),
    to: (f32, f32),
) -> Vec<(f32, f32)> {
    let knee_pad = (metrics.stage_w * 0.018).clamp(0.90, 1.80);
    if !is_left {
        match part {
            Part::Button(PadButton::Start) => match shape {
                Shape::Offset => {
                    // Clean corridor between X, RS well, and below A on Xbox.
                    let p1 = (
                        metrics.svg_x + 0.662 * metrics.svg_w,
                        metrics.svg_y + 0.506 * metrics.svg_h,
                    );
                    let p2 = (
                        metrics.svg_x + 0.710 * metrics.svg_w,
                        metrics.svg_y + 0.596 * metrics.svg_h,
                    );
                    let knee = (to.0 - knee_pad, to.1);
                    return vec![from, p1, p2, knee, to];
                }
                Shape::Nintendo => {
                    // Clean upper-right gap between RB and North on Switch Pro.
                    let p1 = (
                        metrics.svg_x + 0.655 * metrics.svg_w,
                        metrics.svg_y + 0.256 * metrics.svg_h,
                    );
                    let knee = (to.0 - knee_pad, to.1);
                    return vec![from, p1, knee, to];
                }
                Shape::PlayStation => {}
            },
            Part::Button(PadButton::West) => {
                // Exit West through the center of the face diamond and out through
                // the open gap between East and South, staying horizontal above South
                // before chamfering down near the right cards so West never crosses South.
                let (nx, _) = drawing::spot(shape, Part::Button(PadButton::North));
                let (ex, ey) = drawing::spot(shape, Part::Button(PadButton::East));
                let (_, sy) = drawing::spot(shape, Part::Button(PadButton::South));
                let p1 = (
                    metrics.svg_x + (nx + 0.004) * metrics.svg_w,
                    metrics.svg_y + (ey + 0.006) * metrics.svg_h,
                );
                let p2 = (
                    metrics.svg_x + (ex - 0.008) * metrics.svg_w,
                    metrics.svg_y + (ey + (sy - ey) * 0.64) * metrics.svg_h,
                );
                let kx = to.0 - knee_pad;
                let dy = (to.1 - p2.1).abs();
                let mx = (kx - (dy * 0.45).min((kx - p2.0).max(0.0) * 0.55)).max(p2.0);
                return vec![from, p1, p2, (mx, p2.1), (kx, to.1), to];
            }
            Part::Button(PadButton::South) => {
                // Chamfer South downward right off its bottom-right rim so it stays
                // strictly below West's upper horizontal run and above Start's lower corridor.
                let dy = to.1 - from.1;
                if dy.abs() < 0.25 {
                    return vec![from, to];
                }
                let diag_dx = (dy.abs() * 0.55).min((to.0 - from.0 - knee_pad).max(0.0));
                let kx = from.0 + diag_dx;
                return vec![from, (kx, to.1), to];
            }
            _ => {}
        }
    }
    let dy = to.1 - from.1;
    if dy.abs() < 0.25 {
        return vec![from, to];
    }
    let knee_dist = knee_pad + (idx % 3) as f32 * 0.30;
    let kx = if is_left {
        to.0 + knee_dist
    } else {
        to.0 - knee_dist
    };
    let diag_dx = (dy.abs() * 0.50).min((from.0 - kx).abs() * 0.45);
    let mx = if is_left { kx + diag_dx } else { kx - diag_dx };
    vec![from, (mx, from.1), (kx, to.1), to]
}

struct PlacedNavBinding {
    row: NavBindingRow,
    part: Part,
    spot: (f32, f32),
    sort_y: f32,
}

impl ButtonMapPanel {
    /// Interactive Big Picture controller diagram with dynamically sorted
    /// clickable binding cards and zero-crossing leader lines.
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
        metrics: StageMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(shown);
        let active_hover = self.resolved_overview_hover(rows, map, actual);
        let mut lit_parts: Vec<Part> = vec![
            Part::Button(PadButton::Select),
            Part::Button(PadButton::Start),
        ];
        let mut left_items: Vec<PlacedNavBinding> = Vec::new();
        let mut right_items: Vec<PlacedNavBinding> = Vec::new();

        for &row in rows {
            match row.job {
                Job::Move => {
                    lit_parts.push(Part::LeftStick);
                    lit_parts.push(Part::Button(PadButton::DPadUp));
                    let (ux, uy) = drawing::spot(shape, Part::Button(PadButton::DPadUp));
                    let (_, dy) = drawing::spot(shape, Part::Button(PadButton::DPadDown));
                    let spot = (ux, (uy + dy) * 0.5);
                    left_items.push(PlacedNavBinding {
                        row,
                        part: Part::Button(PadButton::DPadLeft),
                        spot,
                        sort_y: spot.1,
                    });
                }
                Job::Input(input) => {
                    if let Some(btn) = map.button_for(input, actual) {
                        let part = Part::Button(btn);
                        lit_parts.push(part);
                        let spot = drawing::spot(shape, part);
                        let sort_y = if spot.0 < 0.50 {
                            spot.1
                        } else {
                            effective_sort_y(shape, part, spot.1)
                        };
                        let item = PlacedNavBinding {
                            row,
                            part,
                            spot,
                            sort_y,
                        };
                        if spot.0 < 0.50 {
                            left_items.push(item);
                        } else {
                            right_items.push(item);
                        }
                    }
                }
            }
        }

        // Dynamic Y-sort (breaking equal-Y ties cleanly) prevents crossing leader lines
        // across Xbox, PlayStation, Nintendo, and custom Confirm/Back swaps.
        irori_core::util::sort_by(&mut left_items, |a, b| {
            a.sort_y
                .total_cmp(&b.sort_y)
                .then_with(|| b.spot.0.total_cmp(&a.spot.0))
        });
        irori_core::util::sort_by(&mut right_items, |a, b| {
            a.sort_y
                .total_cmp(&b.sort_y)
                .then_with(|| b.spot.0.total_cmp(&a.spot.0))
        });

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

        let (svg_w, svg_h) = if compact_stage {
            let cw = metrics.svg_w.min(22.0);
            (cw, cw * drawing::HEIGHT / drawing::WIDTH)
        } else {
            (metrics.svg_w, metrics.svg_h)
        };
        let svg_layer = self.render_clean_svg(
            shape,
            shown,
            svg_w,
            svg_h,
            &lit_parts,
            &active_parts,
            live,
            cx,
        );
        if compact_stage {
            let mut compact_cards: Vec<AnyElement> =
                Vec::with_capacity(left_items.len() + right_items.len());
            for (idx, item) in left_items.into_iter().chain(right_items).enumerate() {
                let row = item.row;
                let debug_id = format!("overview-nav-card-{}", row.id);
                compact_cards.push(
                    self.render_nav_binding_card(
                        ElementId::Name(format!("overview-nav-compact-{idx}").into()),
                        debug_id,
                        row,
                        2.35,
                        active_hover,
                        map,
                        actual,
                        shown,
                        cx,
                    )
                    .flex_1()
                    .min_w(rems(13.0))
                    .into_any_element(),
                );
            }
            return self.render_compact_stage(
                svg_layer,
                "overview-nav-guide",
                top_label_key,
                compact_cards,
                active_hover,
                shown,
                cx,
            );
        }

        let mut connectors: Vec<ConnectorLine> = Vec::new();
        let (sx_sel, sy_sel) = drawing::spot(shape, Part::Button(PadButton::Select));
        let (sx_sta, sy_sta) = drawing::spot(shape, Part::Button(PadButton::Start));
        let mid_x = metrics.svg_x + ((sx_sel + sx_sta) * 0.5) * metrics.svg_w;
        let mid_y = metrics.svg_y + ((sy_sel + sy_sta) * 0.5) * metrics.svg_h - 0.65;
        let top_pill_x = (metrics.stage_w - metrics.top_pill_w) * 0.5;
        let top_pill_h = if metrics.pill_h >= 2.65 { 2.35 } else { 2.0 };
        connectors.push(ConnectorLine {
            points: vec![(mid_x, mid_y), (mid_x, metrics.top_pill_y + top_pill_h)],
            active: active_hover == Some(HoveredShortcut::SwitchTop),
            dashed: true,
        });

        let stage_h = stage_height_for_pills(metrics, left_items.len().max(right_items.len()));
        let left_desired: Vec<f32> = left_items
            .iter()
            .map(|item| metrics.svg_y + item.sort_y * metrics.svg_h)
            .collect();
        let left_tops = arrange_pill_tops(
            &left_desired,
            metrics.pill_h,
            metrics.svg_y + 0.15,
            stage_h - 0.15,
        );

        let right_desired: Vec<f32> = right_items
            .iter()
            .map(|item| metrics.svg_y + item.sort_y * metrics.svg_h)
            .collect();
        let right_tops = arrange_pill_tops(
            &right_desired,
            metrics.pill_h,
            metrics.svg_y + 0.15,
            stage_h - 0.15,
        );

        for (idx, item) in left_items.iter().enumerate() {
            let (sx, sy) = item.spot;
            let center = (
                metrics.svg_x + sx * metrics.svg_w,
                metrics.svg_y + sy * metrics.svg_h,
            );
            let from = button_perimeter_point(shape, item.part, center, -1.0, metrics.svg_w);
            let pill_cy =
                left_tops.get(idx).copied().unwrap_or(metrics.svg_y) + metrics.pill_h * 0.5;
            connectors.push(ConnectorLine {
                points: build_connector_points(
                    metrics,
                    shape,
                    item.part,
                    true,
                    idx,
                    from,
                    (metrics.pill_w, pill_cy),
                ),
                active: active_hover == Some(HoveredShortcut::Nav(item.row.job)),
                dashed: false,
            });
        }

        for (idx, item) in right_items.iter().enumerate() {
            let (sx, sy) = item.spot;
            let center = (
                metrics.svg_x + sx * metrics.svg_w,
                metrics.svg_y + sy * metrics.svg_h,
            );
            let from = button_perimeter_point(shape, item.part, center, 1.0, metrics.svg_w);
            let pill_cy =
                right_tops.get(idx).copied().unwrap_or(metrics.svg_y) + metrics.pill_h * 0.5;
            connectors.push(ConnectorLine {
                points: build_connector_points(
                    metrics,
                    shape,
                    item.part,
                    false,
                    idx,
                    from,
                    (metrics.right_pill_x, pill_cy),
                ),
                active: active_hover == Some(HoveredShortcut::Nav(item.row.job)),
                dashed: false,
            });
        }

        let connector_canvas = self.render_connector_canvas(connectors, cx);
        let top_pill = self.render_top_switch_pill(
            "overview-nav-guide",
            top_pill_x,
            metrics,
            top_label_key,
            active_hover,
            shown,
            cx,
        );

        let mut pills: Vec<AnyElement> = vec![top_pill];
        for (idx, item) in left_items.into_iter().enumerate() {
            let top = left_tops.get(idx).copied().unwrap_or(metrics.svg_y);
            let debug_id = format!("overview-nav-card-{}", item.row.id);
            pills.push(self.render_nav_callout_pill(
                ElementId::Name(format!("overview-nav-left-{idx}").into()),
                debug_id,
                0.0,
                top,
                metrics,
                item.row,
                active_hover,
                map,
                actual,
                shown,
                cx,
            ));
        }
        for (idx, item) in right_items.into_iter().enumerate() {
            let top = right_tops.get(idx).copied().unwrap_or(metrics.svg_y);
            let debug_id = format!("overview-nav-card-{}", item.row.id);
            pills.push(self.render_nav_callout_pill(
                ElementId::Name(format!("overview-nav-right-{idx}").into()),
                debug_id,
                metrics.right_pill_x,
                top,
                metrics,
                item.row,
                active_hover,
                map,
                actual,
                shown,
                cx,
            ));
        }

        self.wrap_centered_stage(metrics, stage_h, svg_layer, connector_canvas, pills)
    }
}

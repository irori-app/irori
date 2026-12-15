//! Precision callout connector geometry, clickable hover-synced binding cards,
//! and studio SVG stage for `Settings -> Controller -> Overview`.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    PathBuilder, StatefulInteractiveElement as _, Styled as _, canvas, div, img, point, px, rems,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::drawing::{Colours, Part, Shape};
use irori_bigpicture::gamepad::{ControllerKind, PadButton};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::{hairline_color, hairline_strong};

use crate::appearance::hex;
use crate::widgets::{CAPSULE_RADIUS, info_tip_icon, neutral_pill_tag};

use super::super::calibrate::RumbleSide;
use super::super::stage::OverlaySpec;
use super::super::{ButtonMapPanel, Job};

use super::*;

/// One precision polyline drawn over the diagram connecting a button edge to its card (in rem).
#[derive(Clone)]
pub(super) struct ConnectorLine {
    /// Ordered stage waypoints in rem, starting at the button perimeter and ending at the card edge.
    pub(super) points: Vec<(f32, f32)>,
    /// Whether this connector is highlighted (hovered or actively being edited).
    pub(super) active: bool,
    /// Dashed style used for the top switch-chord vertical guide at rest.
    pub(super) dashed: bool,
}

/// Offset a connector start point from button center toward its card edge so
/// leader lines never cover button labels or cross over sibling controls.
pub(super) fn button_perimeter_point(
    shape: Shape,
    part: Part,
    center: (f32, f32),
    dx_sign: f32,
    svg_w_rem: f32,
) -> (f32, f32) {
    let s = svg_w_rem / 24.4;
    let (ox, oy) = match part {
        Part::Button(PadButton::LeftTrigger | PadButton::RightTrigger) => (dx_sign * 1.65, -0.04),
        Part::Button(PadButton::LeftShoulder | PadButton::RightShoulder) => (dx_sign * 2.02, 0.0),
        Part::Button(PadButton::Guide) => (0.0, -0.82),
        Part::Button(
            PadButton::DPadUp | PadButton::DPadDown | PadButton::DPadLeft | PadButton::DPadRight,
        ) => (dx_sign * 1.40, 0.0),
        Part::LeftStick | Part::RightStick => (dx_sign * 1.40, 0.0),
        Part::Button(PadButton::Start) => match shape {
            Shape::PlayStation => (0.42, -0.52),
            Shape::Nintendo => (0.52, -0.40),
            Shape::Offset => (0.34, 0.52),
        },
        Part::Button(PadButton::Select) => (-0.62, 0.0),
        Part::Button(PadButton::North) => (0.76, -0.32),
        Part::Button(PadButton::East) => (0.86, 0.0),
        Part::Button(PadButton::South) => (0.64, 0.52),
        Part::Button(PadButton::West) => (0.84, 0.0),
        _ => (dx_sign * 0.86, 0.0),
    };
    (center.0 + ox * s, center.1 + oy * s)
}

/// Paint a crisp polyline (solid or subtly dashed) with an optional soft glow
/// pass and a perimeter anchor dot at the button edge.
fn paint_connector_polyline(
    pts: &[(f32, f32)],
    color: Hsla,
    glow: Option<Hsla>,
    stroke_px: f32,
    dashed: bool,
    window: &mut gpui_kit::Window,
) {
    if pts.len() < 2 {
        return;
    }

    if let Some(glow_color) = glow {
        let mut gp = PathBuilder::stroke(px(stroke_px * 2.8));
        if let Some(&(x0, y0)) = pts.first() {
            gp.move_to(point(px(x0), px(y0)));
            for &(x, y) in &pts[1..] {
                gp.line_to(point(px(x), px(y)));
            }
            if let Ok(path) = gp.build() {
                window.paint_path(path, glow_color);
            }
        }
    }

    if dashed {
        const DASH: f32 = 3.0;
        const GAP: f32 = 3.6;
        const STEP: f32 = DASH + GAP;
        for seg in pts.windows(2) {
            let (x0, y0) = seg[0];
            let (x1, y1) = seg[1];
            let dx = x1 - x0;
            let dy = y1 - y0;
            let len = dx.hypot(dy);
            if len < 0.5 {
                continue;
            }
            let (ux, uy) = (dx / len, dy / len);
            let mut d = 0.0;
            while d < len {
                let end = (d + DASH).min(len);
                let mut pb = PathBuilder::stroke(px(stroke_px));
                pb.move_to(point(px(x0 + ux * d), px(y0 + uy * d)));
                pb.line_to(point(px(x0 + ux * end), px(y0 + uy * end)));
                if let Ok(path) = pb.build() {
                    window.paint_path(path, color);
                }
                d += STEP;
            }
        }
    } else if let Some(&(x0, y0)) = pts.first() {
        let mut pb = PathBuilder::stroke(px(stroke_px));
        pb.move_to(point(px(x0), px(y0)));
        for &(x, y) in &pts[1..] {
            pb.line_to(point(px(x), px(y)));
        }
        if let Ok(path) = pb.build() {
            window.paint_path(path, color);
        }
    }

    if let Some(&(sx, sy)) = pts.first() {
        let r = if glow.is_some() { 3.2 } else { 2.2 };
        let mut dot = PathBuilder::stroke(px(r * 2.0));
        dot.move_to(point(px(sx - 0.5), px(sy)));
        dot.line_to(point(px(sx + 0.5), px(sy)));
        if let Ok(path) = dot.build() {
            window.paint_path(path, color);
        }
    }
}

/// Minimum vertical stage height (in rem) needed so `max_side_pills` on either
/// side of the diagram never overlap.
pub(in crate::controller_map) fn stage_height_for_pills(
    metrics: StageMetrics,
    max_side_pills: usize,
) -> f32 {
    if max_side_pills == 0 {
        return metrics.stage_h;
    }
    let min_gap = metrics.pill_h + 0.34;
    let needed =
        metrics.svg_y + 0.25 + (max_side_pills.saturating_sub(1)) as f32 * min_gap + metrics.pill_h;
    metrics.stage_h.max(needed)
}

/// Lay out callout card `top` positions vertically without overlapping, staying
/// as close as possible to each button's natural Y coordinate.
pub(in crate::controller_map) fn arrange_pill_tops(
    desired_centers: &[f32],
    pill_h: f32,
    min_y: f32,
    max_y: f32,
) -> Vec<f32> {
    if desired_centers.is_empty() {
        return Vec::new();
    }
    let max_top = (max_y - pill_h).max(min_y);
    let n = desired_centers.len();
    let preferred_gap = pill_h + 0.36;
    let gap = if n > 1 {
        let max_even = (max_top - min_y) / (n - 1) as f32;
        preferred_gap.min(max_even).max(0.0)
    } else {
        preferred_gap
    };
    let mut tops: Vec<f32> = desired_centers
        .iter()
        .map(|&cy| (cy - pill_h * 0.5).clamp(min_y, max_top))
        .collect();
    for i in 1..n {
        if tops[i] < tops[i - 1] + gap {
            tops[i] = tops[i - 1] + gap;
        }
    }
    if tops[n - 1] > max_top {
        tops[n - 1] = max_top;
        for i in (0..n - 1).rev() {
            if tops[i] > tops[i + 1] - gap {
                tops[i] = (tops[i + 1] - gap).max(min_y);
            }
        }
    }
    tops
}

impl ButtonMapPanel {
    /// Interactive binding card for a Big Picture navigation action.
    /// Rebindable cards open the inline remap dock on click; fixed cards
    /// (`LT`/`RT`, `Move focus`) carry a subtle `Fixed` pill.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_nav_binding_card(
        &self,
        id: ElementId,
        debug_id: String,
        row: NavBindingRow,
        pill_h: f32,
        active_hover: Option<HoveredShortcut>,
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let theme = cx.theme();
        let (fg, muted_fg, primary, bg, radius) = (
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
            theme.radius,
        );
        let hairline = hairline_strong(cx);
        let shortcut_id = HoveredShortcut::Nav(row.job);
        let hovered = active_hover == Some(shortcut_id);
        let editing = matches!(
            (self.editing_nav_input, row.job),
            (Some(ed), Job::Input(inp)) if ed == inp
        );

        let badge: AnyElement = match row.job {
            Job::Input(input) => match map.button_for(input, actual) {
                Some(btn) => render_button_badge(btn, shown, cx),
                None => render_text_keycap("-", cx),
            },
            Job::Move => render_text_keycap("↑↓←→", cx),
        };

        let trailing: Option<AnyElement> = if row.fixed {
            Some(
                neutral_pill_tag(t("settings.controller_map.overview.fixed_tag"), cx)
                    .into_any_element(),
            )
        } else {
            row.tip_key.map(|tip| info_tip_icon(row.id, t(tip), cx))
        };

        let card_bg = if editing {
            bg.blend(primary.opacity(0.14))
        } else if hovered {
            bg.blend(primary.opacity(0.08))
        } else {
            bg.opacity(0.72)
        };
        let card_border = if editing {
            primary
        } else if hovered && !row.fixed {
            primary.opacity(0.55)
        } else {
            hairline
        };

        let large_card = pill_h >= 2.65;
        let mut card = div()
            .id(id)
            .debug_selector(move || debug_id.clone())
            .h(rems(pill_h))
            .when(large_card, |d| d.px_3().gap_2p5())
            .when(!large_card, |d| d.px_2p5().gap_2())
            .flex()
            .items_center()
            .rounded(radius)
            .bg(card_bg)
            .border_1()
            .border_color(card_border)
            .when(!row.fixed, |d| d.cursor_pointer().keyboard_focusable(cx))
            .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                if *is_hovered {
                    if this.hovered_shortcut != Some(shortcut_id) {
                        this.hovered_shortcut = Some(shortcut_id);
                        this.hovered_part = None;
                        cx.notify();
                    }
                } else if this.hovered_shortcut == Some(shortcut_id) {
                    this.hovered_shortcut = None;
                    cx.notify();
                }
            }))
            .child(badge)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(large_card, |d| d.text_sm())
                    .when(!large_card, |d| d.text_xs())
                    .font_semibold()
                    .text_color(if editing || hovered || !row.fixed {
                        fg
                    } else {
                        muted_fg
                    })
                    .truncate()
                    .child(t(row.label_key)),
            )
            .children(trailing);

        if !row.fixed
            && let Job::Input(input) = row.job
        {
            card = card.on_click(cx.listener(move |this, _, window, cx| {
                this.start_editing_nav(input, window, cx);
            }));
        }

        card
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_nav_callout_pill(
        &self,
        id: ElementId,
        debug_id: String,
        left_rem: f32,
        top_rem: f32,
        metrics: StageMetrics,
        row: NavBindingRow,
        active_hover: Option<HoveredShortcut>,
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_nav_binding_card(
            id,
            debug_id,
            row,
            metrics.pill_h,
            active_hover,
            map,
            actual,
            shown,
            cx,
        )
        .absolute()
        .left(rems(left_rem))
        .top(rems(top_rem))
        .w(rems(metrics.pill_w))
        .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_top_switch_pill(
        &self,
        id: &'static str,
        top_pill_x: f32,
        metrics: StageMetrics,
        label_key: &'static str,
        active_hover: Option<HoveredShortcut>,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (fg, muted_fg, primary, bg) = (
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
        );
        let border = hairline_strong(cx);
        let hovered = active_hover == Some(HoveredShortcut::SwitchTop);
        let large = metrics.pill_h >= 2.65;
        div()
            .id(id)
            .absolute()
            .left(rems(top_pill_x))
            .top(rems(metrics.top_pill_y))
            .w(rems(metrics.top_pill_w))
            .h(rems(if large { 2.35 } else { 2.0 }))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .rounded(CAPSULE_RADIUS)
            .bg(if hovered {
                bg.blend(primary.opacity(0.12))
            } else {
                bg.opacity(0.72)
            })
            .border_1()
            .border_color(if hovered { primary } else { border })
            .on_hover(cx.listener(|this, is_hovered: &bool, _, cx| {
                if *is_hovered {
                    if this.hovered_shortcut != Some(HoveredShortcut::SwitchTop) {
                        this.hovered_shortcut = Some(HoveredShortcut::SwitchTop);
                        this.hovered_part = None;
                        cx.notify();
                    }
                } else if this.hovered_shortcut == Some(HoveredShortcut::SwitchTop) {
                    this.hovered_shortcut = None;
                    cx.notify();
                }
            }))
            .child(render_text_keycap(select_start_label(shown), cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(large, |d| d.text_sm())
                    .when(!large, |d| d.text_xs())
                    .font_medium()
                    .text_color(if hovered { fg } else { muted_fg })
                    .truncate()
                    .child(t(label_key)),
            )
            .into_any_element()
    }

    /// Narrow-viewport stage (e.g. Steam Deck 1280x800 or 960x600): stacks the
    /// switch pill and centered controller SVG above a clean wrapping 2-column
    /// grid of the same clickable binding cards.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_compact_stage(
        &self,
        svg_layer: AnyElement,
        guide_id: &'static str,
        label_key: &'static str,
        cards: Vec<AnyElement>,
        active_hover: Option<HoveredShortcut>,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (fg, muted_fg, primary, bg) = (
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
        );
        let border = hairline_strong(cx);
        let hovered = active_hover == Some(HoveredShortcut::SwitchTop);
        let pill = h_flex()
            .id(guide_id)
            .px_3()
            .py_1()
            .gap_2()
            .items_center()
            .rounded(CAPSULE_RADIUS)
            .bg(if hovered {
                bg.blend(primary.opacity(0.12))
            } else {
                bg.opacity(0.72)
            })
            .border_1()
            .border_color(if hovered { primary } else { border })
            .on_hover(cx.listener(|this, is_hovered: &bool, _, cx| {
                if *is_hovered {
                    if this.hovered_shortcut != Some(HoveredShortcut::SwitchTop) {
                        this.hovered_shortcut = Some(HoveredShortcut::SwitchTop);
                        this.hovered_part = None;
                        cx.notify();
                    }
                } else if this.hovered_shortcut == Some(HoveredShortcut::SwitchTop) {
                    this.hovered_shortcut = None;
                    cx.notify();
                }
            }))
            .child(render_text_keycap(select_start_label(shown), cx))
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(if hovered { fg } else { muted_fg })
                    .child(t(label_key)),
            );

        let cards_grid = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap_2()
            .pt_1()
            .children(cards);

        v_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2p5()
            .py_1()
            .child(pill)
            .child(svg_layer)
            .child(cards_grid)
            .into_any_element()
    }

    pub(super) fn wrap_centered_stage(
        &self,
        metrics: StageMetrics,
        stage_h_rem: f32,
        svg_layer: AnyElement,
        connector_canvas: AnyElement,
        pills: Vec<AnyElement>,
    ) -> AnyElement {
        h_flex()
            .w_full()
            .min_w_0()
            .justify_center()
            .py_1()
            .child(
                div()
                    .relative()
                    .w(rems(metrics.stage_w))
                    .h(rems(stage_h_rem))
                    .flex_shrink_0()
                    .child(
                        div()
                            .absolute()
                            .left(rems(metrics.svg_x))
                            .top(rems(metrics.svg_y))
                            .child(svg_layer),
                    )
                    // Painted above the SVG so crisp leader lines reach each button edge cleanly.
                    .child(connector_canvas)
                    .children(pills),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_clean_svg(
        &mut self,
        shape: Shape,
        shown: ControllerKind,
        svg_w: f32,
        svg_h: f32,
        lit: &[Part],
        active: &[Part],
        live: &irori_bigpicture::gamepad::LivePadSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let studio_body = theme.secondary.blend(theme.foreground.opacity(0.095));
        let studio_outline = theme.border.blend(theme.foreground.opacity(0.24));
        let studio_part = theme.muted.blend(theme.foreground.opacity(0.055));
        let halo_outer = theme.foreground.opacity(0.026);
        let halo_inner = theme.primary.opacity(0.045);
        let colours = Colours {
            body: hex(studio_body),
            outline: hex(studio_outline),
            part: hex(studio_part),
            lit: hex(studio_body.blend(theme.primary.opacity(0.26))),
            lit_stroke: hex(studio_body.blend(theme.primary.opacity(0.74))),
            active: hex(theme.primary),
            ring: hex(theme.ring),
        };
        let cur_image = self.base_svg_image(shape, &colours, cx);
        let rumble = self.is_overview_rumbling().then_some(RumbleSide::Both);
        let spec = OverlaySpec {
            shape,
            shown,
            size: (svg_w, svg_h),
            lit,
            active,
            remapped_mask: 0,
            live,
            rumble,
        };
        let overlays = self.build_front_overlays(&spec, cx);
        div()
            .image_cache(self.images.clone())
            .relative()
            .w(rems(svg_w))
            .h(rems(svg_h))
            // Soft concentric studio backdrop behind the controller (zero blur cost).
            .child(
                div()
                    .absolute()
                    .left(rems(-svg_w * 0.08))
                    .top(rems(svg_h * 0.04))
                    .w(rems(svg_w * 1.16))
                    .h(rems(svg_h * 0.88))
                    .rounded_full()
                    .bg(halo_outer),
            )
            .child(
                div()
                    .absolute()
                    .left(rems(svg_w * 0.08))
                    .top(rems(svg_h * 0.14))
                    .w(rems(svg_w * 0.84))
                    .h(rems(svg_h * 0.66))
                    .rounded_full()
                    .bg(halo_inner),
            )
            .child(img(cur_image).size_full())
            .children(overlays)
            .into_any_element()
    }

    pub(super) fn render_connector_canvas(
        &self,
        connectors: Vec<ConnectorLine>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let base_color = theme.muted_foreground.opacity(0.46);
        let active_color = theme.primary;
        let glow_color = theme.primary.opacity(0.22);

        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let rem = f32::from(window.rem_size());
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                for line in &connectors {
                    let color = if line.active {
                        active_color
                    } else {
                        base_color
                    };
                    let stroke = if line.active { 2.0 } else { 1.25 };
                    let glow = line.active.then_some(glow_color);
                    let pts: Vec<(f32, f32)> = line
                        .points
                        .iter()
                        .map(|&(x, y)| (ox + x * rem, oy + y * rem))
                        .collect();
                    paint_connector_polyline(
                        &pts,
                        color,
                        glow,
                        stroke,
                        line.dashed && !line.active,
                        window,
                    );
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
        .into_any_element()
    }
}

/// Subtle horizontal hairline divider reused by the Overview dock/footer.
pub(super) fn stage_hairline_color(cx: &App) -> Hsla {
    hairline_color(cx)
}

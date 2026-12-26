//! Callout connector geometry, clickable hover-synced binding cards, and
//! studio SVG stage for `Settings -> Controller -> Overview`.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    PathBuilder, Stateful, StatefulInteractiveElement as _, Styled as _, canvas, div, img, point,
    px, rems,
};
use irori_ui::gamepad::PadButton as B;
use irori_ui::gamepad::bindings::ButtonMap;
use irori_ui::gamepad::drawing::{self, Part, Shape};
use irori_ui::gamepad::{ControllerKind, LivePadSnapshot};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::hairline_strong;
use irori_ui::theme::UiColors;

use irori_ui::controller_ui::render_text_keycap;
use irori_ui::settings_widgets::{CAPSULE_RADIUS, neutral_pill_tag};

use super::super::calibrate::RumbleSide;
use super::super::stage::OverlaySpec;
use super::super::{
    ButtonMapPanel, Job, card_box, col, studio_halo_backdrop, studio_svg_colours, wrap_row,
};

use super::*;

#[derive(Clone)]
struct ConnectorLine {
    points: Vec<(f32, f32)>,
    active: bool,
    dashed: bool,
}

#[derive(Clone, Copy)]
struct NavCtx<'a> {
    map: &'a ButtonMap,
    actual: ControllerKind,
    shown: ControllerKind,
    hover: Option<HoveredShortcut>,
}

struct PlacedNav {
    row: NavRow,
    part: Part,
    spot: (f32, f32),
    sort_y: f32,
}

fn button_perimeter_point(
    shape: Shape,
    part: Part,
    center: (f32, f32),
    dx: f32,
    svg_w: f32,
) -> (f32, f32) {
    let s = svg_w / 24.4;
    let (ox, oy) = match part {
        Part::Button(B::LeftTrigger | B::RightTrigger) => (dx * 1.65, -0.04),
        Part::Button(B::LeftShoulder | B::RightShoulder) => (dx * 2.02, 0.0),
        Part::Button(B::Guide) => (0.0, -0.82),
        Part::Button(B::DPadUp | B::DPadDown | B::DPadLeft | B::DPadRight)
        | Part::LeftStick
        | Part::RightStick => (dx * 1.40, 0.0),
        Part::Button(B::Start) => match shape {
            Shape::PlayStation => (0.42, -0.52),
            Shape::Nintendo | Shape::SteamController => (0.52, -0.40),
            Shape::Offset => (0.34, 0.52),
        },
        Part::Button(B::Select) => (-0.62, 0.0),
        Part::Button(B::North) => (0.76, -0.32),
        Part::Button(B::East) => (0.86, 0.0),
        Part::Button(B::South) => (0.64, 0.52),
        Part::Button(B::West) => (0.84, 0.0),
        _ => (dx * 0.86, 0.0),
    };
    (center.0 + ox * s, center.1 + oy * s)
}

fn effective_sort_y(shape: Shape, part: Part, spot_y: f32) -> f32 {
    match (shape, part) {
        (Shape::Offset, Part::Button(B::Start)) => 0.596,
        (Shape::Nintendo, Part::Button(B::Start)) => 0.256,
        (_, Part::Button(B::West)) => spot_y + 0.048,
        _ => spot_y,
    }
}

fn build_connector_points(
    m: StageMetrics,
    shape: Shape,
    part: Part,
    is_left: bool,
    idx: usize,
    from: (f32, f32),
    to: (f32, f32),
) -> Vec<(f32, f32)> {
    let knee_pad = (m.stage_w * 0.018).clamp(0.90, 1.80);
    let svg_pt = |fx: f32, fy: f32| (m.svg_x + fx * m.svg_w, m.svg_y + fy * m.svg_h);
    if !is_left {
        match (part, shape) {
            (Part::Button(B::Start), Shape::Offset) => {
                return vec![
                    from,
                    svg_pt(0.662, 0.506),
                    svg_pt(0.710, 0.596),
                    (to.0 - knee_pad, to.1),
                    to,
                ];
            }
            (Part::Button(B::Start), Shape::Nintendo) => {
                return vec![from, svg_pt(0.655, 0.256), (to.0 - knee_pad, to.1), to];
            }
            (Part::Button(B::West), _) => {
                let (nx, _) = drawing::spot(shape, Part::Button(B::North));
                let (ex, ey) = drawing::spot(shape, Part::Button(B::East));
                let (_, sy) = drawing::spot(shape, Part::Button(B::South));
                let (p1, p2) = (
                    svg_pt(nx + 0.004, ey + 0.006),
                    svg_pt(ex - 0.008, ey + (sy - ey) * 0.64),
                );
                let kx = to.0 - knee_pad;
                let mx =
                    (kx - ((to.1 - p2.1).abs() * 0.45).min((kx - p2.0).max(0.0) * 0.55)).max(p2.0);
                return vec![from, p1, p2, (mx, p2.1), (kx, to.1), to];
            }
            (Part::Button(B::South), _) => {
                let dy = to.1 - from.1;
                if dy.abs() < 0.25 {
                    return vec![from, to];
                }
                let diag_dx = (dy.abs() * 0.55).min((to.0 - from.0 - knee_pad).max(0.0));
                return vec![from, (from.0 + diag_dx, to.1), to];
            }
            _ => {}
        }
    }
    let dy = to.1 - from.1;
    if dy.abs() < 0.25 {
        return vec![from, to];
    }
    let knee = knee_pad + (idx % 3) as f32 * 0.30;
    let kx = if is_left { to.0 + knee } else { to.0 - knee };
    let diag = (dy.abs() * 0.50).min((from.0 - kx).abs() * 0.45);
    let mx = if is_left { kx + diag } else { kx - diag };
    vec![from, (mx, from.1), (kx, to.1), to]
}

fn paint_pts(mut pb: PathBuilder, pts: &[(f32, f32)], color: Hsla, window: &mut gpui_kit::Window) {
    let Some(&(x0, y0)) = pts.first() else { return };
    pb.move_to(point(px(x0), px(y0)));
    for &(x, y) in &pts[1..] {
        pb.line_to(point(px(x), px(y)));
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

pub(in crate::controller_map) fn stage_height_for_pills(
    m: StageMetrics,
    max_side_pills: usize,
) -> f32 {
    if max_side_pills == 0 {
        return m.stage_h;
    }
    m.stage_h.max(
        m.svg_y + 0.25 + (max_side_pills.saturating_sub(1)) as f32 * (m.pill_h + 0.34) + m.pill_h,
    )
}

pub(in crate::controller_map) fn arrange_pill_tops(
    desired: &[f32],
    pill_h: f32,
    min_y: f32,
    max_y: f32,
) -> Vec<f32> {
    let n = desired.len();
    if n == 0 {
        return Vec::new();
    }
    let max_top = (max_y - pill_h).max(min_y);
    let pref = pill_h + 0.36;
    let gap = if n > 1 {
        pref.min((max_top - min_y) / (n - 1) as f32).max(0.0)
    } else {
        pref
    };
    let mut tops: Vec<f32> = desired
        .iter()
        .map(|&cy| (cy - pill_h * 0.5).clamp(min_y, max_top))
        .collect();
    for i in 1..n {
        tops[i] = tops[i].max(tops[i - 1] + gap);
    }
    if tops[n - 1] > max_top {
        tops[n - 1] = max_top;
        for i in (0..n - 1).rev() {
            tops[i] = tops[i].min((tops[i + 1] - gap).max(min_y));
        }
    }
    tops
}

fn pill_label(large: bool, bold: bool, color: Hsla, key: &'static str) -> gpui_kit::Div {
    div()
        .flex_1()
        .min_w_0()
        .when(large, |d| d.text_sm())
        .when(!large, |d| d.text_xs())
        .when(bold, |d| d.font_semibold())
        .when(!bold, |d| d.font_medium())
        .text_color(color)
        .truncate()
        .child(t(key))
}

impl ButtonMapPanel {
    fn set_hovered_shortcut(
        &mut self,
        target: HoveredShortcut,
        is_hovered: bool,
        cx: &mut Context<Self>,
    ) {
        if is_hovered {
            if self.hovered_shortcut != Some(target) {
                self.hovered_shortcut = Some(target);
                self.hovered_part = None;
                cx.notify();
            }
        } else if self.hovered_shortcut == Some(target) {
            self.hovered_shortcut = None;
            cx.notify();
        }
    }

    fn render_switch_pill(
        &self,
        ctx: NavCtx<'_>,
        large: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        let c = UiColors::of(cx);
        let hovered = ctx.hover == Some(HoveredShortcut::SwitchTop);
        let bg = if hovered {
            c.bg.blend(c.primary.opacity(0.12))
        } else {
            c.bg.opacity(0.72)
        };
        let bd = if hovered {
            c.primary
        } else {
            hairline_strong(cx)
        };
        card_box(CAPSULE_RADIUS, bg, bd)
            .id("overview-nav-guide")
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .on_hover(cx.listener(|this, hov: &bool, _, cx| {
                this.set_hovered_shortcut(HoveredShortcut::SwitchTop, *hov, cx)
            }))
            .child(render_text_keycap(select_start_label(ctx.shown), cx))
            .child(pill_label(
                large,
                false,
                if hovered { c.fg } else { c.muted },
                "settings.controller_map.overview.tap_big_picture_guide",
            ))
            .child(neutral_pill_tag(
                t("settings.controller_map.overview.fixed"),
                cx,
            ))
    }

    fn render_nav_binding_card(
        &self,
        id: ElementId,
        (row_id, job, label_key, fixed): NavRow,
        pill_h: f32,
        ctx: NavCtx<'_>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        let c = UiColors::of(cx);
        let shortcut = HoveredShortcut::Nav(job);
        let hovered = ctx.hover == Some(shortcut);
        let editing = matches!((self.editing_nav_input, job), (Some(ed), Job::Input(i)) if ed == i);
        let debug_id = format!("overview-nav-card-{row_id}");
        let badge = match job {
            Job::Input(input) => ctx
                .map
                .button_for(input, ctx.actual)
                .map(|btn| render_button_badge(btn, ctx.shown, cx))
                .unwrap_or_else(|| render_text_keycap("-", cx)),
            Job::Move => render_text_keycap("↑↓←→", cx),
        };
        let trailing = if fixed {
            Some(
                neutral_pill_tag(t("settings.controller_map.overview.fixed_tag"), cx)
                    .into_any_element(),
            )
        } else if row_id == "confirm" {
            Some(irori_ui::tooltip::info_tip(
                row_id,
                t("settings.controller_map.job.confirm_tip"),
                cx,
            ))
        } else {
            None
        };
        let bg = if editing {
            c.bg.blend(c.primary.opacity(0.14))
        } else if hovered {
            c.bg.blend(c.primary.opacity(0.08))
        } else {
            c.bg.opacity(0.72)
        };
        let bd = if editing {
            c.primary
        } else if hovered && !fixed {
            c.primary.opacity(0.55)
        } else {
            hairline_strong(cx)
        };
        let large = pill_h >= 2.65;
        let lbl_c = if editing || hovered || !fixed {
            c.fg
        } else {
            c.muted
        };
        let mut card = card_box(cx.theme().radius, bg, bd)
            .id(id)
            .debug_selector(move || debug_id.clone())
            .h(rems(pill_h))
            .when(large, |d| d.px_3().gap_2p5())
            .when(!large, |d| d.px_2p5().gap_2())
            .flex()
            .items_center()
            .when(!fixed, |d| d.cursor_pointer().keyboard_focusable(cx))
            .on_hover(cx.listener(move |this, hov: &bool, _, cx| {
                this.set_hovered_shortcut(shortcut, *hov, cx)
            }))
            .child(badge)
            .child(pill_label(large, true, lbl_c, label_key))
            .children(trailing);
        if !fixed && let Job::Input(input) = job {
            card = card
                .on_click(cx.listener(move |this, _, w, cx| this.start_editing_nav(input, w, cx)));
        }
        card
    }

    fn render_connector_canvas(
        &self,
        connectors: Vec<ConnectorLine>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (base_c, active_c, glow_c) =
            (c.muted.opacity(0.46), c.primary, c.primary.opacity(0.22));
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let rem = f32::from(window.rem_size());
                let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                for line in &connectors {
                    let pts: Vec<_> = line
                        .points
                        .iter()
                        .map(|&(x, y)| (ox + x * rem, oy + y * rem))
                        .collect();
                    if pts.len() < 2 {
                        continue;
                    }
                    let (color, stroke) = if line.active {
                        (active_c, 2.0)
                    } else {
                        (base_c, 1.25)
                    };
                    if line.active {
                        paint_pts(PathBuilder::stroke(px(stroke * 2.8)), &pts, glow_c, window);
                    }
                    let pb = if line.dashed && !line.active {
                        PathBuilder::stroke(px(stroke)).dash_array(&[px(3.0), px(3.6)])
                    } else {
                        PathBuilder::stroke(px(stroke))
                    };
                    paint_pts(pb, &pts, color, window);
                    if let Some(&(sx, sy)) = pts.first() {
                        let r = if line.active { 3.2 } else { 2.2 };
                        paint_pts(
                            PathBuilder::stroke(px(r * 2.0)),
                            &[(sx - 0.5, sy), (sx + 0.5, sy)],
                            color,
                            window,
                        );
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
        .into_any_element()
    }

    pub(super) fn render_nav_diagram(
        &mut self,
        map: &ButtonMap,
        (actual, shown): (ControllerKind, ControllerKind),
        live: &LivePadSnapshot,
        compact_stage: bool,
        m: StageMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(shown);
        let nav = NavCtx {
            map,
            actual,
            shown,
            hover: self.resolved_overview_hover(map, actual),
        };
        let mut lit_parts = vec![Part::Button(B::Select), Part::Button(B::Start)];
        let (mut left_items, mut right_items) = (Vec::new(), Vec::new());

        for &row in BIG_PICTURE_NAV_ROWS {
            match row.1 {
                Job::Move => {
                    lit_parts.extend([Part::LeftStick, Part::Button(B::DPadUp)]);
                    let (ux, uy) = drawing::spot(shape, Part::Button(B::DPadUp));
                    let (_, dy) = drawing::spot(shape, Part::Button(B::DPadDown));
                    let spot = (ux, (uy + dy) * 0.5);
                    left_items.push(PlacedNav {
                        row,
                        part: Part::Button(B::DPadLeft),
                        spot,
                        sort_y: spot.1,
                    });
                }
                Job::Input(input) => {
                    if let Some(btn) = map.button_for(input, actual) {
                        let part = Part::Button(btn);
                        lit_parts.push(part);
                        let spot = drawing::spot(shape, part);
                        let is_left = spot.0 < 0.50;
                        let sort_y = if is_left {
                            spot.1
                        } else {
                            effective_sort_y(shape, part, spot.1)
                        };
                        let item = PlacedNav {
                            row,
                            part,
                            spot,
                            sort_y,
                        };
                        if is_left {
                            left_items.push(item)
                        } else {
                            right_items.push(item)
                        };
                    }
                }
            }
        }
        for list in [&mut left_items, &mut right_items] {
            irori_core::util::sort_by(list, |a, b| {
                a.sort_y
                    .total_cmp(&b.sort_y)
                    .then_with(|| b.spot.0.total_cmp(&a.spot.0))
            });
        }

        let active_parts: Vec<Part> = match nav.hover {
            Some(HoveredShortcut::SwitchTop) => {
                vec![Part::Button(B::Select), Part::Button(B::Start)]
            }
            Some(HoveredShortcut::Nav(Job::Move)) => vec![Part::LeftStick, Part::Button(B::DPadUp)],
            Some(HoveredShortcut::Nav(Job::Input(i))) => map
                .button_for(i, actual)
                .map(Part::Button)
                .into_iter()
                .collect(),
            None => Vec::new(),
        };

        let (svg_w, svg_h) = if compact_stage {
            let cw = m.svg_w.min(22.0);
            (cw, cw * drawing::HEIGHT / drawing::WIDTH)
        } else {
            (m.svg_w, m.svg_h)
        };
        let colours = studio_svg_colours(cx);
        let cur_image = self.base_svg_image(shape, &colours, cx);
        let spec = OverlaySpec {
            shape,
            shown,
            size: (svg_w, svg_h),
            lit: &lit_parts,
            active: &active_parts,
            remapped_mask: 0,
            live,
            rumble: self.is_overview_rumbling().then_some(RumbleSide::Both),
        };
        let overlays = self.build_front_overlays(&spec, cx);
        let svg_layer = div()
            .image_cache(self.images.clone())
            .relative()
            .w(rems(svg_w))
            .h(rems(svg_h))
            .children(studio_halo_backdrop(svg_w, svg_h, cx))
            .child(img(cur_image).size_full())
            .children(overlays);

        if compact_stage {
            let cards: Vec<_> = left_items
                .into_iter()
                .chain(right_items)
                .enumerate()
                .map(|(ix, it)| {
                    let id = ElementId::Name(format!("overview-nav-compact-{ix}").into());
                    self.render_nav_binding_card(id, it.row, 2.35, nav, cx)
                        .flex_1()
                        .min_w(rems(13.0))
                })
                .collect();
            return col()
                .items_center()
                .gap_2p5()
                .py_1()
                .child(self.render_switch_pill(nav, false, cx).py_1())
                .child(svg_layer)
                .child(wrap_row().w_full().min_w_0().gap_2().pt_1().children(cards))
                .into_any_element();
        }

        let svg_pt = |(fx, fy): (f32, f32)| (m.svg_x + fx * m.svg_w, m.svg_y + fy * m.svg_h);
        let (s1, s2) = (
            drawing::spot(shape, Part::Button(B::Select)),
            drawing::spot(shape, Part::Button(B::Start)),
        );
        let (mid_x, mid_y) = svg_pt(((s1.0 + s2.0) * 0.5, (s1.1 + s2.1) * 0.5));
        let large_top = m.pill_h >= 2.65;
        let top_h = if large_top { 2.35 } else { 2.0 };
        let mut connectors = vec![ConnectorLine {
            points: vec![(mid_x, mid_y - 0.65), (mid_x, m.top_pill_y + top_h)],
            active: nav.hover == Some(HoveredShortcut::SwitchTop),
            dashed: true,
        }];
        let stage_h = stage_height_for_pills(m, left_items.len().max(right_items.len()));
        let mut pills: Vec<AnyElement> = vec![
            self.render_switch_pill(nav, large_top, cx)
                .absolute()
                .left(rems((m.stage_w - m.top_pill_w) * 0.5))
                .top(rems(m.top_pill_y))
                .w(rems(m.top_pill_w))
                .h(rems(top_h))
                .into_any_element(),
        ];

        for (is_left, pill_x, edge_x, prefix, items) in [
            (true, 0.0, m.pill_w, "overview-nav-left", left_items),
            (
                false,
                m.right_pill_x,
                m.right_pill_x,
                "overview-nav-right",
                right_items,
            ),
        ] {
            let desired: Vec<f32> = items
                .iter()
                .map(|it| m.svg_y + it.sort_y * m.svg_h)
                .collect();
            let tops = arrange_pill_tops(&desired, m.pill_h, m.svg_y + 0.15, stage_h - 0.15);
            let dx = if is_left { -1.0 } else { 1.0 };
            for (idx, item) in items.into_iter().enumerate() {
                let top = tops.get(idx).copied().unwrap_or(m.svg_y);
                let from = button_perimeter_point(shape, item.part, svg_pt(item.spot), dx, m.svg_w);
                connectors.push(ConnectorLine {
                    points: build_connector_points(
                        m,
                        shape,
                        item.part,
                        is_left,
                        idx,
                        from,
                        (edge_x, top + m.pill_h * 0.5),
                    ),
                    active: nav.hover == Some(HoveredShortcut::Nav(item.row.1)),
                    dashed: false,
                });
                let id = ElementId::Name(format!("{prefix}-{idx}").into());
                pills.push(
                    self.render_nav_binding_card(id, item.row, m.pill_h, nav, cx)
                        .absolute()
                        .left(rems(pill_x))
                        .top(rems(top))
                        .w(rems(m.pill_w))
                        .into_any_element(),
                );
            }
        }

        let body = div()
            .relative()
            .w(rems(m.stage_w))
            .h(rems(stage_h))
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .left(rems(m.svg_x))
                    .top(rems(m.svg_y))
                    .child(svg_layer),
            )
            .child(self.render_connector_canvas(connectors, cx))
            .children(pills);
        h_flex()
            .w_full()
            .min_w_0()
            .justify_center()
            .py_1()
            .child(body)
            .into_any_element()
    }
}

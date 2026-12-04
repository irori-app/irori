//! Callout connector geometry, pill widgets, and clean SVG stage for Overview diagrams.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    PathBuilder, SharedString, StatefulInteractiveElement as _, Styled as _, canvas, div, img,
    point, px, rems,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, REBINDABLE};
use irori_bigpicture::gamepad::drawing::{self, Colours, Part, Shape};
use irori_bigpicture::gamepad::{ControllerKind, PadButton};
use irori_core::settings::{OverlayChordAction, OverlayPrefs, VolumeChordMode};
use irori_ui::i18n::t;

use crate::appearance::hex;

use super::super::stage::OverlaySpec;
use super::super::{ButtonMapPanel, Job, guide_label};

use super::table_nav::assign_nav_button;
use super::*;

/// One dotted elbow line drawn over the diagram connecting a button edge to its pill (in rem).
#[derive(Clone, Copy)]
pub(super) struct ConnectorLine {
    /// Button perimeter point on the stage `(x_rem, y_rem)`.
    pub(super) from: (f32, f32),
    /// Pill edge anchor `(x_rem, y_rem)`.
    pub(super) to: (f32, f32),
    /// Optional vertical elbow x coordinate; `None` draws a straight line.
    pub(super) elbow_x: Option<f32>,
    /// Whether this connector is highlighted (hovered).
    pub(super) active: bool,
    /// Dimmed when the overlay is off and this shortcut requires it.
    pub(super) dimmed: bool,
}

/// Offset a connector start point from button center toward its pill edge so
/// dotted lines never cover button labels.
pub(super) fn button_perimeter_point(
    part: Part,
    center: (f32, f32),
    dx_sign: f32,
    dy_sign: f32,
) -> (f32, f32) {
    let (rx, ry) = match part {
        Part::Button(PadButton::LeftShoulder | PadButton::RightShoulder) => (1.55, 0.48),
        Part::Button(PadButton::Guide) => (0.68, 0.72),
        Part::Button(
            PadButton::DPadUp | PadButton::DPadDown | PadButton::DPadLeft | PadButton::DPadRight,
        ) => (0.95, 0.95),
        Part::LeftStick | Part::RightStick => (1.10, 1.10),
        Part::Button(PadButton::Start | PadButton::Select) => (0.62, 0.62),
        _ => (0.76, 0.76),
    };
    (center.0 + dx_sign * rx, center.1 + dy_sign * ry)
}

/// Paint dotted segments along a polyline of pixel points plus a small start dot.
pub(super) fn paint_dotted_polyline(
    pts: &[(f32, f32)],
    color: Hsla,
    stroke_px: f32,
    window: &mut gpui_kit::Window,
) {
    const DASH: f32 = 2.6;
    const GAP: f32 = 3.8;
    const STEP: f32 = DASH + GAP;

    if let Some(&(sx, sy)) = pts.first() {
        // Subtle anchor tick at the button edge.
        let r = stroke_px * 1.15;
        let mut dot = PathBuilder::stroke(px(stroke_px * 1.4));
        dot.move_to(point(px(sx - r * 0.5), px(sy)));
        dot.line_to(point(px(sx + r * 0.5), px(sy)));
        if let Ok(path) = dot.build() {
            window.paint_path(path, color);
        }
    }

    for seg in pts.windows(2) {
        let (x0, y0) = seg[0];
        let (x1, y1) = seg[1];
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len = dx.hypot(dy);
        if len < 0.5 {
            continue;
        }
        let ux = dx / len;
        let uy = dy / len;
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
}

/// Lay out callout pill `top` positions vertically without overlapping, staying
/// as close as possible to each button's natural Y coordinate.
pub(super) fn arrange_pill_tops(desired_centers: &[f32], min_y: f32, max_y: f32) -> Vec<f32> {
    let min_gap = PILL_H_REM + 0.36;
    let mut tops: Vec<f32> = desired_centers
        .iter()
        .map(|&cy| (cy - PILL_H_REM * 0.5).clamp(min_y, max_y - PILL_H_REM))
        .collect();
    for i in 1..tops.len() {
        if tops[i] < tops[i - 1] + min_gap {
            tops[i] = tops[i - 1] + min_gap;
        }
    }
    if let Some(&last) = tops.last() {
        let overflow = (last + PILL_H_REM) - max_y;
        if overflow > 0.0 {
            for t in &mut tops {
                *t = (*t - overflow).max(min_y);
            }
        }
    }
    tops
}

/// Center of the D-pad or left shoulder anchor for volume chords.
pub(super) fn volume_anchor_spot(shape: Shape, mode: VolumeChordMode) -> (Part, (f32, f32)) {
    match mode {
        VolumeChordMode::DPadVertical | VolumeChordMode::DPadHorizontal => {
            let (ux, uy) = drawing::spot(shape, Part::Button(PadButton::DPadUp));
            let (_, dy) = drawing::spot(shape, Part::Button(PadButton::DPadDown));
            (Part::Button(PadButton::DPadLeft), (ux, (uy + dy) * 0.5))
        }
        VolumeChordMode::Shoulders => {
            let p = Part::Button(PadButton::LeftShoulder);
            (p, drawing::spot(shape, p))
        }
    }
}

pub(super) fn volume_parts(mode: VolumeChordMode) -> [Part; 2] {
    match mode {
        VolumeChordMode::DPadVertical => [
            Part::Button(PadButton::DPadUp),
            Part::Button(PadButton::DPadDown),
        ],
        VolumeChordMode::DPadHorizontal => [
            Part::Button(PadButton::DPadLeft),
            Part::Button(PadButton::DPadRight),
        ],
        VolumeChordMode::Shoulders => [
            Part::Button(PadButton::LeftShoulder),
            Part::Button(PadButton::RightShoulder),
        ],
    }
}

/// A callout item placed in the left or right column of the `In a game` diagram.
#[derive(Clone, Copy)]
pub(super) enum DiagramCallout {
    Single {
        action: OverlayChordAction,
        button: PadButton,
        dimmed: bool,
    },
    Volume {
        mode: VolumeChordMode,
        dimmed: bool,
    },
}

impl DiagramCallout {
    pub(super) fn anchor_spot(self, shape: Shape) -> (Part, (f32, f32)) {
        match self {
            Self::Single { button, .. } => {
                let p = Part::Button(button);
                (p, drawing::spot(shape, p))
            }
            Self::Volume { mode, .. } => volume_anchor_spot(shape, mode),
        }
    }

    pub(super) fn shortcut_id(self) -> HoveredShortcut {
        match self {
            Self::Single { action, .. } => HoveredShortcut::Single(action),
            Self::Volume { .. } => HoveredShortcut::Volume,
        }
    }

    pub(super) fn is_dimmed(self) -> bool {
        match self {
            Self::Single { dimmed, .. } | Self::Volume { dimmed, .. } => dimmed,
        }
    }
}

impl ButtonMapPanel {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_nav_callout_pill(
        &self,
        id: ElementId,
        left_rem: f32,
        top_rem: f32,
        row: NavBindingRow,
        dimmed: bool,
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, primary, bg) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
        );
        let shortcut_id = HoveredShortcut::Nav(row.job);
        let hovered = self.hovered_shortcut == Some(shortcut_id);

        let inner: AnyElement = match row.job {
            Job::Input(input) => {
                let current_btn = map.button_for(input, actual);
                let badge = match current_btn {
                    Some(btn) => render_button_badge(btn, shown, cx),
                    None => render_text_keycap("-", cx),
                };
                Button::new(id)
                    .ghost()
                    .small()
                    .w(rems(PILL_W_REM))
                    .h(rems(PILL_H_REM))
                    .px_2p5()
                    .rounded_full()
                    .bg(bg.opacity(0.65))
                    .border_1()
                    .border_color(if hovered { primary } else { border })
                    .when(dimmed, |b| b.opacity(0.62))
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(badge)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(if hovered { fg } else { muted_fg })
                                    .truncate()
                                    .child(t(row.label_key)),
                            ),
                    )
                    .dropdown_menu(move |mut menu, _, _| {
                        for btn in REBINDABLE {
                            menu = menu.item(
                                PopupMenuItem::new(shown.button_label(btn))
                                    .checked(current_btn == Some(btn))
                                    .on_click(move |_, window, cx| {
                                        assign_nav_button(input, btn, actual, window, cx);
                                    }),
                            );
                        }
                        menu
                    })
                    .into_any_element()
            }
            Job::Move | Job::Chord(_) => div()
                .id(id)
                .w(rems(PILL_W_REM))
                .h(rems(PILL_H_REM))
                .px_2p5()
                .flex()
                .items_center()
                .gap_2()
                .rounded_full()
                .bg(bg.opacity(0.65))
                .border_1()
                .border_color(if hovered { primary } else { border })
                .when(dimmed, |d| d.opacity(0.62))
                .child(render_text_keycap("↑↓←→", cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(if hovered { fg } else { muted_fg })
                        .truncate()
                        .child(t(row.label_key)),
                )
                .into_any_element(),
        };

        div()
            .id(ElementId::Name(
                format!("overview-nav-wrap-{left_rem:.1}-{top_rem:.1}").into(),
            ))
            .absolute()
            .left(rems(left_rem))
            .top(rems(top_rem))
            .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                let next = is_hovered.then_some(shortcut_id);
                if this.hovered_shortcut != next {
                    this.hovered_shortcut = next;
                    cx.notify();
                }
            }))
            .child(inner)
            .into_any_element()
    }

    pub(super) fn render_top_guide_pill(
        &self,
        id: &'static str,
        top_pill_x: f32,
        label_key: &'static str,
        dimmed: bool,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, primary, bg) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
        );
        let hovered = self.hovered_shortcut == Some(HoveredShortcut::GuideTop);
        div()
            .id(id)
            .absolute()
            .left(rems(top_pill_x))
            .top(rems(TOP_PILL_Y_REM))
            .w(rems(TOP_PILL_W_REM))
            .h(rems(PILL_H_REM))
            .px_2p5()
            .flex()
            .items_center()
            .gap_2()
            .rounded_full()
            .bg(bg.opacity(0.65))
            .border_1()
            .border_color(if hovered { primary } else { border })
            .when(dimmed, |d| d.opacity(0.62))
            .on_hover(cx.listener(|this, is_hovered: &bool, _, cx| {
                let next = is_hovered.then_some(HoveredShortcut::GuideTop);
                if this.hovered_shortcut != next {
                    this.hovered_shortcut = next;
                    cx.notify();
                }
            }))
            .child(render_text_keycap(guide_label(shown), cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(if hovered { fg } else { muted_fg })
                    .truncate()
                    .child(t(label_key)),
            )
            .into_any_element()
    }

    /// Narrow-viewport stage: stacks the Guide pill cleanly above the centered
    /// controller SVG without clipping side callouts (every binding remains
    /// editable in the Action table directly below).
    pub(super) fn render_compact_stage(
        &self,
        svg_layer: AnyElement,
        guide_id: &'static str,
        label_key: &'static str,
        dimmed: bool,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let pill = h_flex()
            .id(guide_id)
            .px_3()
            .py_1()
            .gap_2()
            .items_center()
            .rounded_full()
            .bg(theme.background.opacity(0.65))
            .border_1()
            .border_color(theme.border)
            .when(dimmed, |d| d.opacity(0.62))
            .child(render_text_keycap(guide_label(shown), cx))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t(label_key)),
            );
        v_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .py_1()
            .child(pill)
            .child(svg_layer)
            .into_any_element()
    }

    pub(super) fn wrap_centered_stage(
        &self,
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
                    .w(rems(STAGE_W_REM))
                    .h(rems(STAGE_H_REM))
                    .flex_shrink_0()
                    .child(
                        div()
                            .absolute()
                            .left(rems(SVG_X_REM))
                            .top(rems(SVG_Y_REM))
                            .child(svg_layer),
                    )
                    // Painted above the SVG so dotted lines reach each button edge cleanly.
                    .child(connector_canvas)
                    .children(pills),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_diagram_callout_pill(
        &self,
        id: ElementId,
        left_rem: f32,
        top_rem: f32,
        item: DiagramCallout,
        overlay: &OverlayPrefs,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, primary, bg) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
        );
        let shortcut_id = item.shortcut_id();
        let hovered = self.hovered_shortcut == Some(shortcut_id);

        let (badge, label) = match item {
            DiagramCallout::Single { action, button, .. } => (
                render_button_badge(button, shown, cx),
                chord_action_label(action),
            ),
            DiagramCallout::Volume { mode, .. } => (
                render_text_keycap(volume_mode_glyph(mode, shown), cx),
                t("settings.controller_map.overview.action_volume"),
            ),
        };

        let trigger = Button::new(id)
            .ghost()
            .small()
            .w(rems(PILL_W_REM))
            .h(rems(PILL_H_REM))
            .px_2p5()
            .rounded_full()
            .bg(bg.opacity(0.65))
            .border_1()
            .border_color(if hovered { primary } else { border })
            .when(item.is_dimmed(), |b| b.opacity(0.62))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(badge)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(if hovered { fg } else { muted_fg })
                            .truncate()
                            .child(label),
                    ),
            )
            .dropdown_menu({
                let current_overlay = overlay.clone();
                move |mut menu, _, _| match item {
                    DiagramCallout::Single { action, .. } => {
                        let current_btn = current_overlay.chord_button(action);
                        menu = menu.item(
                            PopupMenuItem::new(t("settings.controller_map.overview.off"))
                                .checked(current_btn.is_none())
                                .on_click(move |_, _, cx| {
                                    save_overlay(cx, |o| o.set_chord_button(action, None));
                                }),
                        );
                        for btn in REBINDABLE {
                            let btn_id = btn.id();
                            let item_label: SharedString =
                                format!("{} + {}", guide_label(shown), shown.button_label(btn))
                                    .into();
                            menu = menu.item(
                                PopupMenuItem::new(item_label)
                                    .checked(current_btn == Some(btn_id))
                                    .on_click(move |_, _, cx| {
                                        save_overlay(cx, |o| {
                                            o.set_chord_button(action, Some(btn_id));
                                        });
                                    }),
                            );
                        }
                        menu
                    }
                    DiagramCallout::Volume { .. } => {
                        let current_mode = current_overlay.volume_chord_mode();
                        menu = menu.item(
                            PopupMenuItem::new(t("settings.controller_map.overview.off"))
                                .checked(current_mode.is_none())
                                .on_click(move |_, _, cx| {
                                    save_overlay(cx, |o| o.set_volume_chord_mode(None));
                                }),
                        );
                        for mode in VolumeChordMode::ALL {
                            menu = menu.item(
                                PopupMenuItem::new(volume_mode_menu_label(mode, shown))
                                    .checked(current_mode == Some(mode))
                                    .on_click(move |_, _, cx| {
                                        save_overlay(cx, |o| o.set_volume_chord_mode(Some(mode)));
                                    }),
                            );
                        }
                        menu
                    }
                }
            });

        div()
            .id(ElementId::Name(
                format!("overview-pill-wrap-{left_rem:.1}-{top_rem:.1}").into(),
            ))
            .absolute()
            .left(rems(left_rem))
            .top(rems(top_rem))
            .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                let next = is_hovered.then_some(shortcut_id);
                if this.hovered_shortcut != next {
                    this.hovered_shortcut = next;
                    cx.notify();
                }
            }))
            .child(trigger)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_clean_svg(
        &mut self,
        shape: Shape,
        shown: ControllerKind,
        lit: &[Part],
        active: &[Part],
        chord_guide: bool,
        live: &irori_bigpicture::gamepad::LivePadSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let colours = Colours {
            body: hex(theme.secondary),
            outline: hex(theme.border),
            part: hex(theme.muted),
            lit: hex(theme.secondary.blend(theme.primary.opacity(0.24))),
            lit_stroke: hex(theme.secondary.blend(theme.primary.opacity(0.68))),
            active: hex(theme.primary),
            ring: hex(theme.ring),
        };
        let cur_image = self.base_svg_image(shape, &colours, cx);
        let spec = OverlaySpec {
            shape,
            shown,
            size: (SVG_W_REM, SVG_H_REM),
            lit,
            active,
            remapped_mask: 0,
            chord_guide,
            live,
            rumble: None,
        };
        let overlays = self.build_front_overlays(&spec, cx);
        div()
            .image_cache(self.images.clone())
            .relative()
            .w(rems(SVG_W_REM))
            .h(rems(SVG_H_REM))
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
        let base_color = theme.muted_foreground.opacity(0.55);
        let dim_color = theme.muted_foreground.opacity(0.26);
        let active_color = theme.primary.opacity(0.95);

        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let rem = f32::from(window.rem_size());
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                for line in &connectors {
                    let color = if line.active {
                        active_color
                    } else if line.dimmed {
                        dim_color
                    } else {
                        base_color
                    };
                    let stroke = if line.active { 1.6 } else { 1.15 };
                    let p0 = (ox + line.from.0 * rem, oy + line.from.1 * rem);
                    let p_end = (ox + line.to.0 * rem, oy + line.to.1 * rem);
                    if let Some(ex) = line.elbow_x {
                        let ex_px = ox + ex * rem;
                        let pts = [p0, (ex_px, p0.1), (ex_px, p_end.1), p_end];
                        paint_dotted_polyline(&pts, color, stroke, window);
                    } else {
                        paint_dotted_polyline(&[p0, p_end], color, stroke, window);
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
        .into_any_element()
    }
}

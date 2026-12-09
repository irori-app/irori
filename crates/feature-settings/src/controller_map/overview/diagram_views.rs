//! Context-specific controller diagrams for Overview (in-game, nav, and outside games).

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::drawing::{self, Part, Shape};
use irori_bigpicture::gamepad::{ControllerKind, PadButton};
use irori_core::settings::{HoldButton, OverlayChordAction, OverlayPrefs};
use irori_ui::backend;
use irori_ui::i18n::t;

use super::super::{ButtonMapPanel, Job};

use super::diagram_stage::*;
use super::*;

impl ButtonMapPanel {
    /// Airy controller diagram with dotted callouts for the `In a game` context.
    pub(super) fn render_in_game_diagram(
        &mut self,
        overlay: &OverlayPrefs,
        shown: ControllerKind,
        live: &irori_bigpicture::gamepad::LivePadSnapshot,
        compact_stage: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(shown);
        let overlay_on = overlay.enabled;

        let mut left_items: Vec<(f32, DiagramCallout)> = Vec::new();
        let mut right_items: Vec<(f32, DiagramCallout)> = Vec::new();
        let mut lit_parts: Vec<Part> = vec![Part::Button(PadButton::Guide)];

        for action in OverlayChordAction::ALL {
            if let Some(btn) = overlay
                .chord_button(action)
                .and_then(PadButton::from_any_id)
            {
                let part = Part::Button(btn);
                lit_parts.push(part);
                let (sx, sy) = drawing::spot(shape, part);
                let dimmed = action != OverlayChordAction::Clip && !overlay_on;
                let item = DiagramCallout::Single {
                    action,
                    button: btn,
                    dimmed,
                };
                if sx < 0.50 {
                    left_items.push((sy, item));
                } else {
                    right_items.push((sy, item));
                }
            }
        }
        if let Some(mode) = overlay.volume_chord_mode() {
            lit_parts.extend(volume_parts(mode));
            let (_, (sx, sy)) = volume_anchor_spot(shape, mode);
            let item = DiagramCallout::Volume {
                mode,
                dimmed: !overlay_on,
            };
            if sx < 0.50 {
                left_items.push((sy, item));
            } else {
                right_items.push((sy, item));
            }
        }

        irori_core::util::sort_by(&mut left_items, |a, b| a.0.total_cmp(&b.0));
        irori_core::util::sort_by(&mut right_items, |a, b| a.0.total_cmp(&b.0));

        let mut active_parts: Vec<Part> = Vec::new();
        let mut chord_guide = false;
        match self.hovered_shortcut {
            Some(HoveredShortcut::GuideTop) => active_parts.push(Part::Button(PadButton::Guide)),
            Some(HoveredShortcut::Single(action)) => {
                chord_guide = true;
                if let Some(btn) = overlay
                    .chord_button(action)
                    .and_then(PadButton::from_any_id)
                {
                    active_parts.push(Part::Button(btn));
                }
            }
            Some(HoveredShortcut::Volume) => {
                chord_guide = true;
                if let Some(mode) = overlay.volume_chord_mode() {
                    active_parts.extend(volume_parts(mode));
                }
            }
            _ => {}
        }

        let mut connectors: Vec<ConnectorLine> = Vec::new();
        let (gx, gy) = drawing::spot(shape, Part::Button(PadButton::Guide));
        let guide_center = (SVG_X_REM + gx * SVG_W_REM, SVG_Y_REM + gy * SVG_H_REM);
        let guide_from =
            button_perimeter_point(Part::Button(PadButton::Guide), guide_center, 0.0, -1.0);
        let top_pill_x = (STAGE_W_REM - TOP_PILL_W_REM) * 0.5;
        connectors.push(ConnectorLine {
            from: guide_from,
            to: (guide_center.0, TOP_PILL_Y_REM + PILL_H_REM),
            elbow_x: None,
            active: self.hovered_shortcut == Some(HoveredShortcut::GuideTop) || chord_guide,
            dimmed: !overlay_on,
        });

        let left_desired: Vec<f32> = left_items
            .iter()
            .map(|(sy, _)| SVG_Y_REM + sy * SVG_H_REM)
            .collect();
        let left_tops = arrange_pill_tops(&left_desired, SVG_Y_REM + 0.25, STAGE_H_REM - 0.35);

        let right_desired: Vec<f32> = right_items
            .iter()
            .map(|(sy, _)| SVG_Y_REM + sy * SVG_H_REM)
            .collect();
        let right_tops = arrange_pill_tops(&right_desired, SVG_Y_REM + 0.25, STAGE_H_REM - 0.35);

        for (idx, (_, item)) in left_items.iter().enumerate() {
            let (part, (sx, sy)) = item.anchor_spot(shape);
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let from = button_perimeter_point(part, center, -1.0, 0.0);
            let pill_cy = left_tops[idx] + PILL_H_REM * 0.5;
            let elbow_x = (SVG_X_REM - 0.55 - idx as f32 * 0.35).max(PILL_W_REM + 0.35);
            connectors.push(ConnectorLine {
                from,
                to: (PILL_W_REM, pill_cy),
                elbow_x: Some(elbow_x),
                active: self.hovered_shortcut == Some(item.shortcut_id()),
                dimmed: item.is_dimmed(),
            });
        }

        for (idx, (_, item)) in right_items.iter().enumerate() {
            let (part, (sx, sy)) = item.anchor_spot(shape);
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let from = button_perimeter_point(part, center, 1.0, 0.0);
            let pill_cy = right_tops[idx] + PILL_H_REM * 0.5;
            let elbow_x =
                (SVG_X_REM + SVG_W_REM + 0.55 + idx as f32 * 0.35).min(RIGHT_PILL_X_REM - 0.35);
            connectors.push(ConnectorLine {
                from,
                to: (RIGHT_PILL_X_REM, pill_cy),
                elbow_x: Some(elbow_x),
                active: self.hovered_shortcut == Some(item.shortcut_id()),
                dimmed: item.is_dimmed(),
            });
        }

        let svg_layer = self.render_clean_svg(
            shape,
            shown,
            &lit_parts,
            &active_parts,
            chord_guide,
            live,
            cx,
        );
        if compact_stage {
            return self.render_compact_stage(
                svg_layer,
                "overview-callout-guide",
                "settings.controller_map.overview.tap_open_overlay",
                !overlay_on,
                shown,
                cx,
            );
        }
        let connector_canvas = self.render_connector_canvas(connectors, cx);
        let top_pill = self.render_top_guide_pill(
            "overview-callout-guide",
            top_pill_x,
            "settings.controller_map.overview.tap_open_overlay",
            !overlay_on,
            shown,
            cx,
        );

        let mut pills: Vec<AnyElement> = vec![top_pill];
        for (idx, (_, item)) in left_items.into_iter().enumerate() {
            pills.push(self.render_diagram_callout_pill(
                ElementId::Name(format!("overview-left-callout-{idx}").into()),
                0.0,
                left_tops[idx],
                item,
                overlay,
                shown,
                cx,
            ));
        }
        for (idx, (_, item)) in right_items.into_iter().enumerate() {
            pills.push(self.render_diagram_callout_pill(
                ElementId::Name(format!("overview-right-callout-{idx}").into()),
                RIGHT_PILL_X_REM,
                right_tops[idx],
                item,
                overlay,
                shown,
                cx,
            ));
        }

        self.wrap_centered_stage(svg_layer, connector_canvas, pills)
    }

    /// Airy controller diagram with dotted callouts for `Overlay open` and `Big Picture`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_nav_diagram(
        &mut self,
        rows: &'static [NavBindingRow],
        top_label_key: &'static str,
        dimmed: bool,
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        live: &irori_bigpicture::gamepad::LivePadSnapshot,
        compact_stage: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(shown);
        let mut lit_parts: Vec<Part> = vec![Part::Button(PadButton::Guide)];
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
                Job::Chord(_) => {}
            }
        }

        irori_core::util::sort_by(&mut left_items, |a, b| a.0.total_cmp(&b.0));
        irori_core::util::sort_by(&mut right_items, |a, b| a.0.total_cmp(&b.0));

        let mut active_parts: Vec<Part> = Vec::new();
        match self.hovered_shortcut {
            Some(HoveredShortcut::GuideTop) => active_parts.push(Part::Button(PadButton::Guide)),
            Some(HoveredShortcut::Nav(Job::Move)) => {
                active_parts.push(Part::LeftStick);
                active_parts.push(Part::Button(PadButton::DPadUp));
            }
            Some(HoveredShortcut::Nav(Job::Input(input))) => {
                if let Some(btn) = map.button_for(input, actual) {
                    active_parts.push(Part::Button(btn));
                }
            }
            _ => {}
        }

        let mut connectors: Vec<ConnectorLine> = Vec::new();
        let (gx, gy) = drawing::spot(shape, Part::Button(PadButton::Guide));
        let guide_center = (SVG_X_REM + gx * SVG_W_REM, SVG_Y_REM + gy * SVG_H_REM);
        let guide_from =
            button_perimeter_point(Part::Button(PadButton::Guide), guide_center, 0.0, -1.0);
        let top_pill_x = (STAGE_W_REM - TOP_PILL_W_REM) * 0.5;
        connectors.push(ConnectorLine {
            from: guide_from,
            to: (guide_center.0, TOP_PILL_Y_REM + PILL_H_REM),
            elbow_x: None,
            active: self.hovered_shortcut == Some(HoveredShortcut::GuideTop),
            dimmed,
        });

        let left_desired: Vec<f32> = left_items
            .iter()
            .map(|(sy, ..)| SVG_Y_REM + sy * SVG_H_REM)
            .collect();
        let left_tops = arrange_pill_tops(&left_desired, SVG_Y_REM + 0.15, STAGE_H_REM - 0.15);

        let right_desired: Vec<f32> = right_items
            .iter()
            .map(|(sy, ..)| SVG_Y_REM + sy * SVG_H_REM)
            .collect();
        let right_tops = arrange_pill_tops(&right_desired, SVG_Y_REM + 0.15, STAGE_H_REM - 0.15);

        for (idx, (_, row, part, (sx, sy))) in left_items.iter().enumerate() {
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let from = button_perimeter_point(*part, center, -1.0, 0.0);
            let pill_cy = left_tops[idx] + PILL_H_REM * 0.5;
            let elbow_x = (SVG_X_REM - 0.5 - idx as f32 * 0.28).max(PILL_W_REM + 0.35);
            connectors.push(ConnectorLine {
                from,
                to: (PILL_W_REM, pill_cy),
                elbow_x: Some(elbow_x),
                active: self.hovered_shortcut == Some(HoveredShortcut::Nav(row.job)),
                dimmed,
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
                active: self.hovered_shortcut == Some(HoveredShortcut::Nav(row.job)),
                dimmed,
            });
        }

        let svg_layer =
            self.render_clean_svg(shape, shown, &lit_parts, &active_parts, false, live, cx);
        if compact_stage {
            return self.render_compact_stage(
                svg_layer,
                "overview-nav-guide",
                top_label_key,
                dimmed,
                shown,
                cx,
            );
        }
        let connector_canvas = self.render_connector_canvas(connectors, cx);
        let top_pill = self.render_top_guide_pill(
            "overview-nav-guide",
            top_pill_x,
            top_label_key,
            dimmed,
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
                dimmed,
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
                dimmed,
                map,
                actual,
                shown,
                cx,
            ));
        }

        self.wrap_centered_stage(svg_layer, connector_canvas, pills)
    }

    /// Airy controller diagram for `Outside games`: highlights Guide and the
    /// optional hold-to-open-Big-Picture button.
    pub(super) fn render_outside_games_diagram(
        &mut self,
        hold_button: HoldButton,
        shown: ControllerKind,
        live: &irori_bigpicture::gamepad::LivePadSnapshot,
        compact_stage: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(shown);
        let mut lit_parts = vec![Part::Button(PadButton::Guide)];
        let mut active_parts = Vec::new();
        if self.hovered_shortcut == Some(HoveredShortcut::GuideTop) {
            active_parts.push(Part::Button(PadButton::Guide));
        }

        let mut connectors: Vec<ConnectorLine> = Vec::new();
        let (gx, gy) = drawing::spot(shape, Part::Button(PadButton::Guide));
        let guide_center = (SVG_X_REM + gx * SVG_W_REM, SVG_Y_REM + gy * SVG_H_REM);
        let guide_from =
            button_perimeter_point(Part::Button(PadButton::Guide), guide_center, 0.0, -1.0);
        let top_pill_x = (STAGE_W_REM - TOP_PILL_W_REM) * 0.5;
        connectors.push(ConnectorLine {
            from: guide_from,
            to: (guide_center.0, TOP_PILL_Y_REM + PILL_H_REM),
            elbow_x: None,
            active: self.hovered_shortcut == Some(HoveredShortcut::GuideTop),
            dimmed: false,
        });

        let hold_pad_btn = match hold_button {
            HoldButton::Start => Some(PadButton::Start),
            HoldButton::Select => Some(PadButton::Select),
            HoldButton::Off => None,
        };
        let mut pills: Vec<AnyElement> = vec![self.render_top_guide_pill(
            "overview-outside-guide",
            top_pill_x,
            "settings.controller_map.overview.tap_open_big_picture",
            false,
            shown,
            cx,
        )];

        if let Some(btn) = hold_pad_btn {
            let part = Part::Button(btn);
            lit_parts.push(part);
            let hold_hovered = self.hovered_shortcut == Some(HoveredShortcut::HoldBigPicture);
            if hold_hovered {
                active_parts.push(part);
            }
            let (sx, sy) = drawing::spot(shape, part);
            let center = (SVG_X_REM + sx * SVG_W_REM, SVG_Y_REM + sy * SVG_H_REM);
            let on_left = sx < 0.50;
            let from = button_perimeter_point(part, center, if on_left { -1.0 } else { 1.0 }, 0.0);
            let pill_y =
                (center.1 - PILL_H_REM * 0.5).clamp(SVG_Y_REM + 0.5, STAGE_H_REM - PILL_H_REM);
            let (pill_x, anchor_x, elbow_x) = if on_left {
                (0.0, PILL_W_REM, (SVG_X_REM - 0.55).max(PILL_W_REM + 0.35))
            } else {
                (
                    RIGHT_PILL_X_REM,
                    RIGHT_PILL_X_REM,
                    (SVG_X_REM + SVG_W_REM + 0.55).min(RIGHT_PILL_X_REM - 0.35),
                )
            };
            connectors.push(ConnectorLine {
                from,
                to: (anchor_x, pill_y + PILL_H_REM * 0.5),
                elbow_x: Some(elbow_x),
                active: hold_hovered,
                dimmed: false,
            });
            let theme = cx.theme();
            let (border, fg, muted_fg, primary, bg) = (
                theme.border,
                theme.foreground,
                theme.muted_foreground,
                theme.primary,
                theme.background,
            );
            pills.push(
                div()
                    .id("overview-outside-hold-wrap")
                    .absolute()
                    .left(rems(pill_x))
                    .top(rems(pill_y))
                    .on_hover(cx.listener(|this, is_hovered: &bool, _, cx| {
                        let next = is_hovered.then_some(HoveredShortcut::HoldBigPicture);
                        if this.hovered_shortcut != next {
                            this.hovered_shortcut = next;
                            cx.notify();
                        }
                    }))
                    .child(
                        Button::new("overview-outside-hold-pill")
                            .ghost()
                            .small()
                            .w(rems(PILL_W_REM))
                            .h(rems(PILL_H_REM))
                            .px_2p5()
                            .rounded_full()
                            .bg(bg.opacity(0.65))
                            .border_1()
                            .border_color(if hold_hovered { primary } else { border })
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    .child(render_button_badge(btn, shown, cx))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .text_color(if hold_hovered { fg } else { muted_fg })
                                            .truncate()
                                            .child(t(
                                                "settings.controller_map.overview.hold_open_big_picture",
                                            )),
                                    ),
                            )
                            .dropdown_menu(move |mut menu, _, _| {
                                for choice in
                                    [HoldButton::Start, HoldButton::Select, HoldButton::Off]
                                {
                                    menu = menu.item(
                                        PopupMenuItem::new(hold_button_label(choice, shown))
                                            .checked(choice == hold_button)
                                            .on_click(move |_, _, cx| {
                                                backend(cx).settings.update_app(|s| {
                                                    s.ui.big_picture_hold_button = choice;
                                                });
                                            }),
                                    );
                                }
                                menu
                            }),
                    )
                    .into_any_element(),
            );
        }

        let svg_layer =
            self.render_clean_svg(shape, shown, &lit_parts, &active_parts, false, live, cx);
        if compact_stage {
            return self.render_compact_stage(
                svg_layer,
                "overview-outside-guide",
                "settings.controller_map.overview.tap_open_big_picture",
                false,
                shown,
                cx,
            );
        }
        let connector_canvas = self.render_connector_canvas(connectors, cx);
        self.wrap_centered_stage(svg_layer, connector_canvas, pills)
    }
}

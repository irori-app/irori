//! Interactive SVG overlay hitboxes and live telemetry layers for controller diagrams.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, div, px, relative,
    rems,
};
use irori_bigpicture::gamepad::PadButton;
use irori_bigpicture::gamepad::bindings::REBINDABLE;
use irori_bigpicture::gamepad::drawing::{self, Part};
use irori_bigpicture::gamepad::telemetry::button_bit;

use super::super::calibrate::RumbleSide;
use super::super::wizard::calibration_cap_label;
use super::super::{ButtonMapPanel, PanelMode, guide_label};

use super::OverlaySpec;

#[derive(Clone, Copy)]
struct OverlayTheme {
    fg_main: Hsla,
    fg_muted: Hsla,
    unlit_fg: Hsla,
    fg_primary: Hsla,
    primary: Hsla,
    ring: Hsla,
    border: Hsla,
    success: Hsla,
    warning: Hsla,
    bg: Hsla,
    secondary: Hsla,
}

impl OverlayTheme {
    fn from_cx(is_overview: bool, cx: &App) -> Self {
        let theme = cx.theme();
        let fg_muted = theme.muted_foreground;
        Self {
            fg_main: theme.foreground,
            fg_muted,
            unlit_fg: if is_overview {
                fg_muted.opacity(0.32)
            } else {
                fg_muted
            },
            fg_primary: theme.primary_foreground,
            primary: theme.primary,
            ring: theme.ring,
            border: theme.border,
            success: theme.success,
            warning: theme.warning,
            bg: theme.background,
            secondary: theme.secondary,
        }
    }

    fn label_color(&self, active: bool, emphasized: bool) -> Hsla {
        if active {
            self.fg_primary
        } else if emphasized {
            self.fg_main
        } else {
            self.unlit_fg
        }
    }
}

fn style_hit_state(
    el: Stateful<Div>,
    active: bool,
    remapped: bool,
    lit_ring: bool,
    thin_remapped: bool,
    t: &OverlayTheme,
) -> Stateful<Div> {
    el.when(active, |el| {
        el.bg(t.primary).border_2().border_color(t.ring)
    })
    .when(!active && remapped, |el| {
        let el = el
            .bg(t.primary.opacity(0.28))
            .border_color(t.primary.opacity(0.82));
        if thin_remapped {
            el.border_1()
        } else {
            el.border_2()
        }
    })
    .when(!active && !remapped && lit_ring, |el| {
        el.bg(t.primary.opacity(0.08))
            .border_1()
            .border_color(t.primary.opacity(0.32))
    })
}

fn caption_under(
    (w, h): (f32, f32),
    (lx, ly): (f32, f32),
    lit_on: bool,
    label: &'static str,
    t: &OverlayTheme,
) -> AnyElement {
    div()
        .absolute()
        .left(rems(w * lx - 2.0))
        .top(rems(h * ly - 0.55))
        .w(rems(4.0))
        .h(rems(1.1))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(if lit_on { t.fg_main } else { t.unlit_fg })
        .child(label)
        .into_any_element()
}

fn render_test_stick_well(
    hit_id: &'static str,
    (w, h): (f32, f32),
    (sx, sy): (f32, f32),
    well_d: f32,
    stick_xy: (f32, f32),
    is_act: bool,
    t: &OverlayTheme,
) -> AnyElement {
    let mag = stick_xy.0.hypot(stick_xy.1);
    let puck_d = well_d * 0.46;
    let travel = (well_d - puck_d) * 0.48;
    let px_off = stick_xy.0.clamp(-1.0, 1.0) * travel;
    let py_off = stick_xy.1.clamp(-1.0, 1.0) * travel;
    let dot_color = if mag <= 0.04 {
        t.success
    } else if mag < 0.35 {
        t.warning
    } else {
        t.primary
    };

    div()
        .id(hit_id)
        .absolute()
        .left(rems(w * sx - well_d * 0.5))
        .top(rems(h * sy - well_d * 0.5))
        .w(rems(well_d))
        .h(rems(well_d))
        .rounded_full()
        .bg(t.bg.opacity(0.72))
        .border_1()
        .border_color(if is_act { t.ring } else { t.border })
        .child(
            div()
                .absolute()
                .left(rems(well_d * 0.12))
                .right(rems(well_d * 0.12))
                .top(rems(well_d * 0.5))
                .h(px(1.0))
                .bg(t.fg_muted.opacity(0.22)),
        )
        .child(
            div()
                .absolute()
                .top(rems(well_d * 0.12))
                .bottom(rems(well_d * 0.12))
                .left(rems(well_d * 0.5))
                .w(px(1.0))
                .bg(t.fg_muted.opacity(0.22)),
        )
        .child(
            div()
                .absolute()
                .left(rems((well_d - puck_d) * 0.5 + px_off))
                .top(rems((well_d - puck_d) * 0.5 + py_off))
                .w(rems(puck_d))
                .h(rems(puck_d))
                .rounded_full()
                .bg(if is_act { t.primary } else { t.secondary })
                .border_2()
                .border_color(if is_act { t.ring } else { dot_color })
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(rems(0.32)).rounded_full().bg(if is_act {
                    t.fg_primary
                } else {
                    dot_color
                })),
        )
        .into_any_element()
}

impl ButtonMapPanel {
    fn part_hover_target(
        &self,
        id: impl Into<ElementId>,
        part: Part,
        (left, top, w, h): (f32, f32, f32, f32),
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id.into())
            .absolute()
            .left(rems(left))
            .top(rems(top))
            .w(rems(w))
            .h(rems(h))
            .when(interactive, |d| d.cursor_pointer())
            .flex()
            .items_center()
            .justify_center()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    if this.hovered_part != Some(part) {
                        this.hovered_part = Some(part);
                        this.hovered_shortcut = None;
                        cx.notify();
                    }
                } else if this.hovered_part == Some(part) {
                    this.hovered_part = None;
                    cx.notify();
                }
            }))
    }

    fn attach_game_button_click(
        &self,
        el: Stateful<Div>,
        button: PadButton,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        el.on_click(cx.listener(move |this, _, window, cx| {
            if let Some(logical) = this.editing_game_btn {
                this.assign_game_button(logical, button, cx);
            } else {
                this.start_editing_game(button, window, cx);
            }
        }))
    }

    pub(in crate::controller_map) fn build_front_overlays(
        &self,
        spec: &OverlaySpec<'_>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (shape, shown, size @ (w, h), lit, active, remapped_mask) = (
            spec.shape,
            spec.shown,
            spec.size,
            spec.lit,
            spec.active,
            spec.remapped_mask,
        );
        let is_test = self.mode == PanelMode::Test;
        let is_games = self.mode == PanelMode::Games;
        let is_overview = self.mode == PanelMode::Overview;
        let t = OverlayTheme::from_cx(is_overview, cx);

        let button_is_active = |btn: PadButton| {
            active.contains(&Part::Button(btn)) || (is_test && spec.live.is_pressed(btn))
        };
        let button_is_remapped =
            |btn: PadButton| is_games && (remapped_mask & button_bit(btn)) != 0;

        let mut overlays: Vec<AnyElement> = Vec::with_capacity(28);

        // Rumble grip ripple rings in Test mode and during Overview quick test.
        if (is_test || is_overview)
            && let Some(side) = spec.rumble
        {
            let ripple = |gx: f32, gy: f32, color: Hsla| {
                let d = w * 0.14;
                div()
                    .absolute()
                    .left(rems(w * gx - d * 0.5))
                    .top(rems(h * gy - d * 0.5))
                    .w(rems(d))
                    .h(rems(d))
                    .rounded_full()
                    .bg(color.opacity(0.18))
                    .border_2()
                    .border_color(color.opacity(0.85))
                    .into_any_element()
            };
            if matches!(side, RumbleSide::Left | RumbleSide::Both) {
                overlays.push(ripple(0.155, 0.77, t.primary));
            }
            if matches!(side, RumbleSide::Right | RumbleSide::Both) {
                overlays.push(ripple(0.845, 0.77, t.success));
            }
        }

        // Rear triggers (LT / RT, L2 / R2, ZL / ZR) hugged tightly onto the sculpted SVG paddles.
        for button in [PadButton::LeftTrigger, PadButton::RightTrigger] {
            let part = Part::Button(button);
            let (sx, sy) = drawing::spot(shape, part);
            let (hw, hh) = (w * 0.145, h * 0.082);
            let is_act = button_is_active(button);
            let is_rem = button_is_remapped(button);
            let is_lit = lit.contains(&part);
            let label = shown.button_label(button);

            let mut hit = self
                .part_hover_target(
                    ElementId::Name(format!("ctrl-hit-{}", button.id()).into()),
                    part,
                    (w * sx - hw * 0.5, h * (sy + 0.008) - hh * 0.5, hw, hh),
                    is_games,
                    cx,
                )
                .rounded_t(rems(0.70))
                .rounded_b(rems(0.22))
                .overflow_hidden();

            if is_test {
                let val = if button == PadButton::LeftTrigger {
                    spec.live.left_trigger
                } else {
                    spec.live.right_trigger
                }
                .clamp(0.0, 1.0);
                let pulled = val > 0.02;
                hit = hit
                    .when(pulled, |el| el.border_1().border_color(t.success))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(relative(val))
                            .bg(t.success.opacity(0.62)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_bold()
                            .text_color(if val > 0.45 {
                                t.fg_primary
                            } else if pulled {
                                t.fg_main
                            } else {
                                t.fg_muted
                            })
                            .child(label),
                    );
            } else {
                hit = style_hit_state(hit, is_act, is_rem, false, false, &t);
                if is_games {
                    hit = self.attach_game_button_click(hit, button, cx);
                }
                hit = hit
                    .when(w >= 32.0, |el| el.text_sm())
                    .when(w < 32.0, |el| el.text_xs())
                    .font_bold()
                    .text_color(t.label_color(is_act, is_rem || is_lit))
                    .child(label);
            }
            overlays.push(hit.into_any_element());
        }

        // Face, shoulder, and start/select overlays.
        for button in REBINDABLE {
            let part = Part::Button(button);
            let (sx, sy) = drawing::spot(shape, part);
            let under_capsule = matches!(button, PadButton::Select | PadButton::Start);
            let is_shoulder = matches!(button, PadButton::LeftShoulder | PadButton::RightShoulder);
            let is_act = button_is_active(button);
            let is_rem = button_is_remapped(button);
            let is_lit = lit.contains(&part);
            let label = shown.button_label(button);
            let (hw, hh) = match button {
                PadButton::LeftShoulder | PadButton::RightShoulder => (w * 0.168, h * 0.068),
                PadButton::Select | PadButton::Start => (w * 0.052, w * 0.052),
                _ => (w * 0.070, w * 0.070),
            };

            let mut hit = style_hit_state(
                self.part_hover_target(
                    ElementId::Name(format!("ctrl-hit-{}", button.id()).into()),
                    part,
                    (w * sx - hw * 0.5, h * sy - hh * 0.5, hw, hh),
                    is_games || is_overview,
                    cx,
                )
                .rounded_full(),
                is_act,
                is_rem,
                is_lit && !is_test && !is_shoulder,
                false,
                &t,
            );

            if is_games {
                hit = self.attach_game_button_click(hit, button, cx);
            } else if is_overview {
                hit = hit.on_click(cx.listener(move |this, _, window, cx| {
                    this.on_overview_svg_button_click(button, window, cx);
                }));
            }

            hit = hit.when(!under_capsule, |el| {
                el.when(w >= 32.0, |el| el.text_sm())
                    .when(w < 32.0, |el| el.text_xs())
                    .font_bold()
                    .text_color(t.label_color(is_act, is_rem || is_lit))
                    .child(label)
            });
            overlays.push(hit.into_any_element());

            if under_capsule {
                overlays.push(caption_under(
                    size,
                    drawing::label_spot(shape, part),
                    is_act || is_rem || is_lit,
                    label,
                    &t,
                ));
            }
        }

        // Thumbsticks: live deadzone wells in Test mode, click targets in Games/Overview.
        let (srx, _) = drawing::stick_radius_fraction();
        let well_d = w * srx * 2.35;
        let stick_specs = [
            (
                true,
                "ctrl-hit-lstick",
                Part::LeftStick,
                PadButton::LeftStickClick,
                spec.live.left_stick,
            ),
            (
                false,
                "ctrl-hit-rstick",
                Part::RightStick,
                PadButton::RightStickClick,
                spec.live.right_stick,
            ),
        ];
        for (is_left, hit_id, stick_part, click_btn, stick_xy) in stick_specs {
            let spot @ (sx, sy) = drawing::spot(shape, stick_part);
            let click_part = if is_games || is_test {
                Part::Button(click_btn)
            } else {
                stick_part
            };
            let is_act = button_is_active(click_btn) || active.contains(&stick_part);
            let is_rem = button_is_remapped(click_btn);

            if is_test {
                overlays.push(render_test_stick_well(
                    hit_id, size, spot, well_d, stick_xy, is_act, &t,
                ));
            } else if is_left || is_games {
                let d = w * 0.105;
                let mut hit = style_hit_state(
                    self.part_hover_target(
                        hit_id,
                        click_part,
                        (w * sx - d * 0.5, h * sy - d * 0.5, d, d),
                        is_games,
                        cx,
                    )
                    .rounded_full(),
                    is_act,
                    is_rem,
                    false,
                    false,
                    &t,
                )
                .when(w >= 32.0, |el| el.text_sm())
                .when(w < 32.0, |el| el.text_xs())
                .font_bold()
                .text_color(t.label_color(is_act, is_rem || lit.contains(&click_part)))
                .child(if is_games {
                    calibration_cap_label(click_btn, shown)
                } else {
                    "L".into()
                });
                if is_games {
                    hit = self.attach_game_button_click(hit, click_btn, cx);
                }
                overlays.push(hit.into_any_element());
            }
        }

        // D-pad arms.
        if is_games || is_test {
            for dir in [
                PadButton::DPadUp,
                PadButton::DPadDown,
                PadButton::DPadLeft,
                PadButton::DPadRight,
            ] {
                let dpart = Part::Button(dir);
                let (dx, d_y) = drawing::spot(shape, dpart);
                let arm = w * 0.056;
                let mut hit = style_hit_state(
                    self.part_hover_target(
                        ElementId::Name(format!("ctrl-hit-{}", dir.id()).into()),
                        dpart,
                        (w * dx - arm * 0.5, h * d_y - arm * 0.5, arm, arm),
                        is_games,
                        cx,
                    )
                    .rounded(rems(0.25)),
                    button_is_active(dir),
                    button_is_remapped(dir),
                    false,
                    true,
                    &t,
                );
                if is_games {
                    hit = self.attach_game_button_click(hit, dir, cx);
                }
                overlays.push(hit.into_any_element());
            }
        } else {
            let (ux, uy) = drawing::spot(shape, Part::Button(PadButton::DPadUp));
            let (_, dy) = drawing::spot(shape, Part::Button(PadButton::DPadDown));
            let d = w * 0.14;
            let dpad_act = active.contains(&Part::Button(PadButton::DPadUp))
                || active.contains(&Part::Button(PadButton::DPadLeft));
            let dpad_lit = lit.contains(&Part::Button(PadButton::DPadUp))
                || lit.contains(&Part::Button(PadButton::DPadLeft));
            overlays.push(
                self.part_hover_target(
                    "ctrl-hit-dpad",
                    Part::Button(PadButton::DPadUp),
                    (w * ux - d * 0.5, h * ((uy + dy) * 0.5) - d * 0.5, d, d),
                    false,
                    cx,
                )
                .rounded_full()
                .when(dpad_act, |el| el.border_2().border_color(t.ring))
                .when(!dpad_act && dpad_lit, |el| {
                    el.bg(t.primary.opacity(0.08))
                        .border_1()
                        .border_color(t.primary.opacity(0.32))
                })
                .into_any_element(),
            );
        }

        // Guide / PS / Home button.
        let guide = Part::Button(PadButton::Guide);
        let (gx, gy) = drawing::spot(shape, guide);
        let guide_act = button_is_active(PadButton::Guide);
        let guide_rem = button_is_remapped(PadButton::Guide);
        let gd = w * 0.072;
        let mut guide_hit = style_hit_state(
            self.part_hover_target(
                "ctrl-hit-guide",
                guide,
                (w * gx - gd * 0.5, h * gy - gd * 0.5, gd, gd),
                is_games,
                cx,
            )
            .rounded_full(),
            guide_act,
            guide_rem,
            false,
            false,
            &t,
        );
        if is_games {
            guide_hit = self.attach_game_button_click(guide_hit, PadButton::Guide, cx);
        }
        let guide_cap = caption_under(
            size,
            drawing::label_spot(shape, guide),
            guide_act || guide_rem || lit.contains(&guide),
            guide_label(shown),
            &t,
        );
        overlays.extend([guide_hit.into_any_element(), guide_cap]);

        overlays
    }
}

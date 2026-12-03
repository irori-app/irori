//! Interactive SVG overlay hitboxes, live telemetry layers, and Big Picture callout pills.

//! Hero interactive controller diagram stage with zero-lag cached base SVGs,
//! GPU-composited button/stick/trigger/rumble overlays, flanking callouts or
//! unified tester wings, and contextual bottom dock.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, relative, rems,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, REBINDABLE};
use irori_bigpicture::gamepad::drawing::{self, Part};
use irori_bigpicture::gamepad::telemetry::button_bit;
use irori_bigpicture::gamepad::{ControllerKind, GamepadInput, PadButton};
use irori_ui::i18n::t;

use super::super::calibrate::RumbleSide;
use super::super::overview::OverviewContext;
use super::super::wizard::calibration_cap_label;
use super::super::{
    ButtonMapPanel, Job, PanelMode, Place, entry_for_part, guide_label, is_rebindable,
    is_round_button, job_title, render_keycap,
};

use super::OverlaySpec;

impl ButtonMapPanel {
    fn part_hover_target(
        &self,
        id: impl Into<ElementId>,
        part: Part,
        (left, top, w, h): (f32, f32, f32, f32),
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        div()
            .id(id.into())
            .absolute()
            .left(rems(left))
            .top(rems(top))
            .w(rems(w))
            .h(rems(h))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let next = hovered.then_some(part);
                if this.hovered_part != next {
                    this.hovered_part = next;
                    if next.is_some() {
                        this.hovered_job = None;
                        this.hovered_game_btn = None;
                    }
                    cx.notify();
                }
            }))
    }

    pub(in crate::controller_map) fn build_front_overlays(
        &self,
        spec: &OverlaySpec<'_>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (shape, shown, (w, h), lit, active, remapped_mask, chord_guide) = (
            spec.shape,
            spec.shown,
            spec.size,
            spec.lit,
            spec.active,
            spec.remapped_mask,
            spec.chord_guide,
        );
        let (fg_main, fg_muted, fg_primary, primary, ring, border, success, warning, bg, secondary) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.primary_foreground,
                theme.primary,
                theme.ring,
                theme.border,
                theme.success,
                theme.warning,
                theme.background,
                theme.secondary,
            )
        };
        let is_cal = self.place == Place::Calibrate;
        let is_games = self.place == Place::Games;
        let is_overview = self.mode == PanelMode::Overview;
        let unlit_fg = if is_overview {
            fg_muted.opacity(0.32)
        } else {
            fg_muted
        };

        let button_is_active = |btn: PadButton| {
            let part = Part::Button(btn);
            active.contains(&part)
                || (is_cal && spec.live.is_pressed(btn))
                || (chord_guide && btn == PadButton::Guide)
        };
        let button_is_remapped =
            |btn: PadButton| is_games && (remapped_mask & button_bit(btn)) != 0;

        let caption_under = |lx: f32, ly: f32, lit_on: bool, label: &'static str| {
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
                .text_color(if lit_on { fg_main } else { unlit_fg })
                .child(label)
                .into_any_element()
        };

        let mut overlays: Vec<AnyElement> = Vec::with_capacity(28);

        // Playful rumble grip ripple rings in Calibrate mode.
        if is_cal && let Some(side) = spec.rumble {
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
                overlays.push(ripple(0.155, 0.77, primary));
            }
            if matches!(side, RumbleSide::Right | RumbleSide::Both) {
                overlays.push(ripple(0.845, 0.77, success));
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
                    (w * sx - hw * 0.5, h * sy - hh * 0.5, hw, hh),
                    cx,
                )
                .rounded_t(rems(0.70))
                .rounded_b(rems(0.22))
                .overflow_hidden();

            if is_cal {
                let val = if button == PadButton::LeftTrigger {
                    spec.live.left_trigger
                } else {
                    spec.live.right_trigger
                }
                .clamp(0.0, 1.0);
                let pulled = val > 0.02;
                hit = hit
                    .when(pulled, |el| el.border_1().border_color(success))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(relative(val))
                            .bg(success.opacity(0.62)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_bold()
                            .text_color(if val > 0.45 {
                                fg_primary
                            } else if pulled {
                                fg_main
                            } else {
                                fg_muted
                            })
                            .child(label),
                    );
            } else {
                let text_color = if is_act {
                    fg_primary
                } else if is_rem {
                    fg_main
                } else {
                    unlit_fg
                };
                hit = hit
                    .when(is_act, |el| el.bg(primary).border_2().border_color(ring))
                    .when(!is_act && is_rem, |el| {
                        el.bg(primary.opacity(0.28))
                            .border_2()
                            .border_color(primary.opacity(0.82))
                    })
                    .when(is_games, |el| {
                        el.on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(logical) = this.editing_game_btn {
                                this.assign_game_button(logical, button, cx);
                            } else {
                                this.start_editing_game(button, window, cx);
                            }
                        }))
                    })
                    .text_xs()
                    .font_bold()
                    .text_color(if is_lit && !is_act && !is_rem {
                        fg_main
                    } else {
                        text_color
                    })
                    .child(label);
            }
            overlays.push(hit.into_any_element());
        }

        // Face, shoulder, and start/select interactive GPU overlays.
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
            let text_color = if is_act {
                fg_primary
            } else if is_rem || is_lit {
                fg_main
            } else {
                unlit_fg
            };

            let mut hit = self
                .part_hover_target(
                    ElementId::Name(format!("ctrl-hit-{}", button.id()).into()),
                    part,
                    (w * sx - hw * 0.5, h * sy - hh * 0.5, hw, hh),
                    cx,
                )
                .rounded_full()
                .when(is_act, |el| el.bg(primary).border_2().border_color(ring))
                .when(!is_act && is_rem, |el| {
                    el.bg(primary.opacity(0.28))
                        .border_2()
                        .border_color(primary.opacity(0.82))
                })
                .when(
                    !is_act && !is_rem && is_lit && !is_cal && !is_shoulder,
                    |el| {
                        el.bg(primary.opacity(0.08))
                            .border_1()
                            .border_color(primary.opacity(0.32))
                    },
                );

            let overview_chord_view = self.mode == PanelMode::Overview
                && matches!(
                    self.overview_ctx,
                    OverviewContext::InGame | OverviewContext::OutsideGames
                );
            if !is_cal && !overview_chord_view {
                hit = hit.on_click(cx.listener(move |this, _, window, cx| {
                    if this.place == Place::Games {
                        if let Some(logical) = this.editing_game_btn {
                            this.assign_game_button(logical, button, cx);
                        } else {
                            this.start_editing_game(button, window, cx);
                        }
                        return;
                    }
                    if let Some(job) = this.editing_job {
                        this.assign(job, button, window, cx);
                        return;
                    }
                    let map = ButtonMap::from_prefs(&Self::prefs(cx));
                    let actual = Self::actual_kind(cx);
                    if let Some(entry) = entry_for_part(this.place, part, &map, actual)
                        && is_rebindable(this.place, entry.job)
                        && let Job::Input(job) = entry.job
                    {
                        this.start_editing(job, window, cx);
                    }
                }));
            }

            hit = hit.when(!under_capsule, |el| {
                el.text_xs().font_bold().text_color(text_color).child(label)
            });
            overlays.push(hit.into_any_element());

            if under_capsule {
                let (lx, ly) = drawing::label_spot(shape, part);
                overlays.push(caption_under(lx, ly, is_act || is_rem || is_lit, label));
            }
        }

        // Thumbsticks: in Calibrate mode, draw LIVE deadzone circles & moving stick pucks
        // directly inside the SVG thumbstick wells!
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
            let (sx, sy) = drawing::spot(shape, stick_part);
            let click_part = if is_games || is_cal {
                Part::Button(click_btn)
            } else {
                stick_part
            };
            let is_act = button_is_active(click_btn) || active.contains(&stick_part);
            let is_rem = button_is_remapped(click_btn);

            if is_cal {
                let mag = stick_xy.0.hypot(stick_xy.1);
                let puck_d = well_d * 0.46;
                let travel = (well_d - puck_d) * 0.48;
                let px_off = stick_xy.0.clamp(-1.0, 1.0) * travel;
                let py_off = stick_xy.1.clamp(-1.0, 1.0) * travel;
                let dot_color = if mag <= 0.04 {
                    success
                } else if mag < 0.35 {
                    warning
                } else {
                    primary
                };

                let well = div()
                    .id(hit_id)
                    .absolute()
                    .left(rems(w * sx - well_d * 0.5))
                    .top(rems(h * sy - well_d * 0.5))
                    .w(rems(well_d))
                    .h(rems(well_d))
                    .rounded_full()
                    .bg(bg.opacity(0.72))
                    .border_1()
                    .border_color(if is_act { ring } else { border })
                    // Crosshair guides.
                    .child(
                        div()
                            .absolute()
                            .left(rems(well_d * 0.12))
                            .right(rems(well_d * 0.12))
                            .top(rems(well_d * 0.5))
                            .h(px(1.0))
                            .bg(fg_muted.opacity(0.22)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(rems(well_d * 0.12))
                            .bottom(rems(well_d * 0.12))
                            .left(rems(well_d * 0.5))
                            .w(px(1.0))
                            .bg(fg_muted.opacity(0.22)),
                    )
                    // Live moving stick cap puck!
                    .child(
                        div()
                            .absolute()
                            .left(rems((well_d - puck_d) * 0.5 + px_off))
                            .top(rems((well_d - puck_d) * 0.5 + py_off))
                            .w(rems(puck_d))
                            .h(rems(puck_d))
                            .rounded_full()
                            .bg(if is_act { primary } else { secondary })
                            .border_2()
                            .border_color(if is_act { ring } else { dot_color })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().size(rems(0.32)).rounded_full().bg(if is_act {
                                fg_primary
                            } else {
                                dot_color
                            })),
                    )
                    .into_any_element();
                overlays.push(well);
            } else if is_left || is_games {
                let d = w * 0.105;
                let mut hit = self
                    .part_hover_target(
                        hit_id,
                        click_part,
                        (w * sx - d * 0.5, h * sy - d * 0.5, d, d),
                        cx,
                    )
                    .rounded_full()
                    .when(is_act, |el| el.bg(primary).border_2().border_color(ring))
                    .when(!is_act && is_rem, |el| {
                        el.bg(primary.opacity(0.28))
                            .border_2()
                            .border_color(primary.opacity(0.82))
                    })
                    .text_xs()
                    .font_bold()
                    .text_color(if is_act {
                        fg_primary
                    } else if is_rem || lit.contains(&click_part) {
                        fg_main
                    } else {
                        unlit_fg
                    })
                    .child(if is_games {
                        calibration_cap_label(click_btn, shown)
                    } else {
                        "L".into()
                    });
                if is_games {
                    hit = hit.on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(logical) = this.editing_game_btn {
                            this.assign_game_button(logical, click_btn, cx);
                        } else {
                            this.start_editing_game(click_btn, window, cx);
                        }
                    }));
                }
                overlays.push(hit.into_any_element());
            }
        }

        // D-pad arms.
        if is_games || is_cal {
            for dir in [
                PadButton::DPadUp,
                PadButton::DPadDown,
                PadButton::DPadLeft,
                PadButton::DPadRight,
            ] {
                let dpart = Part::Button(dir);
                let (dx, d_y) = drawing::spot(shape, dpart);
                let is_act = button_is_active(dir);
                let is_rem = button_is_remapped(dir);
                let arm = w * 0.056;
                let mut hit = self
                    .part_hover_target(
                        ElementId::Name(format!("ctrl-hit-{}", dir.id()).into()),
                        dpart,
                        (w * dx - arm * 0.5, h * d_y - arm * 0.5, arm, arm),
                        cx,
                    )
                    .rounded(rems(0.25))
                    .when(is_act, |el| el.bg(primary).border_2().border_color(ring))
                    .when(!is_act && is_rem, |el| {
                        el.bg(primary.opacity(0.28))
                            .border_1()
                            .border_color(primary.opacity(0.82))
                    });
                if is_games {
                    hit = hit.on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(logical) = this.editing_game_btn {
                            this.assign_game_button(logical, dir, cx);
                        } else {
                            this.start_editing_game(dir, window, cx);
                        }
                    }));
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
            let dpad_hit = self
                .part_hover_target(
                    "ctrl-hit-dpad",
                    Part::Button(PadButton::DPadUp),
                    (w * ux - d * 0.5, h * ((uy + dy) * 0.5) - d * 0.5, d, d),
                    cx,
                )
                .rounded_full()
                .when(dpad_act, |el| el.border_2().border_color(ring))
                .when(!dpad_act && dpad_lit, |el| {
                    el.bg(primary.opacity(0.08))
                        .border_1()
                        .border_color(primary.opacity(0.32))
                })
                .into_any_element();
            overlays.push(dpad_hit);
        }

        // Guide / PS / Home button.
        let guide = Part::Button(PadButton::Guide);
        let (gx, gy) = drawing::spot(shape, guide);
        let (glx, gly) = drawing::label_spot(shape, guide);
        let guide_act = button_is_active(PadButton::Guide);
        let guide_rem = button_is_remapped(PadButton::Guide);
        let gd = w * 0.072;
        let mut guide_hit = self
            .part_hover_target(
                "ctrl-hit-guide",
                guide,
                (w * gx - gd * 0.5, h * gy - gd * 0.5, gd, gd),
                cx,
            )
            .rounded_full()
            .when(guide_act, |el| el.bg(primary).border_2().border_color(ring))
            .when(!guide_act && guide_rem, |el| {
                el.bg(primary.opacity(0.28))
                    .border_2()
                    .border_color(primary.opacity(0.82))
            })
            .when(chord_guide, |el| {
                el.text_xs().font_bold().text_color(fg_primary).child("+")
            });
        if is_games {
            guide_hit = guide_hit.on_click(cx.listener(|this, _, window, cx| {
                if let Some(logical) = this.editing_game_btn {
                    this.assign_game_button(logical, PadButton::Guide, cx);
                } else {
                    this.start_editing_game(PadButton::Guide, window, cx);
                }
            }));
        }
        let guide_cap = caption_under(
            glx,
            gly,
            guide_act || guide_rem || lit.contains(&guide) || chord_guide,
            guide_label(shown),
        );
        overlays.extend([guide_hit.into_any_element(), guide_cap]);

        overlays
    }

    pub(super) fn render_irori_callout_pill(
        &self,
        job: Job,
        map: &ButtonMap,
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, muted_fg, fg, primary, bg, radius) = (
            theme.border,
            theme.muted_foreground,
            theme.foreground,
            theme.primary,
            theme.background,
            theme.radius,
        );
        let rebindable = is_rebindable(Place::Irori, job);
        let editing = matches!(job, Job::Input(i) if self.editing_job == Some(i));
        let highlighted = editing
            || self.hovered_job == Some(job)
            || self
                .hovered_part
                .is_some_and(|p| super::super::parts_for_job(job, map, actual).contains(&p));

        let (cap_label, round) = match job {
            Job::Move => (t("settings.controller_map.dpad_and_stick"), false),
            Job::Input(GamepadInput::Guide) => (guide_label(shown).into(), false),
            Job::Input(input) => match map.button_for(input, actual) {
                Some(b) => (shown.button_label(b).into(), is_round_button(b)),
                None => (t("settings.controller_map.no_button"), false),
            },
            Job::Chord(_) => ("+".into(), false),
        };
        let sub = if rebindable {
            t("settings.controller_map.change")
        } else {
            t("settings.controller_map.fixed")
        };

        let mut pill = h_flex()
            .id(ElementId::Name(format!("irori-pill-{job:?}").into()))
            .w_full()
            .px_2p5()
            .py_1p5()
            .gap_2()
            .items_center()
            .justify_between()
            .rounded(radius)
            .bg(if editing {
                primary.opacity(0.16)
            } else if highlighted {
                primary.opacity(0.10)
            } else {
                bg.opacity(0.65)
            })
            .border_1()
            .border_color(if editing {
                primary
            } else if highlighted {
                primary.opacity(0.55)
            } else {
                border
            })
            .when(rebindable, |el| el.cursor_pointer())
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let next = hovered.then_some(job);
                if this.hovered_job != next {
                    this.hovered_job = next;
                    if next.is_some() {
                        this.hovered_part = None;
                    }
                    cx.notify();
                }
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(fg)
                            .truncate()
                            .child(job_title(job)),
                    )
                    .child(div().text_xs().text_color(muted_fg).truncate().child(sub)),
            )
            .child(render_keycap(cap_label, round, highlighted || editing, cx));

        if let Job::Input(input) = job
            && rebindable
        {
            pill = pill.on_click(cx.listener(move |this, _, window, cx| {
                if this.editing_job == Some(input) {
                    this.stop_editing(cx);
                } else {
                    this.start_editing(input, window, cx);
                }
            }));
        }
        pill.into_any_element()
    }
}

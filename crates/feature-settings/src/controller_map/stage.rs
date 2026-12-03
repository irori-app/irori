//! Hero interactive controller diagram stage with zero-lag cached base SVGs,
//! GPU-composited button/stick/trigger/rumble overlays, flanking callouts or
//! unified tester wings, and contextual bottom dock.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Hsla, Image, ImageFormat, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, img, px,
    relative, rems,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, CALIBRATION_ORDER, REBINDABLE};
use irori_bigpicture::gamepad::drawing::{self, Colours, Part, Shape};
use irori_bigpicture::gamepad::telemetry::button_bit;
use irori_bigpicture::gamepad::{
    ControllerInfo, ControllerKind, GamepadInput, LivePadSnapshot, PadButton,
};
use irori_core::controller_prefs::ControllerPrefs;
use irori_ui::i18n::{t, t_args};

use crate::appearance::hex;
use crate::controllers::render_connection_badge;

use super::calibrate::RumbleSide;
use super::overview::OverviewContext;
use super::wizard::{calibration_button_name, calibration_cap_label};
use super::{
    ButtonMapPanel, Job, PanelMode, Place, entries, entry_for_part, guide_label, is_rebindable,
    is_round_button, job_label, job_title, layout_family_name, lit_parts, render_keycap, wizard,
};

const HERO_WIDTH_FLANKED_REM: f32 = 20.5;
const HERO_WIDTH_SOLO_REM: f32 = 25.0;

pub(super) struct OverlaySpec<'a> {
    pub(super) shape: Shape,
    pub(super) shown: ControllerKind,
    pub(super) size: (f32, f32),
    pub(super) lit: &'a [Part],
    pub(super) active: &'a [Part],
    pub(super) remapped_mask: u32,
    pub(super) chord_guide: bool,
    pub(super) live: &'a LivePadSnapshot,
    pub(super) rumble: Option<RumbleSide>,
}

fn readout_line(text: SharedString, color: Hsla, bold: bool) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .text_xs()
        .text_color(color)
        .when(bold, |d| d.font_medium())
        .debug_selector(|| "controller-stage-readout-text".into())
        .child(text)
        .into_any_element()
}

pub(super) struct HeroStageCtx<'a> {
    pub(super) prefs: &'a ControllerPrefs,
    pub(super) map: &'a ButtonMap,
    pub(super) pad: &'a ControllerInfo,
    pub(super) primary_pad: Option<ControllerInfo>,
    pub(super) actual: ControllerKind,
    pub(super) shown: ControllerKind,
    pub(super) live: &'a LivePadSnapshot,
}

impl ButtonMapPanel {
    /// Cached static base SVG rasterized at most once per `(Shape, Colours)`.
    pub(super) fn base_svg_image(&mut self, shape: Shape, colours: &Colours) -> Arc<Image> {
        let key = (shape, colours.clone());
        if let Some(existing) = self.base_svgs.get(&key) {
            return Arc::clone(existing);
        }
        let svg = drawing::svg_base(shape, colours);
        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
        // Keep cache strictly bounded (3 shapes * 2 themes = 6).
        if self.base_svgs.len() >= 12 {
            self.base_svgs.clear();
        }
        self.base_svgs.insert(key, Arc::clone(&image));
        image
    }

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

    pub(super) fn build_front_overlays(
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

    fn render_irori_callout_pill(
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
                .is_some_and(|p| super::parts_for_job(job, map, actual).contains(&p));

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

    /// Render the Hero controller stage: header + 3-column arena (flanking callouts
    /// + large cached Hero SVG with `Remap with controller` nestled between grips)
    /// + contextual bottom dock.
    pub(super) fn render_hero_stage(
        &mut self,
        ctx: HeroStageCtx<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let HeroStageCtx {
            prefs,
            map,
            pad,
            primary_pad,
            actual,
            shown,
            live,
        } = ctx;
        let theme = cx.theme();
        let (fg_main, fg_muted, primary, border, bg, body, muted, ring, success, radius_lg) = (
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.border,
            theme.background,
            theme.secondary,
            theme.muted,
            theme.ring,
            theme.success,
            theme.radius_lg,
        );

        let shape = Shape::of(shown);
        let colours = Colours {
            body: hex(body),
            outline: hex(border),
            part: hex(muted),
            lit: hex(body.blend(primary.opacity(0.24))),
            lit_stroke: hex(body.blend(primary.opacity(0.68))),
            active: hex(primary),
            ring: hex(ring),
        };
        let lit = lit_parts(self.place, map, actual);
        let active = self.active_parts(map, actual);
        let chord_guide =
            self.place == Place::Irori && matches!(self.hovered_job, Some(Job::Chord(_)));

        let active_profile = prefs.active_game_profile_id();
        let pad_id = pad.identity();
        let mut remapped_mask = 0u32;
        if self.place == Place::Games {
            for btn in CALIBRATION_ORDER {
                if ButtonMap::physical_for_game_profile(prefs, active_profile, btn, &pad_id) != btn
                {
                    remapped_mask |= button_bit(btn);
                }
            }
        }
        let box_w = if self.place == Place::Games {
            HERO_WIDTH_SOLO_REM
        } else {
            HERO_WIDTH_FLANKED_REM
        };
        let box_h = box_w * drawing::HEIGHT / drawing::WIDTH;

        let cur_image = self.base_svg_image(shape, &colours);
        let spec = OverlaySpec {
            shape,
            shown,
            size: (box_w, box_h),
            lit: &lit,
            active: &active,
            remapped_mask,
            chord_guide,
            live,
            rumble: self.calibrate.active_rumble(),
        };
        let overlays = self.build_front_overlays(&spec, cx);

        // `Remap with controller` button nestled in the natural cradle between the grips!
        let cradle_remap = (self.place != Place::Calibrate).then(|| {
            let target_pad = primary_pad.clone();
            let disabled = target_pad.is_none();
            let label_text = t("settings.controller_map.remap_with_controller");
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(rems(box_h * 0.80))
                .flex()
                .justify_center()
                .child(
                    Button::new("controller-remap-wizard")
                        .primary()
                        .small()
                        .rounded_full()
                        .h_8()
                        .px_3p5()
                        .accessibility_label(label_text.clone())
                        .disabled(disabled)
                        .when(disabled, |btn| {
                            btn.tooltip(t("settings.controller_map.remap_connect_tooltip"))
                        })
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(IconName::Gamepad2).small())
                                .child(div().text_xs().font_semibold().child(label_text))
                                .when(!disabled, |row| {
                                    row.child(div().size_1p5().rounded_full().bg(success))
                                }),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let Some(target) = target_pad.clone() else {
                                return;
                            };
                            this.stop_editing(cx);
                            let target_profile = (this.place == Place::Games).then(|| {
                                ButtonMapPanel::prefs(cx)
                                    .active_game_profile_id()
                                    .to_owned()
                            });
                            wizard::open_calibration_wizard_for_profile(
                                target,
                                target_profile,
                                window,
                                cx,
                            );
                        })),
                )
        });

        let diagram = div()
            .image_cache(self.images.clone())
            .relative()
            .flex_shrink_0()
            .w(rems(box_w))
            .h(rems(box_h))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(rems(box_w))
                    .h(rems(box_h))
                    .child(img(cur_image).size_full())
                    .children(overlays),
            )
            .children(cradle_remap);

        let editing = self.editing_job.is_some() || self.editing_game_btn.is_some();
        let stage_conn_badge = primary_pad
            .as_ref()
            .and_then(|p| render_connection_badge("controller-stage-connection", p.connection, cx));
        let stage_top = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(fg_main)
                            .child(layout_family_name(shown)),
                    )
                    .children(stage_conn_badge)
                    .child(
                        div()
                            .text_xs()
                            .text_color(fg_muted)
                            .child(t(match self.place {
                                Place::Irori => "settings.controller_map.scope_irori",
                                Place::Games => "settings.controller_map.scope_games",
                                Place::Calibrate => "settings.controller_map.scope_calibrate",
                            })),
                    ),
            )
            .when(self.place == Place::Calibrate, |row| {
                row.child(self.render_cal_header_badges(live, primary_pad.is_some(), cx))
            });

        let arena: AnyElement = match self.place {
            Place::Irori => {
                let left_col = v_flex()
                    .flex_1()
                    .min_w(rems(10.5))
                    .max_w(rems(14.5))
                    .gap_2()
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::PrevPage),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Menu),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(Job::Move, map, actual, shown, cx))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Guide),
                        map,
                        actual,
                        shown,
                        cx,
                    ));
                let right_col = v_flex()
                    .flex_1()
                    .min_w(rems(10.5))
                    .max_w(rems(14.5))
                    .gap_2()
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::NextPage),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Search),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Alt),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Back),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Confirm),
                        map,
                        actual,
                        shown,
                        cx,
                    ));
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(left_col)
                    .child(diagram)
                    .child(right_col)
                    .into_any_element()
            }
            Place::Games => h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_center()
                .py_1()
                .child(diagram)
                .into_any_element(),
            Place::Calibrate => {
                let left_col = self.render_cal_stage_wing(true, live, shown, cx);
                let right_col = self.render_cal_stage_wing(false, live, shown, cx);
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(left_col)
                    .child(diagram)
                    .child(right_col)
                    .into_any_element()
            }
        };

        let dock = if self.place == Place::Calibrate {
            self.render_cal_buttons_dock(live, shown, cx)
        } else {
            self.render_stage_dock(prefs, map, pad, actual, shown, cx)
        };

        let hero_card = v_flex()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .gap_3()
            .p_3()
            .rounded(radius_lg)
            .bg(bg.opacity(0.45))
            .border_1()
            .border_color(if editing { primary } else { border })
            .when(
                self.place == Place::Games && !prefs.game_remap_enabled,
                |v| v.opacity(0.58),
            )
            .child(stage_top)
            .child(arena)
            .child(dock);

        if self.place == Place::Calibrate {
            let dashboard = self.render_cal_dashboard(live, primary_pad.as_ref(), cx);
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(hero_card)
                .child(dashboard)
                .into_any_element()
        } else {
            hero_card.into_any_element()
        }
    }

    fn render_stage_dock(
        &self,
        prefs: &ControllerPrefs,
        map: &ButtonMap,
        pad: &ControllerInfo,
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, muted_fg, fg, primary, secondary, radius) = (
            theme.border,
            theme.muted_foreground,
            theme.foreground,
            theme.primary,
            theme.secondary,
            theme.radius,
        );
        let editing = self.editing_job.is_some() || self.editing_game_btn.is_some();

        let dock_base = v_flex()
            .w_full()
            .min_w_0()
            .px_3()
            .py_2()
            .gap_2()
            .rounded(radius)
            .bg(if editing {
                primary.opacity(0.08)
            } else {
                secondary
            })
            .border_1()
            .border_color(if editing { primary } else { border })
            .debug_selector(|| "controller-stage-readout".into());

        // Active listening + inline quick-pick dock for Big Picture mode.
        if let Some(job) = self.editing_job {
            let current = map.button_for(job, actual);
            let picks = REBINDABLE.into_iter().enumerate().map(|(ix, b)| {
                let selected = current == Some(b);
                Button::new(("dock-irori-pick", ix))
                    .when(selected, |btn| btn.primary())
                    .when(!selected, |btn| btn.outline())
                    .xsmall()
                    .rounded_full()
                    .label(shown.button_label(b))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.assign(job, b, window, cx);
                    }))
            });
            return dock_base
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(readout_line(
                            t_args(
                                "settings.controller_map.remapping_prompt",
                                &[("job", job_label(job).as_ref())],
                            ),
                            fg,
                            true,
                        ))
                        .child(
                            Button::new("dock-cancel-edit")
                                .ghost()
                                .xsmall()
                                .rounded_full()
                                .label(t("settings.common.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| this.stop_editing(cx))),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(primary)
                                .child(t("settings.controller_map.assign_button")),
                        )
                        .children(picks),
                )
                .into_any_element();
        }

        // Active listening + inline 17-button quick-pick dock for In games mode.
        if let Some(logical) = self.editing_game_btn {
            let active_profile = prefs.active_game_profile_id();
            let current_phys = ButtonMap::physical_for_game_profile(
                prefs,
                active_profile,
                logical,
                &pad.identity(),
            );
            let picks = CALIBRATION_ORDER.into_iter().enumerate().map(|(ix, b)| {
                let selected = current_phys == b;
                Button::new(("dock-game-pick", ix))
                    .when(selected, |btn| btn.primary())
                    .when(!selected, |btn| btn.outline())
                    .xsmall()
                    .rounded_full()
                    .label(calibration_cap_label(b, shown))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.assign_game_button(logical, b, cx);
                    }))
            });
            return dock_base
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(readout_line(
                            t_args(
                                "settings.controller_map.remapping_prompt",
                                &[("job", calibration_button_name(logical, shown).as_ref())],
                            ),
                            fg,
                            true,
                        ))
                        .child(
                            Button::new("dock-cancel-game-edit")
                                .ghost()
                                .xsmall()
                                .rounded_full()
                                .label(t("settings.common.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| this.stop_editing(cx))),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(primary)
                                .child(t("settings.controller_map.assign_button")),
                        )
                        .children(picks),
                )
                .into_any_element();
        }

        // In games idle dock: show hovered readout OR compact removable chips of active remaps.
        if self.place == Place::Games {
            let active_profile = prefs.active_game_profile_id();
            let pad_id = pad.identity();
            if let Some(Part::Button(logical)) = self.hovered_part {
                let physical =
                    ButtonMap::physical_for_game_profile(prefs, active_profile, logical, &pad_id);
                let logical_name = calibration_button_name(logical, shown);
                let msg = if physical != logical {
                    let physical_name = calibration_button_name(physical, shown);
                    t_args(
                        "settings.controller_map.games.row_remapped",
                        &[
                            ("physical", physical_name.as_ref()),
                            ("logical", logical_name.as_ref()),
                        ],
                    )
                } else {
                    t_args(
                        "settings.controller_map.games.row_default",
                        &[("button", logical_name.as_ref())],
                    )
                };
                return dock_base
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(render_keycap(
                                calibration_cap_label(physical, shown),
                                is_round_button(physical),
                                true,
                                cx,
                            ))
                            .child(readout_line(msg, fg, physical != logical)),
                    )
                    .into_any_element();
            }

            let remaps: Vec<(PadButton, PadButton)> = CALIBRATION_ORDER
                .into_iter()
                .filter_map(|logical| {
                    let phys = ButtonMap::physical_for_game_profile(
                        prefs,
                        active_profile,
                        logical,
                        &pad_id,
                    );
                    (phys != logical).then_some((logical, phys))
                })
                .collect();

            if remaps.is_empty() {
                return dock_base
                    .child(readout_line(
                        t("settings.controller_map.games.no_remaps_hint"),
                        muted_fg,
                        false,
                    ))
                    .into_any_element();
            }

            let count_str = remaps.len().to_string();
            let chips = remaps.into_iter().enumerate().map(|(ix, (logical, phys))| {
                let label = format!(
                    "{} -> {}",
                    calibration_cap_label(phys, shown),
                    calibration_cap_label(logical, shown)
                );
                Button::new(("dock-remap-chip", ix))
                    .outline()
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::X)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.assign_game_button(logical, logical, cx);
                    }))
            });

            return dock_base
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .gap_1p5()
                        .items_center()
                        .child(div().text_xs().font_semibold().text_color(fg).child(t_args(
                            "settings.controller_map.games.active_remaps",
                            &[("count", count_str.as_str())],
                        )))
                        .children(chips),
                )
                .into_any_element();
        }

        // Big Picture idle dock: hovered readout OR compact Guide shortcuts strip.
        let inspected = self
            .hovered_job
            .and_then(|job| entries(self.place).iter().copied().find(|e| e.job == job))
            .or_else(|| {
                self.hovered_part
                    .and_then(|part| entry_for_part(self.place, part, map, actual))
            });

        if let Some(entry) = inspected {
            let badge: SharedString = match entry.job {
                Job::Move => t("settings.controller_map.dpad_and_stick"),
                Job::Input(GamepadInput::Guide) => guide_label(shown).into(),
                Job::Input(input) => map.button_for(input, actual).map_or_else(
                    || t("settings.controller_map.no_button"),
                    |b| shown.button_label(b).into(),
                ),
                Job::Chord(input) => {
                    let button = match input {
                        GamepadInput::Up | GamepadInput::Down => shown.glyph(input).to_owned(),
                        _ => map
                            .button_for(input, actual)
                            .map_or("?", |b| shown.button_label(b))
                            .to_owned(),
                    };
                    t_args("settings.controller_map.with_guide", &[("button", &button)])
                }
            };
            return dock_base
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(render_keycap(badge, false, true, cx))
                        .child(readout_line(
                            format!("{}: {}", job_title(entry.job), t(entry.text)).into(),
                            fg,
                            true,
                        )),
                )
                .into_any_element();
        }

        // Compact Guide shortcuts strip + idle hint.
        let guide_name = guide_label(shown);
        let alt_btn = map
            .button_for(GamepadInput::Alt, actual)
            .map_or("X", |b| shown.button_label(b));
        let next_btn = map
            .button_for(GamepadInput::NextPage, actual)
            .map_or("RB", |b| shown.button_label(b));
        dock_base
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(t("settings.controller_map.guide_shortcuts_label")),
                            )
                            .child(Tag::secondary().xsmall().outline().child(format!(
                                "{guide_name} + {alt_btn} · {}",
                                t("settings.controller_map.guide.clip")
                            )))
                            .child(Tag::secondary().xsmall().outline().child(format!(
                                "{guide_name} + {next_btn} · {}",
                                t("settings.controller_map.guide.screenshot")
                            )))
                            .child(Tag::secondary().xsmall().outline().child(format!(
                                "{guide_name} + ↑↓ · {}",
                                t("settings.controller_map.guide.volume_up")
                            ))),
                    )
                    .child(readout_line(
                        t("settings.controller_map.stage_idle"),
                        muted_fg,
                        false,
                    )),
            )
            .into_any_element()
    }
}

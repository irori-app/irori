//! Interactive SVG overlay hitboxes and live telemetry layers for controller diagrams.

use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, div,
    px, relative, rems,
};
use irori_bigpicture::gamepad::PadButton::{self, *};
use irori_bigpicture::gamepad::bindings::REBINDABLE;
use irori_bigpicture::gamepad::drawing::{self, Part};
use irori_bigpicture::gamepad::telemetry::button_bit;
use irori_ui::theme::UiColors;

use super::super::calibrate::RumbleSide;
use super::super::wizard::calibration_cap_label;
use super::super::{ButtonMapPanel, PanelMode, abs_center, abs_rect, dot, guide_label};

use super::OverlaySpec;

#[derive(Clone, Copy)]
struct OTheme {
    c: UiColors,
    unlit: Hsla,
    fg_p: Hsla,
    ring: Hsla,
}

impl OTheme {
    fn of(is_overview: bool, cx: &App) -> Self {
        let (c, t) = (UiColors::of(cx), cx.theme());
        let unlit = if is_overview {
            c.muted.opacity(0.32)
        } else {
            c.muted
        };
        Self {
            c,
            unlit,
            fg_p: t.primary_foreground,
            ring: t.ring,
        }
    }

    fn label(&self, act: bool, hi: bool) -> Hsla {
        if act {
            self.fg_p
        } else if hi {
            self.c.fg
        } else {
            self.unlit
        }
    }

    fn style(
        &self,
        el: Stateful<Div>,
        act: bool,
        rem: bool,
        lit_ring: bool,
        thin: bool,
    ) -> Stateful<Div> {
        el.when(act, |d| {
            d.bg(self.c.primary).border_2().border_color(self.ring)
        })
        .when(!act && rem, |d| {
            let d = d
                .bg(self.c.primary.opacity(0.28))
                .border_color(self.c.primary.opacity(0.82));
            if thin { d.border_1() } else { d.border_2() }
        })
        .when(!act && !rem && lit_ring, |d| {
            d.bg(self.c.primary.opacity(0.08))
                .border_1()
                .border_color(self.c.primary.opacity(0.32))
        })
    }
}

fn centered((w, h): (f32, f32), (sx, sy): (f32, f32), bw: f32, bh: f32) -> (f32, f32, f32, f32) {
    (w * sx - bw * 0.5, h * sy - bh * 0.5, bw, bh)
}

fn with_label(
    el: Stateful<Div>,
    w: f32,
    color: Hsla,
    text: impl Into<SharedString>,
) -> Stateful<Div> {
    el.when(w >= 32.0, |d| d.text_sm())
        .when(w < 32.0, |d| d.text_xs())
        .font_bold()
        .text_color(color)
        .child(text.into())
}

fn caption_under(
    size: (f32, f32),
    (lx, ly): (f32, f32),
    hi: bool,
    text: &'static str,
    t: &OTheme,
) -> AnyElement {
    abs_center(size.0 * lx - 2.0, size.1 * ly - 0.55, 4.0, 1.1)
        .text_xs()
        .text_color(if hi { t.c.fg } else { t.unlit })
        .child(text)
        .into_any_element()
}

fn stick_well(
    id: &'static str,
    size: (f32, f32),
    spot: (f32, f32),
    d: f32,
    xy: (f32, f32),
    act: bool,
    t: &OTheme,
) -> AnyElement {
    let (mag, puck_d) = (xy.0.hypot(xy.1), d * 0.46);
    let travel = (d - puck_d) * 0.48;
    let dot_c = if mag <= 0.04 {
        t.c.success
    } else if mag < 0.35 {
        t.c.warning
    } else {
        t.c.primary
    };
    let (left, top, _, _) = centered(size, spot, d, d);
    let cross = t.c.muted.opacity(0.22);
    let puck = abs_center(
        (d - puck_d) * 0.5 + xy.0.clamp(-1.0, 1.0) * travel,
        (d - puck_d) * 0.5 + xy.1.clamp(-1.0, 1.0) * travel,
        puck_d,
        puck_d,
    )
    .rounded_full()
    .bg(if act { t.c.primary } else { t.c.secondary })
    .border_2()
    .border_color(if act { t.ring } else { dot_c })
    .child(dot(0.32, if act { t.fg_p } else { dot_c }));

    abs_rect(left, top, d, d)
        .id(id)
        .rounded_full()
        .bg(t.c.bg.opacity(0.72))
        .border_1()
        .border_color(if act { t.ring } else { t.c.border })
        .child(
            abs_rect(d * 0.12, d * 0.5, d * 0.76, 0.0)
                .h(px(1.0))
                .bg(cross),
        )
        .child(
            abs_rect(d * 0.5, d * 0.12, 0.0, d * 0.76)
                .w(px(1.0))
                .bg(cross),
        )
        .child(puck)
        .into_any_element()
}

impl ButtonMapPanel {
    fn hover_hit(
        &self,
        id: impl Into<ElementId>,
        part: Part,
        (l, top, w, h): (f32, f32, f32, f32),
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        abs_center(l, top, w, h)
            .id(id.into())
            .when(interactive, |d| d.cursor_pointer())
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

    fn game_click(
        &self,
        el: Stateful<Div>,
        btn: PadButton,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.mode != PanelMode::Games {
            return el;
        }
        el.on_click(
            cx.listener(move |this, _, w, cx| match this.editing_game_btn {
                Some(logical) => this.assign_game_button(logical, btn, cx),
                None => this.start_editing_game(btn, w, cx),
            }),
        )
    }

    pub(in crate::controller_map) fn build_front_overlays(
        &self,
        spec: &OverlaySpec<'_>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (shape, shown, size @ (w, h), lit, active) =
            (spec.shape, spec.shown, spec.size, spec.lit, spec.active);
        let (is_test, is_games, is_overview) = (
            self.mode == PanelMode::Test,
            self.mode == PanelMode::Games,
            self.mode == PanelMode::Overview,
        );
        let t = OTheme::of(is_overview, cx);
        let is_act = |b: PadButton| {
            active.contains(&Part::Button(b)) || (is_test && spec.live.is_pressed(b))
        };
        let is_rem = |b: PadButton| is_games && (spec.remapped_mask & button_bit(b)) != 0;
        let hit_id = |b: PadButton| ElementId::Name(format!("ctrl-hit-{}", b.id()).into());
        let pad_hit = |btn: PadButton, rect, ring_lit: bool, thin: bool, cx: &mut Context<Self>| {
            let part = Part::Button(btn);
            let inter = is_games || (is_overview && REBINDABLE.contains(&btn));
            let base = self.hover_hit(hit_id(btn), part, rect, inter, cx);
            self.game_click(
                t.style(base, is_act(btn), is_rem(btn), ring_lit, thin),
                btn,
                cx,
            )
        };
        let mut out = Vec::with_capacity(28);

        if (is_test || is_overview)
            && let Some(side) = spec.rumble
        {
            for (gx, col, show) in [
                (
                    0.155,
                    t.c.primary,
                    matches!(side, RumbleSide::Left | RumbleSide::Both),
                ),
                (
                    0.845,
                    t.c.success,
                    matches!(side, RumbleSide::Right | RumbleSide::Both),
                ),
            ] {
                if show {
                    let (lx, ty, d, _) = centered(size, (gx, 0.77), w * 0.14, w * 0.14);
                    out.push(
                        abs_rect(lx, ty, d, d)
                            .rounded_full()
                            .bg(col.opacity(0.18))
                            .border_2()
                            .border_color(col.opacity(0.85))
                            .into_any_element(),
                    );
                }
            }
        }

        for (btn, raw) in [
            (LeftTrigger, spec.live.left_trigger),
            (RightTrigger, spec.live.right_trigger),
        ] {
            let part = Part::Button(btn);
            let (sx, sy) = drawing::spot(shape, part);
            let label = shown.button_label(btn);
            let rect = centered(size, (sx, sy + 0.008), w * 0.145, h * 0.082);
            let hit = if is_test {
                let val = raw.clamp(0.0, 1.0);
                let pulled = val > 0.02;
                let col = if val > 0.45 {
                    t.fg_p
                } else if pulled {
                    t.c.fg
                } else {
                    t.c.muted
                };
                self.hover_hit(hit_id(btn), part, rect, false, cx)
                    .when(pulled, |d| d.border_1().border_color(t.c.success))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(relative(val))
                            .bg(t.c.success.opacity(0.62)),
                    )
                    .child(div().text_xs().font_bold().text_color(col).child(label))
            } else {
                let el = pad_hit(btn, rect, false, false, cx);
                with_label(
                    el,
                    w,
                    t.label(is_act(btn), is_rem(btn) || lit.contains(&part)),
                    label,
                )
            };
            out.push(
                hit.rounded_t(rems(0.70))
                    .rounded_b(rems(0.22))
                    .overflow_hidden()
                    .into_any_element(),
            );
        }

        for btn in REBINDABLE {
            let part = Part::Button(btn);
            let under_cap = matches!(btn, Select | Start);
            let is_shoulder = matches!(btn, LeftShoulder | RightShoulder);
            let (act, rem, is_lit) = (is_act(btn), is_rem(btn), lit.contains(&part));
            let label = shown.button_label(btn);
            let (hw, hh) = match btn {
                LeftShoulder | RightShoulder => (w * 0.168, h * 0.068),
                Select | Start => (w * 0.052, w * 0.052),
                _ => (w * 0.070, w * 0.070),
            };
            let rect = centered(size, drawing::spot(shape, part), hw, hh);
            let mut hit =
                pad_hit(btn, rect, is_lit && !is_test && !is_shoulder, false, cx).rounded_full();
            if is_overview {
                hit =
                    hit.on_click(cx.listener(move |this, _, w, cx| {
                        this.on_overview_svg_button_click(btn, w, cx)
                    }));
            }
            if !under_cap {
                hit = with_label(hit, w, t.label(act, rem || is_lit), label);
            }
            out.push(hit.into_any_element());
            if under_cap {
                out.push(caption_under(
                    size,
                    drawing::label_spot(shape, part),
                    act || rem || is_lit,
                    label,
                    &t,
                ));
            }
        }

        let well_d = w * drawing::stick_radius_fraction().0 * 2.35;
        for (is_left, sid, sp, cbtn, xy) in [
            (
                true,
                "ctrl-hit-lstick",
                Part::LeftStick,
                LeftStickClick,
                spec.live.left_stick,
            ),
            (
                false,
                "ctrl-hit-rstick",
                Part::RightStick,
                RightStickClick,
                spec.live.right_stick,
            ),
        ] {
            let spot = drawing::spot(shape, sp);
            let part = if is_games || is_test {
                Part::Button(cbtn)
            } else {
                sp
            };
            let (act, rem) = (is_act(cbtn) || active.contains(&sp), is_rem(cbtn));
            if is_test {
                out.push(stick_well(sid, size, spot, well_d, xy, act, &t));
            } else if is_left || is_games {
                let d = w * 0.105;
                let base = self
                    .hover_hit(sid, part, centered(size, spot, d, d), is_games, cx)
                    .rounded_full();
                let cap = if is_games {
                    calibration_cap_label(cbtn, shown)
                } else {
                    "L".into()
                };
                let hit = with_label(
                    t.style(base, act, rem, false, false),
                    w,
                    t.label(act, rem || lit.contains(&part)),
                    cap,
                );
                out.push(self.game_click(hit, cbtn, cx).into_any_element());
            }
        }

        if is_games || is_test {
            let arm = w * 0.056;
            for dir in [DPadUp, DPadDown, DPadLeft, DPadRight] {
                let rect = centered(size, drawing::spot(shape, Part::Button(dir)), arm, arm);
                out.push(
                    pad_hit(dir, rect, false, true, cx)
                        .rounded(rems(0.25))
                        .into_any_element(),
                );
            }
        } else {
            let (ux, uy) = drawing::spot(shape, Part::Button(DPadUp));
            let (_, dy) = drawing::spot(shape, Part::Button(DPadDown));
            let d = w * 0.14;
            let d_act =
                active.contains(&Part::Button(DPadUp)) || active.contains(&Part::Button(DPadLeft));
            let d_lit =
                lit.contains(&Part::Button(DPadUp)) || lit.contains(&Part::Button(DPadLeft));
            out.push(
                self.hover_hit(
                    "ctrl-hit-dpad",
                    Part::Button(DPadUp),
                    centered(size, (ux, (uy + dy) * 0.5), d, d),
                    false,
                    cx,
                )
                .rounded_full()
                .when(d_act, |el| el.border_2().border_color(t.ring))
                .when(!d_act && d_lit, |el| {
                    el.bg(t.c.primary.opacity(0.08))
                        .border_1()
                        .border_color(t.c.primary.opacity(0.32))
                })
                .into_any_element(),
            );
        }

        let guide = Part::Button(Guide);
        let gd = w * 0.072;
        let g_rect = centered(size, drawing::spot(shape, guide), gd, gd);
        out.extend([
            pad_hit(Guide, g_rect, false, false, cx)
                .rounded_full()
                .into_any_element(),
            caption_under(
                size,
                drawing::label_spot(shape, guide),
                is_act(Guide) || is_rem(Guide) || lit.contains(&guide),
                guide_label(shown),
                &t,
            ),
        ]);
        out
    }
}

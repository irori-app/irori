//! Interactive SVG overlay hitboxes and live telemetry layers for controller diagrams.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, div, px, relative,
    rems,
};
use irori_ui::gamepad::PadButton::{self, *};
use irori_ui::gamepad::bindings::REBINDABLE;
use irori_ui::gamepad::drawing::{self, Part};
use irori_ui::gamepad::telemetry::button_bit;
use irori_ui::theme::UiColors;

use super::super::calibrate::RumbleSide;
use super::super::{ButtonMapPanel, PanelMode, abs_center, abs_rect, dot};
use irori_ui::style::KeyboardFocusable as _;

use super::OverlaySpec;

#[derive(Clone, Copy)]
struct OTheme {
    c: UiColors,
    fg_p: Hsla,
    ring: Hsla,
}

impl OTheme {
    fn of(cx: &App) -> Self {
        let (c, t) = (UiColors::of(cx), cx.theme());
        Self {
            c,
            fg_p: t.primary_foreground,
            ring: t.ring,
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
            d.bg(self.c.primary.opacity(0.32))
                .border_2()
                .border_color(self.ring)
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

fn key_rect(size: (f32, f32), shape: drawing::Shape, btn: PadButton) -> (f32, f32, f32, f32) {
    let (bw, bh) = drawing::button_size_fraction(shape, btn);
    centered(
        size,
        drawing::spot(shape, Part::Button(btn)),
        bw * size.0,
        bh * size.1,
    )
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
            .when(interactive, |d| d.cursor_pointer().keyboard_focusable(cx))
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

    pub(super) fn device_keys(
        &self,
        shape: drawing::Shape,
        size: (f32, f32),
        selected: Option<PadButton>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = OTheme::of(cx);
        irori_ui::gamepad::bindings::CALIBRATION_ORDER
            .into_iter()
            .map(|btn| {
                let part = Part::Button(btn);
                let id = ElementId::Name(format!("preview-{}", btn.id()).into());
                let hit = self
                    .hover_hit(id, part, key_rect(size, shape, btn), true, cx)
                    .debug_selector(move || format!("preview-{}", btn.id()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(studio) = &mut this.studio {
                            studio.pick(btn);
                            cx.notify();
                            return;
                        }
                        this.universal.show_bindings = false;
                        this.preview_button = (this.preview_button != Some(btn)).then_some(btn);
                        cx.notify();
                    }));
                theme
                    .style(hit, selected == Some(btn), false, false, false)
                    .rounded(rems(match btn {
                        LeftShoulder | RightShoulder | LeftTrigger | RightTrigger => 0.55,
                        DPadLeft | DPadRight | DPadUp | DPadDown => 0.25,
                        _ => 999.,
                    }))
                    .into_any_element()
            })
            .collect()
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
        let (shape, size @ (w, _), lit, active) = (spec.shape, spec.size, spec.lit, spec.active);
        let (is_test, is_games, is_overview) = (
            self.mode == PanelMode::Test,
            self.mode == PanelMode::Games,
            self.mode == PanelMode::Overview,
        );
        let t = OTheme::of(cx);
        let key_rect = |btn| key_rect(size, shape, btn);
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
                    0.125,
                    t.c.primary,
                    matches!(side, RumbleSide::Left | RumbleSide::Both),
                ),
                (
                    0.875,
                    t.c.success,
                    matches!(side, RumbleSide::Right | RumbleSide::Both),
                ),
            ] {
                if show {
                    let (lx, ty, d, _) = centered(size, (gx, 0.755), w * 0.14, w * 0.14);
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
            let rect = key_rect(btn);
            let hit = if is_test {
                let val = raw.clamp(0.0, 1.0);
                self.hover_hit(hit_id(btn), part, rect, false, cx)
                    .when(val > 0.02, |d| d.border_1().border_color(t.c.success))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(relative(val))
                            .bg(t.c.success.opacity(0.48)),
                    )
            } else {
                pad_hit(btn, rect, false, false, cx)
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
            let mut hit = pad_hit(
                btn,
                key_rect(btn),
                is_overview && lit.contains(&part),
                false,
                cx,
            );
            if is_overview {
                hit =
                    hit.on_click(cx.listener(move |this, _, w, cx| {
                        this.on_overview_svg_button_click(btn, w, cx)
                    }));
            }
            let radius = if matches!(btn, LeftShoulder | RightShoulder) {
                0.55
            } else {
                999.
            };
            out.push(hit.rounded(rems(radius)).into_any_element());
        }

        let well_d = w * drawing::stick_radius_fraction().0 * 2.0;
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
                let base = self
                    .hover_hit(sid, part, key_rect(cbtn), is_games, cx)
                    .rounded_full();
                let hit = t.style(base, act, rem, false, false);
                out.push(self.game_click(hit, cbtn, cx).into_any_element());
            }
        }

        if is_games || is_test {
            for dir in [DPadUp, DPadDown, DPadLeft, DPadRight] {
                let rect = key_rect(dir);
                out.push(
                    pad_hit(dir, rect, false, true, cx)
                        .rounded(rems(0.25))
                        .into_any_element(),
                );
            }
        } else {
            let (ux, uy) = drawing::spot(shape, Part::Button(DPadUp));
            let (_, dy) = drawing::spot(shape, Part::Button(DPadDown));
            let d = w * 0.18;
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

        out.push(
            pad_hit(Guide, key_rect(Guide), false, false, cx)
                .rounded_full()
                .into_any_element(),
        );
        out
    }
}

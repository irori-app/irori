//! A single transient sample, owned by the open sheet. Hover and controller
//! focus sample the same rule as playback, without editing or cloning the draft.
use super::*;
use crate::host::{pack_theme::scene, style::KeyboardFocusable as _};
use gpui_kit::{Div, StatefulInteractiveElement as _, WeakEntity};
use scenes::motion::{Effect, Frame, Playback};
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Art {
    Style(Preset),
    Depth(u8),
    Block(Kind),
    Effect(Effect),
}

type Position = (usize, usize);
#[derive(Clone, Copy)]
struct Sampled {
    at: Position,
    since: Instant,
    effect: Playback,
}
#[derive(Default)]
pub(super) struct Demo(Cell<Option<Sampled>>);

#[derive(Default)]
pub(super) struct Display<'a> {
    pub(super) workspace: Option<&'a Workspace>,
    pub(super) labels: bool,
    pub(super) destinations: bool,
    pub(super) fold_tree: bool,
    pub(super) art: Option<(usize, Frame)>,
}

impl Demo {
    pub(super) fn clear(&self) -> bool {
        self.0.take().is_some()
    }

    pub(super) fn frame(&self, row: usize, w: &mut Window, cx: &App) -> Option<(usize, Frame)> {
        let active = self.0.get()?;
        if active.at.0 != row {
            return None;
        }
        let ms = active.since.elapsed().as_millis() as u64;
        if ms >= u64::from(active.effect.total_ms()) || scene::safety(w, cx).immediate() {
            self.clear();
            return None;
        }

        Some((active.at.1, active.effect.sample(ms)))
    }
}

impl Workspace {
    pub(super) fn audition_tile(&self, at: Option<Position>, w: &Window, cx: &App) {
        self.demo.clear();
        let Some((r, c)) = at else {
            return;
        };
        if self.pane != Pane::Motion || self.legacy {
            return;
        }
        let Some(button) = self.rows.get(r).and_then(|v| v.get(c)) else {
            return;
        };
        if button.error.is_some() || !matches!(button.art, Some(Art::Effect(_))) {
            return;
        }
        let Action::Change(Edit::Transition(rule)) = &button.action else {
            return;
        };
        if rule.effect == Effect::None {
            return;
        }
        if let Some(effect) = rule.start(self.facts(), 0, scene::safety(w, cx)) {
            self.play.set(Play::Stop);
            self.demo.0.set(Some(Sampled {
                at: (r, c),
                since: Instant::now(),
                effect,
            }));
        }
    }
}

fn covers(value: u8, cx: &App) -> Div {
    let c = cx.theme();
    h_flex()
        .h(rems(1.55))
        .justify_center()
        .items_center()
        .gap_px()
        .children((-2_i32..=2).map(|i| {
            let depth = i.abs() as f32 * f32::from(value) * 0.0028;
            div()
                .rounded_sm()
                .bg(if i == 0 {
                    c.primary
                } else {
                    c.foreground.opacity(0.32)
                })
                .w(rems(0.46 * (1. - depth)))
                .h(rems(1.22 * (1. - depth)))
        }))
}

fn symbol(effect: Effect, frame: Option<Frame>, cx: &App) -> AnyElement {
    let color = cx.theme().primary;
    let icon = match effect {
        Effect::None => "○",
        Effect::Fade | Effect::Dissolve => "◐",
        Effect::Rise | Effect::Lift => "↑",
        Effect::Slide | Effect::Shift => "→",
        Effect::Sequence => "▥",
        Effect::Scale | Effect::Cinema => "↗",
        Effect::Spring => "↕",
        Effect::Tint => "●",
    };
    let glyph = div()
        .flex()
        .justify_center()
        .items_center()
        .h(rems(1.55))
        .w(rems(2.2))
        .rounded_md()
        .text_color(cx.theme().foreground)
        .bg(color.opacity(0.23))
        .child(icon);
    if let Some(f) = frame {
        scene::apply_frame(glyph, f, color, 1.)
    } else {
        glyph.into_any_element()
    }
}

pub(super) fn card(
    at: Position,
    b: &OptionButton,
    focused: bool,
    busy: bool,
    display: &Display<'_>,
    owner: &WeakEntity<Sheet>,
    cx: &App,
) -> AnyElement {
    let art = match b.art {
        Some(Art::Style(p)) => {
            let height = if matches!(b.action, Action::Start(_)) && display.labels {
                6.4
            } else {
                3.
            };
            if b.game_poster {
                posters::render(p, height, cx)
            } else {
                looks::thumbnail(p, height, cx)
            }
            .into_any_element()
        }
        Some(Art::Block(kind)) => component(kind, cx).into_any_element(),
        Some(Art::Depth(value)) => covers(value, cx).into_any_element(),
        Some(Art::Effect(effect)) => symbol(
            effect,
            display.art.filter(|(c, _)| *c == at.1).map(|(_, f)| f),
            cx,
        ),
        None => return div().into_any_element(),
    };
    let tag = format!("scene-option-{}-{}", at.0, at.1);
    let enabled = !busy && b.error.is_none() && !b.read_only();
    let hint = b.hint();
    let hover = owner.clone();
    let owner = owner.clone();
    let action = b.action.clone();
    let motion = matches!(b.art, Some(Art::Effect(_)));
    let width = match b.art {
        Some(Art::Style(_)) => 6.,
        Some(Art::Depth(_)) => 8.,
        Some(Art::Effect(_)) => 6.25,
        _ => 8.,
    };
    looks::tile(b.label.clone(), art, b.active, focused, cx)
        .min_w(rems(width))
        .id(ElementId::Name(tag.clone().into()))
        .role(gpui_kit::Role::Button)
        .accessibility_id(tag.clone())
        .aria_label(b.hint())
        .aria_selected(b.active)
        .debug_selector(move || tag.clone())
        .tooltip(move |w, cx| crate::host::tooltip::plain(hint.clone(), w, cx))
        .when(!enabled, |el| el.opacity(0.6))
        .when(enabled && motion, |el| {
            el.on_hover(move |inside, w, cx| {
                if let Some(ed) = hover.upgrade() {
                    ed.update(cx, |ed, cx| {
                        let Some(s) = &ed.studio else {
                            return;
                        };
                        if s.pane != Page::Layout || s.trying || ed.busy {
                            return;
                        }
                        let ws = &s.work;
                        if *inside {
                            ws.audition_tile(Some(at), w, cx);
                            if ws.demo.0.get().is_some() {
                                cx.notify();
                            }
                        } else if ws.demo.0.get().is_some_and(|a| a.at == at) {
                            ws.demo.clear();
                            cx.notify();
                        }
                    });
                }
            })
        })
        .when(enabled, |el| {
            el.keyboard_focusable(cx)
                .cursor_pointer()
                .on_click(move |_, w, cx| {
                    if let Some(ed) = owner.upgrade() {
                        ed.update(cx, |ed, cx| {
                            if let Some(s) = &mut ed.studio {
                                s.work.cursor = s.work.area(w).map(|_| at);
                            }
                            ed.invoke(action.clone(), w, cx);
                        });
                    }
                })
        })
        .into_any_element()
}

fn component(kind: Kind, cx: &App) -> Div {
    let color = cx.theme().primary;
    let ink = cx.theme().foreground.opacity(0.3);
    let block = |main: bool| {
        div()
            .rounded_sm()
            .flex_1()
            .bg(if main { color } else { ink })
    };
    let strips = |vertical| {
        if vertical {
            v_flex()
                .gap_1()
                .w_full()
                .flex_1()
                .child(block(true).w_full())
                .child(block(false).w_full())
        } else {
            h_flex()
                .gap_1()
                .w_full()
                .flex_1()
                .child(block(true).h_full())
                .child(block(false).h_full())
        }
    };
    let line = v_flex().h(rems(1.6)).w_full().gap_1();
    match kind {
        Kind::Grid => line.child(strips(false)).child(strips(false)),
        Kind::Row | Kind::Cards | Kind::Actions => line.child(strips(false)),
        Kind::Cover | Kind::Artwork | Kind::Logo => {
            line.items_center().child(block(true).w(rems(1.2)))
        }
        Kind::Layer | Kind::Stack => line.relative().child(block(false).w_2_3()).child(
            div()
                .absolute()
                .bottom_0()
                .right_0()
                .w_1_2()
                .h_2_3()
                .bg(color)
                .rounded_sm(),
        ),
        Kind::Banner | Kind::Hero => line.child(block(true).w_full()),
        _ => line.child(strips(true)),
    }
}

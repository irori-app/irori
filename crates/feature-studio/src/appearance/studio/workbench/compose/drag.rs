//! Gestures own their baseline. Preview changes are never persisted on cancellation.
use super::*;
use gpui_kit::{EntityId, MouseButton, Pixels, Point, Stateful};
use std::cell::Cell;
#[derive(Clone)]
pub(super) enum Handle {
    Region(Region),
    Point(PointKind, f32, f32),
    Scalar(Value, f32, f32, f32, f32),
}
#[derive(Clone)]
struct Drag {
    owner: EntityId,
    revision: u64,
    handle: Handle,
    start: Rc<Cell<Point<Pixels>>>,
}
impl Render for Drag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().rounded_full().bg(cx.theme().primary).size(rems(0.42))
    }
}
impl Drag {
    fn change(&self, d: &Desk, doc: &Scene, target: &str, w: &Window) -> Option<Change> {
        if self.revision != d.revision {
            return None;
        }
        let delta = w.mouse_position() - self.start.get();
        let (x, y) = (delta.x / w.rem_size(), delta.y / w.rem_size());
        let sel = &d.sel;
        let l = layout_at(doc, sel.index)?;
        Some(match self.handle {
            Handle::Region(r) => Change::Add(
                r,
                if target.is_empty() {
                    sel.node.clone()
                } else {
                    target.to_owned()
                },
            ),
            Handle::Scalar(field, a, b, v, width) => {
                Change::Set(field, (v + x * (b - a) / width).clamp(a, b))
            }
            Handle::Point(kind, width, height) => {
                let mut p = [x / width, y / height];
                if matches!(kind, PointKind::Move | PointKind::Size) {
                    if kind == PointKind::Move && !target.is_empty() && target != sel.node {
                        return Some(Change::Swap(target.into()));
                    }
                } else {
                    let o = l.orbit.as_ref()?;
                    let [u, v] = match kind {
                        PointKind::Path(i) => {
                            let [u, v, _] = *o.states.get(orbit_key(o, sel))?.path.get(i)?;
                            [u, v]
                        }
                        PointKind::Ease(i) if i < 2 => {
                            let b = o.steps.get(sel.step)?.bezier;
                            [b[i * 2], 1. - b[i * 2 + 1]]
                        }
                        _ => return None,
                    };
                    p = [(u + p[0]).clamp(0., 1.), (v + p[1]).clamp(0., 1.)];
                }
                Change::Point(kind, p)
            }
        })
    }
}
pub(super) fn handle(el: Stateful<Div>, h: Handle, d: &Desk, cx: &Context<Sheet>) -> Stateful<Div> {
    let drag = Drag {
        owner: cx.entity_id(),
        revision: d.revision,
        handle: h,
        start: d.origin.clone(),
    };
    let start = drag.start.clone();
    el.on_mouse_down(MouseButton::Left, move |e, _, cx| {
        start.set(e.position);
        cx.stop_propagation();
    })
    .on_drag(drag, |drag, _, _, cx| {
        cx.stop_propagation();
        cx.new(|_| drag.clone())
    })
}
pub(super) fn dropzone(el: Stateful<Div>, target: String, cx: &Context<Sheet>) -> Stateful<Div> {
    el.on_drop(cx.listener(move |ed, drag: &Drag, w, cx| {
        if let Some(d) = &mut ed.desk
            && drag.owner == cx.entity_id()
        {
            d.drag = None;
            d.pending_drag = None;
            if let Some(change) = ed
                .session
                .current()
                .scenes
                .get(LIB)
                .and_then(|doc| drag.change(d, doc, &target, w))
            {
                ed.command(Command::Modify(change), w, cx);
            }
            cx.stop_propagation();
            cx.notify();
        }
    }))
}
pub(super) fn root(el: Stateful<Div>, cx: &Context<Sheet>) -> Stateful<Div> {
    let owner = cx.weak_entity();
    dropzone(el, String::new(), cx).on_drag_move(
        move |event: &gpui_kit::DragMoveEvent<Drag>, w, cx| {
            let Some(drag) = event.dragged_item().downcast_ref::<Drag>() else {
                return;
            };
            if drag.owner != owner.entity_id() || matches!(drag.handle, Handle::Region(_)) {
                return;
            }
            if let Some(view) = owner.upgrade() {
                let schedule = view.update(cx, |ed, _| {
                    let Some(d) = &mut ed.desk else {
                        return false;
                    };
                    let Some(doc) = ed.session.current().scenes.get(LIB) else {
                        return false;
                    };
                    let Some(change) = drag.change(d, doc, "", w) else {
                        return false;
                    };
                    d.pending_drag = Some(change);
                    if d.drag_raf_scheduled {
                        false
                    } else {
                        d.drag_raf_scheduled = true;
                        true
                    }
                });
                if schedule {
                    let weak = owner.clone();
                    w.on_next_frame(move |_, cx| {
                        if let Some(view) = weak.upgrade() {
                            view.update(cx, |ed, cx| {
                                let Some(d) = &mut ed.desk else { return };
                                d.drag_raf_scheduled = false;
                                let Some(change) = d.pending_drag.take() else {
                                    return;
                                };
                                let Some(doc) = ed.session.current().scenes.get(LIB) else {
                                    return;
                                };
                                let mut sel = d.sel.clone();
                                d.drag = edit(Some(doc), &mut sel, change)
                                    .ok()
                                    .map(|scene| (scene, sel));
                                cx.notify();
                            });
                        }
                    });
                }
            }
        },
    )
}

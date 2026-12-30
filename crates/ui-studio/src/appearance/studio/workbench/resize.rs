//! Commit on drop so a gesture is one undo step. A cancelled drag never
//! writes to the document or the active profile.
use super::*;
use gpui_kit::{EntityId, MouseButton, Pixels, Render, StatefulInteractiveElement as _, px};
use std::{cell::Cell, rc::Rc};

pub(super) type Start = Rc<Cell<Option<gpui_kit::Point<Pixels>>>>;

#[derive(Clone)]
pub(super) struct Grip {
    owner: EntityId,
    revision: u64,
    gesture: Rc<gesture::Gesture>,
    node: String,
    start: Start,
    axis: Axis,
    position: Option<Rc<Move>>,
}
#[derive(Clone, Copy)]
enum Axis {
    Height {
        initial: f32,
        scale: f32,
    },
    Percent {
        initial: u8,
        basis: f32,
    },
    Rail {
        rail: scenes::Rail,
        initial: f32,
        px_per_rem: f32,
        available: f32,
    },
}

impl Axis {
    fn value(self, offset: f32) -> f32 {
        match self {
            Axis::Height { initial, scale } => {
                ((initial + offset / scale.max(0.01)) * 4.)
                    .round()
                    .clamp(4., 480.)
                    / 4.
            }
            Self::Percent { initial, basis } => f32::from(snapped(initial, offset, basis)),
            Self::Rail {
                rail,
                initial,
                px_per_rem,
                available,
            } => {
                let width = ((initial + offset / px_per_rem.max(0.01)) * 2.).round() / 2.;
                rail.width(rail.edit(Style::default(), Some(width)), available)
            }
        }
    }
}
impl Grip {
    fn value(&self, window: &Window) -> f32 {
        let offset = self.start.get().map_or(0., |p| {
            if matches!(self.axis, Axis::Height { .. }) {
                f32::from(window.mouse_position().y - p.y)
            } else {
                f32::from(window.mouse_position().x - p.x)
            }
        });
        self.axis.value(offset)
    }
}
fn snapped(initial: u8, offset: f32, basis: f32) -> u8 {
    let percent = (f32::from(initial) + offset * 100. / basis.max(1.))
        .round()
        .clamp(5., 100.) as u8;
    [25u8, 33, 50, 67, 75, 100]
        .into_iter()
        .find(|guide| guide.abs_diff(percent) <= 2)
        .unwrap_or(percent)
}
impl Render for Grip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .rounded_md()
            .border_1()
            .border_color(cx.theme().primary)
            .px_2()
            .py_1()
            .child(if let Some(m) = &self.position {
                let (x, y) = m.location(self, window);
                format!("✥  {x:.2} × {y:.2} rem")
            } else {
                match self.axis {
                    Axis::Height { .. } => format!("↕  {} rem", self.value(window)),
                    Axis::Rail { .. } => format!("↔  {} rem", self.value(window)),
                    Axis::Percent { .. } => format!("↔  {}%", self.value(window)),
                }
            })
    }
}

pub(super) fn vertical(
    item: &scenes::geometry::Placed<'_>,
    scale: f32,
    ws: &Workspace,
    cx: &Context<Sheet>,
) -> Option<AnyElement> {
    if (ws.prepared.as_ref()?.doc.template != irori_packs::surfaces::Template::Game
        && !(ws.prepared.as_ref()?.doc.board_enabled() && item.kind == Kind::Widget))
        || (item.style.aspect.is_some()
            && (ws.variant.is_some() || ws.shared || item.kind == Kind::Instance))
        || item.rect.width * scale < 56.
        || item.rect.height * scale < 28.
    {
        return None;
    }
    let start = ws.grip_start.clone();
    let grip = Grip {
        owner: cx.entity_id(),
        revision: ws.revision,
        gesture: Default::default(),
        node: item.id.into(),
        start: start.clone(),
        axis: Axis::Height {
            initial: item.rect.height,
            scale,
        },
        position: None,
    };
    Some(
        div()
            .id("scene-height")
            .debug_selector(|| "scene-height".into())
            .absolute()
            .bottom_0()
            .left(gpui_kit::relative(0.5))
            .ml(px(-11.))
            .size(px(22.))
            .rounded_sm()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .aria_label(t("addons.studio.height"))
            .cursor_row_resize()
            .child("↕")
            .on_mouse_down(MouseButton::Left, move |e, _, _| {
                start.set(Some(e.position))
            })
            .on_drag(grip, |drag, _, _, cx| cx.new(|_| drag.clone()))
            .into_any_element(),
    )
}

pub(super) fn handle(
    item: &scenes::geometry::Placed<'_>,
    plan: &scenes::geometry::Plan<'_>,
    template: irori_packs::surfaces::Template,
    available: f32,
    px_per_rem: f32,
    ws: &Workspace,
    cx: &Context<Sheet>,
) -> Option<AnyElement> {
    let control = if ws.prepared.as_ref()?.doc.board_enabled() && item.parent.is_some() {
        WidthControl::Relative
    } else {
        template.width_control(item.kind)
    };
    let axis = match control {
        WidthControl::Fixed => return None,
        WidthControl::Rail(rail) => {
            if available <= rail.min {
                return None;
            }
            Axis::Rail {
                rail,
                initial: item.rect.width,
                px_per_rem,
                available,
            }
        }
        WidthControl::Relative => {
            let width = item.rect.width * px_per_rem;
            let basis = item
                .parent
                .and_then(|id| plan.get(id))
                .map_or(available, |p| {
                    p.rect.width - 2. * p.style.inset.unwrap_or_default()
                })
                * px_per_rem;
            Axis::Percent {
                basis,
                initial: snapped(5, width - basis * 0.05, basis),
            }
        }
    };
    // Keep the drag target clear of the last menu label if the adjacent
    // space belongs to this column. Never overlap another cell in a row.
    let right = if matches!(axis, Axis::Rail { .. })
        && item
            .parent
            .and_then(|id| plan.get(id))
            .is_some_and(|parent| {
                parent.kind == Kind::Column
                    && (parent.rect.x + parent.rect.width - item.rect.x - item.rect.width)
                        * px_per_rem
                        >= 28.
            }) {
        -26.
    } else {
        0.
    };
    let start = ws.grip_start.clone();
    let grip = Grip {
        owner: cx.entity_id(),
        revision: ws.revision,
        gesture: Default::default(),
        node: item.id.to_owned(),
        start: start.clone(),
        axis,
        position: None,
    };
    Some(
        div()
            .id("scene-resize")
            .debug_selector(|| "scene-resize".into())
            .absolute()
            .right(px(right))
            .bottom_0()
            .w(px(22.))
            .h(px(22.))
            .rounded_sm()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .cursor_col_resize()
            .child("↔")
            // GPUI starts dragging only after crossing its movement threshold.
            // Keep the original pointer location even if the grip is redrawn.
            .on_mouse_down(MouseButton::Left, move |event, _, _| {
                start.set(Some(event.position))
            })
            .on_drag(grip, |drag, _, _, cx| cx.new(|_| drag.clone()))
            .into_any_element(),
    )
}

impl Sheet {
    fn resize_edit(&self, drag: &Grip, w: &Window, cx: &Context<Self>) -> Option<Edit> {
        let state = self.studio.as_ref()?;
        let ws = &state.work;
        if drag.owner != cx.entity_id()
            || ws.selected != drag.node
            || ws.original
            || ws.revision != drag.revision
            || state.pane != Page::Layout
            || ws.pane != Pane::Design
            || state.trying
        {
            return None;
        }
        let value = drag.value(w);
        if drag.position.is_none() && value == drag.axis.value(0.) {
            return None;
        }
        let surface = ws.surface?;
        let doc = self
            .session
            .current()
            .scenes
            .get(surface.id)?
            .composition
            .as_ref()?;
        let node = doc.root.find(&drag.node)?;
        let definition = node
            .component
            .as_ref()
            .and_then(|id| doc.components.get(id))
            .filter(|_| ws.shared);
        let mut style = definition
            .map_or(node, |c| &c.root)
            .variant_style(ws.variant.as_deref());
        if let Some(m) = &drag.position {
            let (x, y) = m.location(drag, w);
            if (x - m.x).abs().max((y - m.y).abs()) < 0.001 {
                return None;
            }
            let (ax, px, dx) = axis_pin(x, m.width, m.item_w, m.shift.0);
            let (ay, py, dy) = axis_pin(y, m.height, m.item_h, m.shift.1);
            style.x_percent = Some(ax);
            style.y_percent = Some(ay);
            style.pivot_x = Some(px);
            style.pivot_y = Some(py);
            style.shift_x = Some(0);
            style.shift_y = Some(0);
            style.offset_x = Some(dx);
            style.offset_y = Some(dy);
        } else {
            match drag.axis {
                Axis::Rail { rail, .. } => style = rail.edit(style, Some(value)),
                Axis::Height { .. } => {
                    style.height = Some(value);
                    style.aspect = None;
                }
                Axis::Percent { .. } => style.width_percent = Some(value as u8),
            }
        }
        Some(variants::change(
            ws.variant.as_deref(),
            style,
            definition.is_some(),
        ))
    }

    pub(super) fn preview_size(
        &mut self,
        event: &gpui_kit::DragMoveEvent<Grip>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = event.dragged_item().downcast_ref::<Grip>() else {
            return;
        };
        if event.bounds.contains(&event.event.position)
            && let Some(edit) = self.resize_edit(drag, w, cx)
        {
            drag.gesture.preview(self, &drag.node, edit, cx);
        } else {
            drag.gesture.clear(cx);
        }
    }

    pub(super) fn drop_size(&mut self, drag: &Grip, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = self.resize_edit(drag, w, cx) {
            self.invoke(Action::Change(edit), w, cx);
        }
    }
}

// Reconstruct both axes from the original rectangle, never the last preview.
struct Move {
    guides: bool,
    siblings: Vec<geometry::Rect>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    item_w: f32,
    item_h: f32,
    scale: f32,
    shift: (Option<u8>, Option<u8>),
}

fn axis_pin(value: f32, parent: f32, extent: f32, pivot: Option<u8>) -> (u8, u8, f32) {
    let choose = |v: f32| ((100. * v).round().clamp(0., 100.)) as u8;
    let p = pivot.unwrap_or_else(|| choose(value / (parent - extent).max(0.001)));
    let anchor = choose((value + extent * f32::from(p) / 100.) / parent.max(0.001));
    let delta = value - (parent * f32::from(anchor) - extent * f32::from(p)) / 100.;
    (anchor, p, delta)
}

fn nearest(value: f32, space: f32, scale: f32, guides: bool) -> Option<f32> {
    let n = if guides { 4. } else { 2. };
    if space <= 0. {
        return None;
    }
    let guide = (value * n / space).round() * space / n;
    ((value - guide).abs() * scale <= 4.).then_some(guide)
}
impl Move {
    fn align_sibling(&self, value: f32, space: f32, vertical: bool) -> Option<f32> {
        self.siblings
            .iter()
            .flat_map(|s| {
                let (a, len, size) = if vertical {
                    (s.y, s.height, self.item_h)
                } else {
                    (s.x, s.width, self.item_w)
                };
                [a, a + (len - size) * 0.5, a + len - size, a - size, a + len]
            })
            .chain(self.siblings.iter().flat_map(|a| {
                self.siblings.iter().filter_map(move |b| {
                    let (end, start, size) = if vertical {
                        (a.y + a.height, b.y, self.item_h)
                    } else {
                        (a.x + a.width, b.x, self.item_w)
                    };
                    (start >= end + size).then_some((end + start - size) * 0.5)
                })
            }))
            .filter(|v| (0.0..=space).contains(v) && (value - v).abs() * self.scale <= 4.)
            .min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs()))
    }
    fn location(&self, grip: &Grip, w: &Window) -> (f32, f32) {
        let pos = w.mouse_position();
        let initial = grip.start.get().unwrap_or(pos);
        let mut dx = f32::from(pos.x - initial.x) / self.scale;
        let mut dy = f32::from(pos.y - initial.y) / self.scale;
        if w.modifiers().shift {
            if dx.abs() > dy.abs() {
                dy = 0.;
            } else {
                dx = 0.;
            }
        }
        let snap = |initial: f32, delta: f32, space: f32, vertical: bool| {
            if delta == 0. {
                return initial;
            }
            let v = (initial + delta).clamp(0., space.max(0.));
            if w.modifiers().alt {
                return v;
            }
            let guide = nearest(v, space, self.scale, self.guides);
            if self.guides {
                self.align_sibling(v, space, vertical)
                    .or(guide)
                    .unwrap_or(v)
            } else {
                guide.unwrap_or(v)
            }
        };
        (
            snap(self.x, dx, self.width - self.item_w, false),
            snap(self.y, dy, self.height - self.item_h, true),
        )
    }
}

pub(super) fn move_handle(
    item: &scenes::geometry::Placed<'_>,
    plan: &scenes::geometry::Plan<'_>,
    scale: f32,
    ws: &Workspace,
    cx: &Context<Sheet>,
) -> Option<AnyElement> {
    let parent = plan.get(item.parent?)?;
    if parent.kind != Kind::Stack
        || ws.prepared.as_ref()?.doc.template != irori_packs::surfaces::Template::Game
        || scale <= 0.
    {
        return None;
    }
    let inset = plan.inset(parent.kind, parent.style);
    let mut area = parent.rect;
    area.x += inset;
    area.y += inset;
    area.width -= 2. * inset;
    area.height -= 2. * inset;
    if item.style.pin_banner == Some(true)
        && let Some(b) = plan
            .nodes
            .iter()
            .find(|b| b.parent == item.parent && b.kind == Kind::Banner)
    {
        area = b.rect;
    }
    let r = item.rect;
    let start = ws.grip_start.clone();
    let grip = Grip {
        owner: cx.entity_id(),
        revision: ws.revision,
        gesture: Default::default(),
        node: item.id.to_owned(),
        start: start.clone(),
        axis: Axis::Percent {
            initial: 100,
            basis: 1.,
        },
        position: Some(Rc::new(Move {
            guides: ws.guides,
            siblings: if ws.guides {
                plan.nodes
                    .iter()
                    .filter(|s| s.parent == item.parent && s.id != item.id)
                    .map(|s| geometry::Rect {
                        x: s.rect.x - area.x,
                        y: s.rect.y - area.y,
                        ..s.rect
                    })
                    .collect()
            } else {
                Vec::new()
            },
            x: r.x - area.x,
            y: r.y - area.y,
            width: area.width,
            height: area.height,
            item_w: r.width,
            item_h: r.height,
            scale,
            shift: (item.style.pivot_x, item.style.pivot_y),
        })),
    };
    Some(
        div()
            .id("scene-position")
            .debug_selector(|| "scene-position".into())
            .absolute()
            .top_0()
            .left_0()
            .size(px(22.))
            .rounded_sm()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .child("✥")
            .on_mouse_down(MouseButton::Left, move |e, _, _| {
                start.set(Some(e.position))
            })
            .on_drag(grip, |g, _, _, cx| cx.new(|_| g.clone()))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vertical_preview_and_local_magnets_are_bounded() {
        let a = Axis::Height {
            initial: 5.,
            scale: 8.,
        };
        assert_eq!(a.value(9.), 6.25);
        assert_eq!(a.value(-500.), 1.);
        assert_eq!(a.value(9999.), 120.);
        let m = Move {
            guides: true,
            siblings: vec![geometry::Rect {
                x: 10.,
                y: 4.,
                width: 6.,
                height: 4.,
            }],
            x: 0.,
            y: 0.,
            width: 20.,
            height: 12.,
            item_w: 2.,
            item_h: 2.,
            scale: 10.,
            shift: (None, None),
        };
        assert_eq!(m.align_sibling(11.75, 18., false), Some(12.));
        assert_eq!(m.align_sibling(8.1, 10., true), Some(8.));
        assert_eq!(m.align_sibling(9., 18., false), None);
        assert_eq!(m.align_sibling(16.2, 14., false), None);
    }
    #[test]
    fn free_drag_round_trips_in_parent_space() {
        for width in [12., 45., 80., 160.] {
            for pivot in [None, Some(0), Some(50), Some(100)] {
                for pixel in 0..=((width - 5.) * 16.) as usize {
                    let x = pixel as f32 / 16.;
                    let (anchor, p, delta) = axis_pin(x, width, 5., pivot);
                    let style = Style {
                        x_percent: Some(anchor),
                        pivot_x: Some(p),
                        offset_x: Some(delta),
                        ..Default::default()
                    };
                    assert!((style.pinned_axis(false, width, 5.) - x).abs() < 0.001);
                }
            }
        }
    }

    #[test]
    fn rail_drag_uses_target_rem_and_stops_at_native_bounds() {
        let rail = scenes::Rail::NAVIGATION;
        for px_per_rem in [4., 8., 16.] {
            let axis = Axis::Rail {
                rail,
                initial: 14.,
                px_per_rem,
                available: 80.,
            };
            assert_eq!(axis.value(px_per_rem * 1.5), 15.5);
            assert_eq!(axis.value(-500.), rail.min);
            assert_eq!(axis.value(500.), rail.max);
        }
    }
    #[test]
    fn resizing_snaps_in_preview_pixels_and_stays_in_bounds() {
        assert_eq!(snapped(25, 96., 400.), 50);
        assert_eq!(snapped(25, 48., 200.), 50);
        assert_eq!(snapped(30, -300., 370.), 5);
        assert_eq!(snapped(90, 700., 375.), 100);
        assert_eq!(snapped(75, -40., 400.), 67);
    }
}

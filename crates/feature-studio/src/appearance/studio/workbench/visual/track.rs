//! Reuse the live resize projection while the thumb moves. Only Release
//! commits a change, and only if the same document is still being edited.
use super::*;
use gpui_kit::{
    Subscription,
    component::slider::{Slider, SliderEvent, SliderState},
};
use std::cell::Cell;

struct Track {
    slider: Entity<SliderState>,
    dragging: Rc<Cell<Option<u64>>>,
    _events: Subscription,
}

fn adjustment(editor: &Sheet, width: u8, revision: u64) -> Option<(String, Edit)> {
    let s = editor.studio.as_ref()?;
    let ws = &s.work;
    if editor.busy
        || s.trying
        || s.pane != Page::Layout
        || !ws.canvas_ready()
        || !ws.inspector_active()
        || ws.locked(&ws.selected)
        || ws.revision != revision
    {
        return None;
    }
    let (row, current) =
        ws.rows
            .iter()
            .enumerate()
            .find_map(|(row, options)| match options.first()?.visual? {
                Field::Width(v) => Some((row, v)),
                _ => None,
            })?;
    if ws.hidden_field(row) || current == width {
        return None;
    }
    let surface = ws.surface?;
    let doc = editor
        .session
        .current()
        .scenes
        .get(surface.id)?
        .composition
        .as_ref()?;
    let node = doc.root.find(&ws.selected)?;
    let layer = if ws.shared {
        &doc.components.get(node.component.as_ref()?)?.root
    } else {
        node
    };
    let mut style = layer.variant_style(ws.variant.as_deref());
    style.width_percent = Some(width);
    Some((
        ws.selected.clone(),
        variants::change(ws.variant.as_deref(), style, ws.shared),
    ))
}

pub(in super::super) fn width_slider(
    current: u8,
    ws: &Workspace,
    busy: bool,
    w: &mut Window,
    cx: &mut Context<Sheet>,
) -> Div {
    let owner = cx.weak_entity();
    let state = w.use_keyed_state(("inspector-width", cx.entity_id()), cx, |w, cx| {
        let slider = cx.new(|_| {
            SliderState::new()
                .min(5.)
                .max(100.)
                .step(1.)
                .default_value(f32::from(current))
        });
        let dragging = Rc::new(Cell::new(None));
        let pending = dragging.clone();
        let gesture = gesture::Gesture::default();
        let events = cx.subscribe_in(&slider, w, move |_, _, event: &SliderEvent, w, cx| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            owner.update(cx, |editor, cx| {
                let Some(s) = &editor.studio else {
                    return;
                };
                match event {
                    SliderEvent::Change(v) => {
                        let revision = pending.get().unwrap_or(s.work.revision);
                        pending.set(Some(revision));
                        let width = v.start().round().clamp(5., 100.) as u8;
                        if let Some((block, edit)) = adjustment(editor, width, revision) {
                            gesture.preview(editor, &block, edit, cx);
                        } else {
                            gesture.clear(cx);
                        }
                    }
                    SliderEvent::Release(v) => {
                        gesture.clear(cx);
                        let width = v.start().round().clamp(5., 100.) as u8;
                        if let Some(revision) = pending.take()
                            && let Some((_, edit)) = adjustment(editor, width, revision)
                        {
                            editor.invoke(Action::Change(edit), w, cx);
                        } else {
                            cx.notify();
                        }
                    }
                }
            });
        });
        Track {
            slider,
            dragging,
            _events: events,
        }
    });
    let track = state.read(cx);
    let slider = track.slider.clone();
    if track.dragging.get() != Some(ws.revision)
        && slider.read(cx).value().start() != f32::from(current)
    {
        slider.update(cx, |s, cx| s.set_value(f32::from(current), w, cx));
    }
    div()
        .debug_selector(|| "studio-layer-width".into())
        .w_full()
        .h(rems(1.6))
        .px_2()
        .flex()
        .items_center()
        .child(
            Slider::new(&slider)
                .w_full()
                .disabled(busy || ws.original || ws.locked(&ws.selected))
                .accessibility_label(t("settings.pair.width")),
        )
}

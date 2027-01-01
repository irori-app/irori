//! Timeline gestures use the same bounded rules and history as the inspector.
//! The floating value is transient. Only a drop on the source lane commits.
use super::*;
use gpui_kit::{
    Bounds, Div, EntityId, MouseButton, Pixels, Render, StatefulInteractiveElement as _,
};
pub(super) use irori_packs::share::studio::editing::ScrubPart as Part;
use irori_packs::share::studio::editing::{scrub_hit as hit, scrub_shift as shift};
use std::cell::Cell;

fn ms_at(x: Pixels, bounds: Bounds<Pixels>, limit: u16) -> u16 {
    let frac = f32::from(x - bounds.left()) / f32::from(bounds.size.width).max(1.);
    (frac.clamp(0., 1.) * f32::from(limit)).round() as u16
}

#[derive(Clone)]
struct Clip {
    owner: EntityId,
    revision: u64,
    rule: Rule,
    range: Rc<Cell<Bounds<Pixels>>>,
    start: Rc<Cell<Option<(u16, Part)>>>,
}
impl Clip {
    fn next(&self, w: &Window) -> Option<Rule> {
        let (ms, part) = self.start.get()?;
        let at = ms_at(
            w.mouse_position().x,
            self.range.get(),
            self.rule.event.limit_ms(),
        );
        shift(&self.rule, part, i32::from(at) - i32::from(ms))
    }
}
impl Render for Clip {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = self
            .next(w)
            .map(|r| {
                if let Some((_, Part::Key(i))) = self.start.get()
                    && let Some(k) = r.keyframes.get(i)
                {
                    return format!("◆ {}%", k.at);
                }
                format!("{} – {} ms", r.delay_ms, r.delay_ms + r.duration_ms)
            })
            .unwrap_or_default();
        div()
            .rounded_md()
            .px_2()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .child(label)
    }
}

pub(super) fn lane(rail: Div, rule: &Rule, ws: &Workspace, cx: &Context<Sheet>) -> Div {
    let target = rule.target.clone();
    let revision = ws.revision;
    let range = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let measure = range.clone();
    let start = ws.clip_start.clone();
    let limit = rule.event.limit_ms();
    let drag = Clip {
        owner: cx.entity_id(),
        revision,
        rule: rule.clone(),
        range: range.clone(),
        start: start.clone(),
    };
    let arm = drag.clone();
    let id = format!("scene-lane-{target}");
    let el = div()
        .w_full()
        .py_1()
        .cursor_pointer()
        .child(rail)
        .on_children_prepainted(move |items, _, _| {
            if let Some(rect) = items.first() {
                measure.set(*rect);
            }
        })
        .id(ElementId::Name(id.clone().into()))
        .debug_selector(move || id.clone())
        .on_mouse_down(MouseButton::Left, move |e, _, _| {
            let b = arm.range.get();
            let at = ms_at(e.position.x, b, limit);
            let radius = (6. * f32::from(limit) / f32::from(b.size.width).max(1.)).ceil() as u16;
            start.set(hit(&arm.rule, at, radius).map(|p| (at, p)));
        })
        .on_click(cx.listener(move |ed, _, w, cx| {
            let ms = ms_at(w.mouse_position().x, range.get(), limit);
            ed.invoke(Action::Play(Play::Still(u64::from(ms))), w, cx);
        }))
        .when(
            rule.effect != scenes::motion::Effect::None && rule.intensity > 0,
            |el| {
                el.on_drag(drag, |d, _, _, cx| cx.new(|_| d.clone()))
                    .on_drop(cx.listener(move |ed, d: &Clip, w, cx| {
                        if d.owner != cx.entity_id()
                            || d.rule.target != target
                            || d.revision != revision
                            || !ed.studio.as_ref().is_some_and(|s| {
                                s.work.revision == revision
                                    && !s.work.original
                                    && s.work.pane == Pane::Motion
                            })
                        {
                            return;
                        }
                        if let Some(next) = d.next(w)
                            && next != d.rule
                        {
                            ed.invoke_on(
                                Action::Change(Edit::Transition(next)),
                                Some(&target),
                                w,
                                cx,
                            );
                        }
                    }))
            },
        );
    div().w_full().child(el)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenes::motion::Keyframe;
    #[test]
    fn clips_snap_to_their_budget_and_keys_never_cross() {
        let mut r = Rule::preset(Event::Page, "cover", true);
        r.duration_ms = 200;
        r.delay_ms = 20;
        r.keyframes = vec![
            Keyframe {
                at: 30,
                value: 45,
                ease: None,
            },
            Keyframe {
                at: 75,
                value: 82,
                ease: None,
            },
        ];
        assert_eq!(hit(&r, 80, 4), Some(Part::Key(0)));
        assert_eq!(hit(&r, 217, 4), Some(Part::End));
        assert_eq!(hit(&r, 40, 4), Some(Part::Body));
        assert_eq!(shift(&r, Part::Key(0), 500).unwrap().keyframes[0].at, 74);
        assert_eq!(shift(&r, Part::Key(1), -500).unwrap().keyframes[1].at, 31);
        assert_eq!(
            shift(&r, Part::End, 900).unwrap().duration_ms,
            r.event.limit_ms() - 20
        );
        assert_eq!(
            shift(&r, Part::Body, 900).unwrap().delay_ms,
            r.event.limit_ms() - 200
        );
        r.shared_cover = true;
        assert!(shift(&r, Part::Body, 8).is_none());
    }
}

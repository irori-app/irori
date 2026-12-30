//! A drag owns its provisional layout. The editor borrows it only during
//! this gesture, so a cancelled drop never needs a compensating undo.
use super::*;
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct Gesture(RefCell<Option<Rc<Projection>>>);

pub(super) struct Projection {
    pub(super) preview: Option<PreviewScene>,
    pub(super) block: String,
    edit: Edit,
}

impl Workspace {
    pub(super) fn projected_width(&self) -> Option<u8> {
        let proposal = self.projection.upgrade()?;
        if proposal.block != self.selected || proposal.preview.is_none() {
            return None;
        }
        match &proposal.edit {
            Edit::Appearance { style, .. } | Edit::Variant { style, .. } => style.width_percent,
            _ => None,
        }
    }
}

impl Gesture {
    pub(super) fn targets(&self, id: &str) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_some_and(|p| matches!(&p.edit,Edit::Before(target) if target==id))
    }

    pub(super) fn clear(&self, cx: &mut Context<Sheet>) {
        if self.0.borrow_mut().take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn preview(&self, ed: &mut Sheet, block: &str, edit: Edit, cx: &mut Context<Sheet>) {
        if ed.busy || self.0.borrow().as_ref().is_some_and(|p| p.edit == edit) {
            return;
        }
        let Some(s) = &mut ed.studio else { return };
        let ws = &mut s.work;
        let Some(surface) = ws.surface else { return };
        if ws.locked(block)
            || s.pane != Page::Layout
            || s.trying
            || ws.original
            || ws.legacy
            || ws.form.is_some()
        {
            return;
        }
        let Some(scene) = ed.session.current().scenes.get(surface.id) else {
            return;
        };
        let preview = scene
            .preview_edit(surface.id, block, edit.clone())
            .ok()
            .map(|doc| {
                let mut p = PreviewScene::new(doc);
                p.choices.selected = ws.variant.clone();
                p
            });
        let proposal = Rc::new(Projection {
            preview,
            block: block.to_owned(),
            edit,
        });
        ws.projection = Rc::downgrade(&proposal);
        self.0.replace(Some(proposal));
        cx.notify();
    }
}

impl Workspace {
    /// Preserve selection as well as history when a drop is rejected.
    pub(super) fn edit_block(
        &mut self,
        scene: &Scene,
        surface: Surface,
        dropped: Option<&str>,
        edit: Edit,
    ) -> Option<Scene> {
        let block = dropped.unwrap_or(&self.selected);
        if let (Some(_), Edit::Before(target), Some(doc)) = (dropped, &edit, &scene.composition)
            && let Some(node) = doc.root.find(block)
        {
            let nested = node.find(target).is_some();
            if nested || block == doc.root.id || *target == doc.root.id {
                self.problem = Some(t(if nested {
                    "addons.scene.move.outside"
                } else {
                    "addons.scene.move.child"
                }));
                return None;
            }
        }
        match scene.edited(surface.id, block, edit) {
            Ok((scene, selected)) => {
                if dropped.is_some() {
                    self.shared = false;
                    self.reveal.set(true);
                }
                self.selected = selected;
                self.original = false;
                Some(scene)
            }
            Err(e) => {
                self.problem = Some(format!("{e:#}").into());
                None
            }
        }
    }
}

pub(super) fn guide(cx: &App) -> gpui_kit::Div {
    div()
        .debug_selector(|| "scene-width-guide".into())
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .w(gpui_kit::px(2.))
        .bg(cx.theme().primary)
}

// Match only the edge or center that is actually aligned in the projected plan.
// At most two hairlines are painted, and only during an active drag.
fn matches_axis(a: f32, len: f32, b: f32, other: f32) -> Option<f32> {
    [
        (a, b),
        (a + len, b + other),
        (a + len / 2., b + other / 2.),
        (a, b + other),
        (a + len, b),
    ]
    .into_iter()
    .find(|(x, y)| (x - y).abs() < 0.001)
    .map(|(x, _)| x)
}
pub(super) fn alignment(
    render: AnyElement,
    plan: &geometry::Plan<'_>,
    id: &str,
    scale: f32,
    cx: &App,
) -> AnyElement {
    let Some(n) = plan.get(id) else { return render };
    let r = n.rect;
    let mut x = None;
    let mut y = None;
    for sibling in plan
        .nodes
        .iter()
        .filter(|item| item.parent == n.parent && item.id != id)
    {
        let b = sibling.rect;
        x = x.or_else(|| matches_axis(r.x, r.width, b.x, b.width));
        y = y.or_else(|| matches_axis(r.y, r.height, b.y, b.height));
        if x.is_some() && y.is_some() {
            break;
        }
    }
    if let Some(parent) = n.parent.and_then(|key| plan.get(key)) {
        let b = parent.rect;
        x = x.or_else(|| matches_axis(r.x, r.width, b.x, b.width));
        y = y.or_else(|| matches_axis(r.y, r.height, b.y, b.height));
    }
    let ink = cx.theme().primary.opacity(0.8);
    div()
        .relative()
        .w_full()
        .child(render)
        .when_some(x, |d, v| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(gpui_kit::px(1.))
                    .bg(ink)
                    .left(rems(v * scale)),
            )
        })
        .when_some(y, |d, v| {
            d.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(gpui_kit::px(1.))
                    .bg(ink)
                    .top(rems(v * scale)),
            )
        })
        .into_any_element()
}
#[test]
fn guides_only_show_exact_shared_edges_and_centers() {
    assert_eq!(matches_axis(1., 6., 2., 4.), Some(4.));
    assert_eq!(matches_axis(1., 6., 7., 4.), Some(7.));
    assert_eq!(matches_axis(1., 6., 7.2, 4.), None);
}

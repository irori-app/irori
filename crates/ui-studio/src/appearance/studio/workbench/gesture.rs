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
        if s.pane != Page::Layout || s.trying || ws.original || ws.legacy || ws.form.is_some() {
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

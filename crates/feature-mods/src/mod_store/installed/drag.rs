//! Drag-and-drop and load-order reordering for installed mods.

use gpui_kit::{Context, Window};
use irori_services_mods::ModsServiceExt as _;
use irori_ui::components::DraggedItem;
use irori_ui::{backend, run};

use super::super::{ModStoreSection, ui};

pub(super) struct InstalledModDrag;

/// A mod being dragged to a new place in `Stores > Mods > Installed`.
pub(super) type DraggedInstalledMod = DraggedItem<InstalledModDrag>;

impl ModStoreSection {
    pub(super) fn move_installed_mod(
        &mut self,
        mod_id: &str,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selected_running(cx) {
            return;
        }
        let Some(gid) = self.selected_game.clone() else {
            return;
        };
        let Some(view) = self.mods_view.as_mut() else {
            return;
        };
        if !view.list.move_to(mod_id, to) {
            return;
        }
        let order: Vec<String> = view.list.mods.iter().map(|m| m.id.clone()).collect();
        cx.notify();
        let b = backend(cx).clone();
        let req_gid = gid.clone();
        let task = run(cx, async move { b.reorder_mods(&req_gid, order).await });
        cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update_in(cx, |this, w, cx| {
                    ui::push_error_toast(&e, w, cx);
                    if this.selected_game.as_ref() == Some(&gid) {
                        this.load_installed(w, cx);
                    }
                });
            }
        })
        .detach();
    }
}

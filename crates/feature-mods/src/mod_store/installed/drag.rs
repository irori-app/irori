//! Drag-and-drop and load-order reordering for installed mods.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, Context, ExternalPaths, Window};
use irori_services_mods::ModsServiceExt as _;
use irori_ui::components::DraggedItem;
use irori_ui::{backend, run};

use super::super::{ModStoreSection, ui};

pub(super) struct InstalledModDrag;

/// A mod being dragged to a new place in `Stores > Mods > Installed`.
pub(super) type DraggedInstalledMod = DraggedItem<InstalledModDrag>;

impl ModStoreSection {
    pub(in crate::mod_store) fn on_paths_dropped(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_accept_dropped_paths(window, cx) {
            return;
        }
        let Some(task) = crate::recomp::filter_dropped_mod_files(paths.paths(), cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let archives = task.await.unwrap_or_default();
            if archives.is_empty() {
                return;
            }
            if let Err(err) = this.update_in(cx, |this, w, cx| {
                if !this.can_accept_dropped_paths(w, cx) {
                    return;
                }
                match archives.len() {
                    0 => {}
                    1 => {
                        if let Some(path) = archives.into_iter().next() {
                            this.install_local_archive(path, w, cx);
                        }
                    }
                    _ => this.request_bulk_install_archives(archives, w, cx),
                }
            }) {
                tracing::debug!(?err, "mod store closed before dropped files resolved");
            }
        })
        .detach();
    }

    fn can_accept_dropped_paths(&self, window: &mut Window, cx: &mut App) -> bool {
        !window.has_active_dialog(cx)
            && !self.is_selected_running(cx)
            && self.bulk.is_none()
            && self.selected_game_info().is_some_and(|g| g.is_installed)
    }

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

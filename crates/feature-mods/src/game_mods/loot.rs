//! The LOOT buttons of a Bethesda game: sort the plugins, or drop the sort.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, h_flex};
use gpui_kit::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, Window};
use irori_services_mods::{ModsServiceExt as _, ModsView};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::helpers::{notify_error, notify_success};
use super::{ModsPanel, btn_ghost, btn_outline};

impl ModsPanel {
    pub(super) fn render_loot(
        &self,
        view: &ModsView,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sorted = view.plugins_sorted?;
        let locked = self.running(cx) || self.is_busy() || self.sorting;
        let sort = btn_outline("mods-loot-sort", t("game.mods.loot_sort"))
            .icon(IconName::ArrowDownUp)
            .tooltip(t("game.mods.loot_sort_tip"))
            .loading(self.sorting)
            .disabled(locked)
            .on_click(cx.listener(|this, _, w, cx| this.sort_with_loot(w, cx)));
        let mut row = h_flex().gap_2().flex_wrap().justify_end();
        if sorted {
            row = row
                .child(
                    btn_ghost("mods-loot-reset", t("game.mods.loot_reset"))
                        .disabled(locked)
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.change(w, cx, t("game.mods.change_failed"), |b, id| {
                                Box::pin(async move { b.reset_plugin_order(&id).await })
                            });
                        })),
                )
                .child(
                    btn_outline("mods-loot-align", t("game.mods.loot_align"))
                        .tooltip(t("game.mods.loot_align_tip"))
                        .disabled(locked)
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.change(w, cx, t("game.mods.change_failed"), |b, id| {
                                Box::pin(async move { b.align_mods_to_plugins(&id).await })
                            });
                        })),
                );
        }
        Some(row.child(sort).into_any_element())
    }

    fn sort_with_loot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sorting {
            return;
        }
        self.sorting = true;
        cx.notify();
        let (b, id) = (backend(cx).clone(), self.id.clone());
        let task = irori_ui::run(cx, async move { b.sort_plugins(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, w, cx| {
                this.sorting = false;
                match result {
                    Ok(count) => notify_success(
                        t_args("game.mods.loot_sorted", &[("count", &count.to_string())]),
                        w,
                        cx,
                    ),
                    Err(e) => notify_error(t("game.mods.change_failed"), &e, w, cx),
                }
                this.reload(w, cx);
            })
            .ok();
        })
        .detach();
    }
}

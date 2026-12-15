//! Drag-and-drop reordering of the installed mods' load order.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window,
};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, run};

use super::super::{ModStoreSection, ui};

/// A mod being dragged to a new place; also the floating preview.
#[derive(Clone)]
pub(super) struct DraggedInstalledMod {
    pub(super) id: String,
    pub(super) name: SharedString,
}

impl Render for DraggedInstalledMod {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .gap_2()
            .px_3()
            .py_1()
            .rounded(theme.radius)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(hairline_color(cx))
            .shadow_md()
            .text_sm()
            .child(Icon::new(IconName::GripVertical).small())
            .child(self.name.clone())
    }
}

/// `ids` with `dragged` moved to the place `target` holds now, or `None` when
/// nothing would move.
fn order_after_drop(ids: &[String], dragged: &str, target: &str) -> Option<Vec<String>> {
    let from = ids.iter().position(|id| id == dragged)?;
    let to = ids.iter().position(|id| id == target)?;
    if from == to {
        return None;
    }
    let mut order = ids.to_vec();
    let id = order.remove(from);
    order.insert(to, id);
    Some(order)
}

impl ModStoreSection {
    pub(super) fn drop_installed_mod(
        &mut self,
        ids: &[String],
        dragged: &str,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selected_running(cx) {
            return;
        }
        let Some(gid) = self.selected_game.clone() else {
            return;
        };
        let Some(order) = order_after_drop(ids, dragged, target) else {
            return;
        };
        let b = backend(cx).clone();
        let task = run(cx, async move { b.reorder_mods(&gid, order).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if let Err(e) = res {
                    ui::push_error_toast(&e, w, cx);
                }
                this.load_installed(w, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::order_after_drop;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn dropped_mod_takes_the_targets_place() {
        let list = ids(&["a", "b", "c", "d"]);
        assert_eq!(
            order_after_drop(&list, "a", "c"),
            Some(ids(&["b", "c", "a", "d"]))
        );
        assert_eq!(
            order_after_drop(&list, "d", "b"),
            Some(ids(&["a", "d", "b", "c"]))
        );
        assert_eq!(order_after_drop(&list, "b", "b"), None);
        assert_eq!(order_after_drop(&list, "x", "b"), None);
    }
}

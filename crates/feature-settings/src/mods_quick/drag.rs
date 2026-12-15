//! Drag preview for reordering the load order in [`super::ModsQuickPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window,
};
use irori_ui::surface::hairline_color;

/// A mod being dragged to a new place; also the floating preview.
#[derive(Clone)]
pub(super) struct DraggedQuickMod {
    pub(super) id: String,
    pub(super) name: SharedString,
}

impl Render for DraggedQuickMod {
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

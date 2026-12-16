//! Shared floating preview for draggable list rows.

use std::marker::PhantomData;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::{
    Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window,
};

use crate::surface::hairline_color;

/// A dragged list item carrying an `id` and floating `label` preview, scoped to
/// `Tag` so unrelated lists in the same window never accept each other's drops.
pub struct DraggedItem<Tag: 'static> {
    pub id: String,
    pub label: SharedString,
    _tag: PhantomData<fn() -> Tag>,
}

impl<Tag: 'static> Clone for DraggedItem<Tag> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            label: self.label.clone(),
            _tag: PhantomData,
        }
    }
}

impl<Tag: 'static> DraggedItem<Tag> {
    pub fn new(id: impl Into<String>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            _tag: PhantomData,
        }
    }
}

impl<Tag: 'static> Render for DraggedItem<Tag> {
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
            .child(self.label.clone())
    }
}

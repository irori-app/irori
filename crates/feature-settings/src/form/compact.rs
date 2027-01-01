//! Preserve each field's scroll anchor, focus and restore action in a shared row.
use super::{SettingsForm, control_helpers::ColumnScroll};
use crate::registry::FieldSpec;
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, rems,
};
impl SettingsForm {
    pub(super) fn render_field(
        &self,
        spec: &'static FieldSpec,
        narrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.field_layout(spec, narrow, false, window, cx)
    }

    pub(super) fn compact_row(
        &self,
        fields: &[&'static FieldSpec],
        scroll: Option<&ColumnScroll>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let anchor = fields.first().map_or("", |f| f.path);
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .debug_selector(move || format!("compact-{anchor}"))
            .children(fields.iter().map(|f| {
                let path = f.path;
                let element = if path == "panel.quick_launch" {
                    self.inline_panel_row(f, false, window, cx)
                } else {
                    self.field_layout(f, true, true, window, cx)
                };
                div()
                    .flex_grow(1.)
                    .flex_basis(rems(crate::layout::compact::basis(f)))
                    .min_w_0()
                    .child(match scroll {
                        Some(position) => position.target(path, element),
                        None => div().w_full().child(element),
                    })
            }))
            .into_any_element()
    }
}

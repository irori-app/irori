//! Shared row layout for game details.
use super::*;
/// Share of a row's width its label takes; labels wrap within it.
const LABEL_SHARE: f32 = 0.38;

/// A label and value row of the table.
pub(super) fn row(
    label: impl Into<SharedString>,
    value: impl IntoElement,
    muted: Hsla,
) -> AnyElement {
    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .py_1p5()
        .text_sm()
        .child(
            div()
                .w(relative(LABEL_SHARE))
                .flex_shrink_0()
                .text_color(muted)
                .child(label.into()),
        )
        .child(div().flex_1().min_w_0().child(value))
        .into_any_element()
}

/// A plain text value, cut short when it doesn't fit.
pub(super) fn text(value: impl Into<SharedString>) -> AnyElement {
    div().truncate().child(value.into()).into_any_element()
}

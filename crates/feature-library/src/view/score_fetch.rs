//! The backend owns the queue, so changing a filter never cancels a lookup.
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div};
use irori_ui::{backend, i18n::t_args};

pub(super) fn progress(cx: &App) -> Option<AnyElement> {
    let (done, total) = backend(cx).metadata.score_progress()?;
    Some(
        div()
            .text_xs()
            .flex_shrink_0()
            .child(t_args(
                "library.scores.loading_any_progress",
                &[
                    ("fetched", &done.to_string()),
                    ("total", &total.to_string()),
                ],
            ))
            .into_any_element(),
    )
}

//! Event-driven controller hint state shared with desktop feature crates.

pub use irori_ui_kit::controller_hint::*;

/// Render the contextual desktop button-hint bar for `route` when active.
pub fn render_desktop_bar(
    route: &crate::Route,
    cx: &gpui_kit::App,
) -> Option<gpui_kit::AnyElement> {
    use crate::{Route as R, i18n::t};
    let st = current(cx);
    if !st.active
        || matches!(
            route,
            R::BigPicture | R::Onboarding | R::Game(_) | R::YearInReview(_)
        )
    {
        return None;
    }
    let tabs = matches!(
        route,
        R::Library | R::Settings(_) | R::GameSettings(..) | R::Stores
    );
    let labels = [
        t("ui.controller_hint.select"),
        t("ui.controller_hint.back"),
        t("ui.controller_hint.search"),
        t("ui.controller_hint.tabs"),
        t("ui.controller_hint.scroll"),
    ];
    Some(crate::components::desktop_hint_bar(
        st.family.glyphs(),
        st.family.right_stick_glyph(),
        tabs,
        labels,
        cx,
    ))
}

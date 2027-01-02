//! Optional Layer 5b Theme Studio leaf crate: visual desktop theme authoring,
//! desktop widget editor, theme gallery, and side-by-side profile comparison.
//!
//! Compiled behind the `feature-studio` Cargo feature (enabled in `default`)
//! and wired solely through `irori_ui::hooks::studio::StudioHooks`. When
//! omitted (for example in `--no-default-features` builds), all installed
//! themes continue rendering via `irori-ui-widgets`.

#![forbid(unsafe_code)]

use std::sync::Arc;

use gpui_kit::App;
use irori_ui::state::complete_in as complete;

// Plain actions omit the active state. Toggles retain their selected styling.
macro_rules! toolbar {
    ($button:ident, $group:expr, $cx:expr; $($id:literal => $label:expr, $edit:expr $(, $on:expr)?;)+) => {
        $group$(.child($button($id, $label, toolbar!(@active $($on)?), $edit, $cx)))+
    };
    (@active) => { false };
    (@active $on:expr) => { $on };
}

pub mod appearance;
mod i18n;
#[cfg(test)]
mod tests;
pub(crate) mod widget_editor;

pub(crate) use irori_ui_widgets::{cards, labels, orbit, palette};

pub(crate) mod widgets {
    pub(crate) use crate::widget_editor as editor;
    pub(crate) use crate::widget_editor::{Catalog, Destination, is_image_surface, project};
    pub(crate) use irori_ui_widgets::widgets::images;
}

/// Internal host facade unifying direct workspace dependencies for Studio views.
pub(crate) mod host {
    pub use irori_core::GameInfo;
    #[cfg(test)]
    pub use irori_core::Runner;
    pub use irori_settings_schema::settings;
    #[cfg(test)]
    pub use irori_ui::init;
    pub use irori_ui::{
        Models, art, backend, components, gamepad, hooks, i18n, models, motion, native, pack_theme,
        run, state, style, theme, theme_registry, toast, tooltip,
    };
}

enum Chip {
    Widget,
    Composition,
}

/// Preserve each editor's density while sharing focus, hit box and hover behavior.
fn chip(
    id: gpui_kit::SharedString,
    label: gpui_kit::SharedString,
    on: bool,
    style: Chip,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    use gpui_kit::{
        InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
        component::ActiveTheme as _, div, rems,
    };
    use host::style::KeyboardFocusable as _;
    let accent = cx.theme().primary;
    let base = div()
        .id(id.clone())
        .debug_selector(move || id.clone().into())
        .keyboard_focusable(cx)
        .aria_label(label.clone())
        .cursor_pointer()
        .role(gpui_kit::Role::Button)
        .flex()
        .items_center()
        .justify_center()
        .min_w_0()
        .max_w_full()
        .px_2()
        .border_1()
        .hover(move |s| s.bg(accent.opacity(0.22)));
    let text = div().min_w_0().truncate().child(label);
    let dim = cx.theme().foreground;
    match style {
        Chip::Widget => base
            .min_h(rems(2.))
            .rounded_lg()
            .border_color(if on {
                accent.opacity(0.8)
            } else {
                cx.theme().border.opacity(0.6)
            })
            .bg(if on {
                accent.opacity(0.16)
            } else {
                dim.opacity(0.055)
            })
            .child(text.text_sm()),
        Chip::Composition => base
            .min_h(rems(1.85))
            .rounded_md()
            .border_color(accent.opacity(if on { 0.6 } else { 0. }))
            .bg(if on {
                accent.opacity(0.15)
            } else {
                dim.opacity(0.045)
            })
            .text_sm()
            .child(text),
    }
}

/// Register Theme Studio translations and install [`irori_ui::hooks::studio::StudioHooks`].
pub fn init(cx: &mut App) {
    i18n::register();
    cx.set_global(irori_ui::hooks::studio::StudioHooks {
        open_studio: Some(appearance::open_theme_studio),
        open_gallery: Some(appearance::open_theme_gallery),
        open_widget_editor: Some(widget_editor::quick),
        appearance_buttons: Some(|_cx| appearance::button()),
        compare_prepare: Some(Arc::new(|a, b, cx| {
            let job = appearance::compare::prepare(a, b, cx);
            Box::new(move || Ok(Box::new(job()?) as Box<dyn std::any::Any + Send>))
        })),
        compare_mount: Some(Arc::new(|prepared, window, cx| match prepared
            .downcast::<appearance::compare::Pair>()
        {
            Ok(ready) => appearance::compare::mount(*ready, window, cx).into(),
            Err(_) => {
                tracing::warn!("Studio compare_mount received mismatched payload type");
                appearance::compare::fallback_view(cx)
            }
        })),
    });
}

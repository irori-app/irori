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

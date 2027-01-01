//! Pure Layer 5a runtime renderer for declarative v1/v2 theme scenes, custom
//! cards, Orbit carousels, shelves, dashboards, and named extension slots.
//!
//! Contains zero visual-authoring editor code so builds with
//! `--no-default-features` (without `feature-studio`) still render 100% of
//! installed desktop and Big Screen themes.

#![forbid(unsafe_code)]

pub mod cards;
pub mod labels;
pub mod orbit;
pub mod palette;
pub mod v2_runtime;
pub mod widgets;

/// Internal facade keeping runtime submodules concise while declaring honest
/// direct dependencies in `crates/ui-widgets/Cargo.toml`.
pub(crate) mod host {
    pub use irori_core::{GameInfo, Paths, Runner};
    pub use irori_settings_schema::settings;
    pub use irori_ui::{
        animated_backdrop, art, backend, components, focus_zones, format, hooks, i18n, models, nav,
        pack_theme, state, style, surface, theme,
    };
}

use gpui_kit::assets::IconName as I;
use irori_pack_scenes::scenes::NavLink;
/// One visual identity for the live desktop and the theme editor.
pub fn navigation_link(link: NavLink) -> (&'static str, I) {
    match link {
        NavLink::Search => ("shell.search.placeholder", I::Search),
        NavLink::Library => ("shell.nav.library", I::LibraryBig),
        NavLink::Downloads => ("shell.nav.downloads", I::Download),
        NavLink::Stores => ("shell.nav.stores", I::Store),
        NavLink::Stats => ("shell.nav.stats", I::ChartColumn),
        NavLink::Settings => ("shell.nav.settings", I::Settings),
    }
}

//! Desktop authoring dialogs share the same host models and project history.
//! Only the editor reads this index, on its blocking project worker.
use irori_core_io::json_store;
use std::path::{Path, PathBuf};

pub use irori_core::{GameInfo, Paths, Runner};
pub use irori_settings_schema::settings;
pub use irori_ui::{
    Models, animated_backdrop, art, backend, components, focus_zones, format, gamepad, hooks, i18n,
    init, models, motion, native, nav, pack_theme, run, state, style, surface, theme,
    theme_registry, toast, tooltip,
};

fn index() -> Option<PathBuf> {
    Some(Paths::try_get()?.config.join("studio-recent.json"))
}

pub fn recent_projects() -> Vec<PathBuf> {
    index()
        .map(|p| json_store::read_or_default(&p))
        .unwrap_or_default()
}

pub fn remember_projects(paths: &[&Path]) {
    if let Some(path) = index()
        && let Err(e) = json_store::write(&path, &paths)
    {
        tracing::warn!("Cannot save recent studio projects: {e}");
    }
}

use gpui_kit::assets::IconName as I;
use pack_theme::scenes::NavLink;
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

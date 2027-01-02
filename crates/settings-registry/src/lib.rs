//! The field registry: one static description per editable setting.
//!
//! A field is addressed by its JSON path in the serialized settings
//! (`AppSettings` for application fields, `GameSettings` for launch fields;
//! the two share keys because `AppSettings` flattens its game defaults). A
//! dotted path reaches into an object (`gamescope.fpsLimiter`,
//! `iroriUi.fontSize`). The first segment of a game field's path is the key
//! stored in a game's sparse override map.
//!
//! Labels, help, group names, tags, placeholders and option names are
//! translation keys (`settings.field.<id>.label`, …) resolved when rendered,
//! so a language change applies on the next frame. Keywords stay English and
//! the search also matches the English text, so a query works whichever
//! language the interface uses.
//!
//! The registry drives rendering order, grouping and the settings search.

pub mod catalog;
pub mod changed_defaults;
mod fields_app;
mod fields_big_picture;
mod fields_controller;
mod fields_downloads;
mod fields_general;
mod fields_gpu;
mod fields_launch;
mod fields_runtime;
mod fields_wine;
pub mod form_rules;
pub mod game_changes;
pub mod game_sections;
pub mod launch_presets;
pub mod layout;
mod options;
pub mod preview;
mod primitives;
pub mod sections;
pub mod sysinfo_format;
mod types;
pub mod value;
pub mod values;

pub use options::NETWORK_MODE;
pub use types::PanelLayoutMode;
pub use types::{
    ActionKind, ChoiceOption, ChoiceValue, Condition, CustomKind, FieldKind, FieldSection,
    FieldSpec, Label, Need, NeedContext, PanelKind, Scope, TextKind,
};

const SECTIONS: &[&[FieldSpec]] = &[
    fields_general::BASICS_AND_WINDOW,
    fields_big_picture::FIELDS,
    fields_downloads::FIELDS,
    fields_general::UPDATES_AND_INTEGRATIONS,
    fields_controller::FIELDS,
    fields_app::APPEARANCE,
    fields_app::ADVANCED,
    fields_wine::FIELDS,
    fields_runtime::FIELDS,
    fields_gpu::FIELDS,
    fields_launch::FIELDS,
    fields_app::SAVES,
];

const fn total_fields(sections: &[&[FieldSpec]]) -> usize {
    let mut total = 0;
    let mut i = 0;
    while i < sections.len() {
        total += sections[i].len();
        i += 1;
    }
    total
}

const fn concat_fields<const N: usize>(sections: &[&[FieldSpec]]) -> [FieldSpec; N] {
    let mut out = [sections[0][0]; N];
    let mut out_idx = 0;
    let mut s = 0;
    while s < sections.len() {
        let section = sections[s];
        let mut i = 0;
        while i < section.len() {
            out[out_idx] = section[i];
            out_idx += 1;
            i += 1;
        }
        s += 1;
    }
    out
}

const TOTAL_FIELDS: usize = total_fields(SECTIONS);

static FIELDS_DATA: [FieldSpec; TOTAL_FIELDS] = concat_fields(SECTIONS);

/// Every field, in display order.
pub static FIELDS: &[FieldSpec] = &FIELDS_DATA;

/// The field with this path.
pub fn find(path: &str) -> Option<&'static FieldSpec> {
    FIELDS.iter().find(|f| f.path == path)
}

/// Fields of one section, in display order.
pub fn section_fields(section: FieldSection) -> impl Iterator<Item = &'static FieldSpec> {
    FIELDS
        .iter()
        .filter(move |f| f.supported_on_host() && f.section == section)
}

/// Fields matching a search query, in display order. Empty for a blank query.
pub fn search(query: &str) -> impl Iterator<Item = &'static FieldSpec> + '_ {
    FIELDS
        .iter()
        .filter(move |f| f.supported_on_host() && f.matches(query))
}

use irori_ui::i18n::{Catalogs, CompactCatalog};
use once_cell::sync::Lazy;
pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("settings.");
static ENGLISH: Lazy<CompactCatalog> = Lazy::new(|| CATALOGS.decode_compact("en"));

/// English text of `key` whatever the interface language (the settings
/// search also matches it); empty for an unknown key.
pub fn english(key: &str) -> &'static str {
    ENGLISH.get(key).unwrap_or("")
}

pub fn override_key(path: &str) -> &str {
    path.split('.').next().unwrap_or(path)
}

/// Filter [`FIELDS`] for a settings form target (`None` = App or Defaults via
/// `defaults`, `Some(id)` = per-game form with optional loaded `GameInfo`).
pub fn fields_for_form(
    game: Option<(&irori_core::GameId, Option<&irori_core::GameInfo>)>,
    defaults: bool,
) -> Vec<&'static FieldSpec> {
    let target_game = game.and_then(|(_, g)| g);
    let is_flatpak = target_game.is_some_and(|g| g.flatpak_app_id.is_some());
    let is_ms_store = target_game.is_some_and(|g| g.ms_store_aumid.is_some());
    let is_browser = target_game.is_some_and(|g| g.browser_url.is_some());
    let is_packaged = is_flatpak || is_ms_store;
    let is_trackable =
        game.is_some_and(|(id, _)| id.runner == irori_core::Runner::Sideload) && !is_browser;
    FIELDS
        .iter()
        .filter(|f| f.supported_on_host())
        .filter(|f| match game {
            None if !defaults => f.scope == Scope::App,
            None => f.applies_to_game(false),
            Some((id, _)) => {
                f.applies_to_game(true)
                    && ((!f.path.starts_with("iroriSandbox.") && f.path != "panel.windows-sandbox")
                        || (!is_packaged && irori_runtime::sandbox::applies_to(&id.runner)))
                    && (!is_packaged || f.path != "targetExe")
                    && (!(is_packaged || is_browser) || f.path != "iroriBypassLauncher")
                    && (!is_ms_store || f.path != "launcherArgs")
                    && (f.path != "iroriWorkingDir" || is_flatpak)
                    && (!matches!(
                        f.path,
                        "iroriSessionTrackMode"
                            | "iroriSessionTrackProcess"
                            | "iroriSessionTrackFolder"
                    ) || is_trackable)
                    && (f.path != irori_file_achievements::APP_ID_KEY
                        || irori_file_achievements::applies_to(id.runner.clone()))
                    && (f.path != "iroriAureliaSteamMode" || id.runner == irori_core::Runner::Steam)
            }
        })
        .collect()
}

//! Pure launch-preset naming, tagging, review-merge planning, game filtering,
//! and library folder partitioning helpers shared by `irori-settings`.

use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::SharedString;
use irori_core::{GameId, GameInfo};
use irori_settings_schema::{
    GameSettings, GameSettingsOverrides as Overrides, LaunchPreset, LibraryFolder, folder_name,
    library_folder_of, merged_lists, same_folder,
};
use irori_ui::i18n::{t, t_args};

/// Settings key for the per-game launch programs list (`iroriLaunchPrograms`).
pub const LAUNCH_PROGRAMS_KEY: &str = "iroriLaunchPrograms";

/// Translation key stem of a built-in preset (`builtin:steam-deck-handheld`
/// → `settings.presets.builtin.steam_deck_handheld`).
pub fn builtin_key(id: &str) -> Option<String> {
    let slug = id.strip_prefix("builtin:")?;
    Some(format!(
        "settings.presets.builtin.{}",
        slug.replace('-', "_")
    ))
}

/// Translation key naming one settings key a preset holds.
pub fn setting_label_key(key: &str) -> &'static str {
    match key {
        "gamescope" => "settings.group.gamescope",
        LAUNCH_PROGRAMS_KEY => "settings.field.panel_launch_programs.label",
        _ => crate::find(key).map_or("settings.presets.other_setting", |f| f.label),
    }
}

/// The preset's name in the interface language.
pub fn preset_name(preset: &LaunchPreset) -> SharedString {
    match builtin_key(&preset.id) {
        Some(stem) => t(&format!("{stem}.name")),
        None => preset.name.clone().into(),
    }
}

/// What the preset does: Irori's own description, or the settings it holds.
pub fn preset_description(preset: &LaunchPreset) -> SharedString {
    if let Some(stem) = builtin_key(&preset.id) {
        return t(&format!("{stem}.description"));
    }
    let names: Vec<String> = preset
        .keys()
        .into_iter()
        .map(|k| t(setting_label_key(k)).to_string())
        .collect();
    t_args("settings.presets.sets", &[("settings", &names.join(", "))])
}

/// Whether applying this built-in preset to global game defaults is risky
/// because it throttles hardware or limits compatibility for modern games.
pub fn is_per_game_oriented(preset: &LaunchPreset) -> bool {
    preset.id == "builtin:older-32-bit-game"
}

/// Short setting labels shown as tags under a preset row.
pub fn preset_tags(preset: &LaunchPreset) -> Vec<SharedString> {
    const MAX_TAGS: usize = 4;
    let keys = preset.keys();
    let mut tags: Vec<SharedString> = keys
        .iter()
        .take(MAX_TAGS)
        .map(|k| t(setting_label_key(k)))
        .collect();
    if keys.len() > MAX_TAGS {
        tags.push(format!("+{}", keys.len() - MAX_TAGS).into());
    }
    tags
}

/// Installed games whose title contains `query` (case-insensitive), in
/// library order.
pub fn filter_preset_games(games: &[(GameId, String)], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    games
        .iter()
        .enumerate()
        .filter(|(_, (_, title))| query.is_empty() || title.to_lowercase().contains(&query))
        .map(|(ix, _)| ix)
        .collect()
}

/// How a sparse launch preset merges with existing overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetMergePolicy {
    Keep,
    Add,
    Replace,
}

/// Prepare a sparse `preset` for application against `own` overrides and
/// effective `current` settings under `policy`.
pub fn prepare_preset(
    preset: &LaunchPreset,
    own: &Overrides,
    current: &GameSettings,
    policy: PresetMergePolicy,
) -> LaunchPreset {
    let mut out = preset.clone();
    if policy == PresetMergePolicy::Replace {
        return out;
    }
    let values = serde_json::to_value(current).unwrap_or_default();
    out.values.retain(|key, value| {
        let custom = own.0.get(key);
        if policy == PresetMergePolicy::Keep && custom.is_some() {
            return false;
        }
        let Some(field) = merged_lists::key_field(key) else {
            return custom.is_none();
        };
        let existing: HashSet<_> = [values.get(key), custom]
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_array())
            .flatten()
            .filter_map(|v| v.get(field)?.as_str())
            .collect();
        let Some(items) = value.as_array_mut() else {
            return false;
        };
        items.retain(|v| {
            v.get(field)
                .and_then(|s| s.as_str())
                .is_some_and(|name| !existing.contains(name))
        });
        !items.is_empty()
    });
    out
}

/// Partition installed, Irori-managed games into buckets matching `folders`.
pub fn games_by_folder(
    folders: &[LibraryFolder],
    games: impl Iterator<Item = Arc<GameInfo>>,
) -> Vec<Vec<Arc<GameInfo>>> {
    let mut out = vec![Vec::new(); folders.len()];
    for game in games {
        if !game.is_installed || !game.id().runner.manages_installs() {
            continue;
        }
        if let Some(ix) = game
            .install_path()
            .and_then(|p| library_folder_of(folders, &p))
        {
            out[ix].push(game);
        }
    }
    out
}

/// Append a new library folder if `path` is distinct from `default_path` and
/// every existing entry in `list`, defaulting blank names from the folder leaf.
pub fn with_folder(
    default_path: &str,
    list: &[LibraryFolder],
    name: &str,
    path: &str,
) -> Option<Vec<LibraryFolder>> {
    if same_folder(default_path, path) || list.iter().any(|f| same_folder(&f.path, path)) {
        return None;
    }
    let name = match name.trim() {
        "" => folder_name(path),
        name => name.to_string(),
    };
    let mut list = list.to_vec();
    list.push(LibraryFolder {
        name,
        path: path.to_string(),
    });
    Some(list)
}

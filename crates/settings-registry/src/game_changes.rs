//! Pure headless index of which per-game settings sections and sub-tabs
//! currently contain overrides relative to the user's `GameDefaults`.

use std::collections::HashSet;

use irori_settings_schema::settings::{GameSettings, GameSettingsOverrides};

use crate::value::effective_overrides;
use crate::{self as registry, FieldSection};

use crate::game_sections::GameSection;

/// Cached summary of which `GameSettingsView` sections and sub-tabs currently
/// contain at least one effective per-game override.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GameChangedIndex {
    sections: HashSet<GameSection>,
    subtabs: HashSet<(GameSection, &'static str)>,
    total_count: usize,
}

pub fn preference_count<'a>(keys: impl Iterator<Item = &'a str>) -> usize {
    let mut seen = false;
    keys.filter(|k| {
        !matches!(*k, "enableDXVKFpsLimit" | "DXVKFpsCap") || !std::mem::replace(&mut seen, true)
    })
    .count()
}

impl GameChangedIndex {
    /// Compute changed sections, sub-tabs, and total override count from
    /// `defaults` and `overrides`.
    ///
    /// Uses `effective_overrides` so `total_count()` always matches
    /// `SettingsForm::overridden_count()` and `Changed · N`. On-disk state
    /// panels (`ReShade`, `Mods`, `HexPatches`, `Artwork` files) do not write
    /// override keys and stay excluded.
    pub fn compute(defaults: &GameSettings, overrides: &GameSettingsOverrides) -> Self {
        let keys = effective_overrides(defaults, overrides);
        Self::from_override_keys(&keys)
    }

    pub fn from_override_keys(keys: &[String]) -> Self {
        let mut index = Self {
            sections: HashSet::new(),
            subtabs: HashSet::new(),
            total_count: preference_count(keys.iter().map(String::as_str)),
        };
        for key in keys {
            if let Some((section, subtab)) = section_and_subtab_for_key(key) {
                index.sections.insert(section);
                if let Some(tab) = subtab {
                    index.subtabs.insert((section, tab));
                }
            }
        }
        index
    }

    pub fn has_section(&self, section: GameSection) -> bool {
        self.sections.contains(&section)
    }

    pub fn has_subtab(&self, section: GameSection, tab: &str) -> bool {
        self.subtabs.contains(&(section, tab))
    }

    pub fn total_count(&self) -> usize {
        self.total_count
    }
}

fn section_and_subtab_for_key(key: &str) -> Option<(GameSection, Option<&'static str>)> {
    match key {
        "iroriGameHud" | "showFps" => Some((GameSection::PerformanceHud, None)),
        "iroriLsfg" | "iroriAfmf" | "iroriSmoothMotion" | "iroriSmoothMotionGraphicsQueue" => {
            Some((GameSection::FrameGen, None))
        }
        "iroriOptiscaler" => Some((GameSection::OptiScaler, None)),
        "iroriVkBasalt" => Some((GameSection::ShadersHdr, None)),
        "iroriReplay" => Some((GameSection::Replay, None)),
        "iroriLaunchPrograms" => Some((GameSection::Launch, None)),
        "gamescope" => Some((GameSection::DisplayPerformance, Some("gamescope"))),
        other => {
            let spec = registry::FIELDS
                .iter()
                .find(|f| f.override_key() == other || f.path == other)?;
            Some(home_for_spec(spec))
        }
    }
}

pub fn home_for_spec(spec: &registry::FieldSpec) -> (GameSection, Option<&'static str>) {
    match spec.section {
        FieldSection::Wine => (GameSection::Wine, Some("compatibility")),
        FieldSection::Launch => (GameSection::Launch, None),
        FieldSection::Gpu if crate::layout::game_subtab_of(spec) == Some("upscalers") => {
            (GameSection::Upscaling, None)
        }
        FieldSection::Gpu => (GameSection::DisplayPerformance, Some("display-gpu")),
        FieldSection::Performance => match crate::layout::game_subtab_of(spec) {
            Some("gamescope") => (GameSection::DisplayPerformance, Some("gamescope")),
            Some("hud") => (GameSection::PerformanceHud, None),
            Some("optiscaler") => (GameSection::OptiScaler, None),
            Some("replay") => (GameSection::Replay, None),
            _ if matches!(spec.path, "enableDXVKFpsLimit" | "DXVKFpsCap") => {
                (GameSection::PerformanceHud, None)
            }
            _ => (GameSection::DisplayPerformance, Some("display-gpu")),
        },
        FieldSection::CloudSaves => (GameSection::CloudSaves, None),
        FieldSection::Artwork => (GameSection::Artwork, None),
        _ => (GameSection::Launch, None),
    }
}

#[cfg(test)]
mod tests;

//! Pure headless index of which per-game settings sections and sub-tabs
//! currently contain overrides relative to the user's `GameDefaults`.

use std::collections::HashSet;

use irori_core::settings::{GameSettings, GameSettingsOverrides};

use crate::registry::{self, FieldSection};
use crate::value::effective_overrides;

use super::GameSection;

/// Cached summary of which `GameSettingsView` sections and sub-tabs currently
/// contain at least one effective per-game override.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct GameChangedIndex {
    sections: HashSet<GameSection>,
    subtabs: HashSet<(GameSection, &'static str)>,
    total_count: usize,
}

impl GameChangedIndex {
    /// Compute changed sections, sub-tabs, and total override count from
    /// `defaults` and `overrides`.
    ///
    /// Uses `effective_overrides` so `total_count()` always matches
    /// `SettingsForm::overridden_count()` and `Changed · N`. On-disk state
    /// panels (`ReShade`, `Mods`, `HexPatches`, `Artwork` files) do not write
    /// override keys and stay excluded.
    pub(crate) fn compute(defaults: &GameSettings, overrides: &GameSettingsOverrides) -> Self {
        let keys = effective_overrides(defaults, overrides);
        Self::from_override_keys(&keys)
    }

    pub(crate) fn from_override_keys(keys: &[String]) -> Self {
        let mut index = Self {
            sections: HashSet::new(),
            subtabs: HashSet::new(),
            total_count: crate::form::preference_count(keys.iter().map(String::as_str)),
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

    pub(crate) fn has_section(&self, section: GameSection) -> bool {
        self.sections.contains(&section)
    }

    pub(crate) fn has_subtab(&self, section: GameSection, tab: &str) -> bool {
        self.subtabs.contains(&(section, tab))
    }

    #[cfg(test)]
    pub(crate) fn total_count(&self) -> usize {
        self.total_count
    }
}

fn section_and_subtab_for_key(key: &str) -> Option<(GameSection, Option<&'static str>)> {
    match key {
        "iroriGameHud" => Some((GameSection::PerformanceHud, None)),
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

fn home_for_spec(spec: &registry::FieldSpec) -> (GameSection, Option<&'static str>) {
    match spec.section {
        FieldSection::Wine => (GameSection::Wine, Some("compatibility")),
        FieldSection::Launch => (GameSection::Launch, None),
        FieldSection::Gpu => (GameSection::DisplayPerformance, Some("display-gpu")),
        FieldSection::Performance => match crate::layout::game_subtab_of(spec) {
            Some("gamescope") => (GameSection::DisplayPerformance, Some("gamescope")),
            Some("hud") => (GameSection::PerformanceHud, None),
            Some("optiscaler") => (GameSection::OptiScaler, None),
            Some("replay") => (GameSection::Replay, None),
            _ if cfg!(windows) && matches!(spec.path, "enableDXVKFpsLimit" | "DXVKFpsCap") => {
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
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_overrides_report_zero_sections_and_total() {
        let defaults = GameSettings::default();
        let overrides = GameSettingsOverrides::default();
        let idx = GameChangedIndex::compute(&defaults, &overrides);
        assert_eq!(idx.total_count(), 0);
        for s in GameSection::ALL {
            assert!(!idx.has_section(s), "unexpected changed section {s:?}");
        }
    }

    #[test]
    fn maps_form_fields_gamescope_and_dedicated_panels_accurately() {
        let defaults = GameSettings::default();
        let mut overrides = GameSettingsOverrides::default();
        overrides.set("showFps", json!(true));
        overrides.set("launcherArgs", json!("--skip"));
        overrides.set("gamescope", json!({ "enableHdr": true }));
        overrides.set("iroriGameHud", json!({ "mode": "custom" }));
        overrides.set("iroriLsfg", json!({ "enabled": true }));
        overrides.set("iroriOptiscaler", json!({ "forceReflex": 2 }));
        overrides.set("iroriVkBasalt", json!({ "enabled": true }));
        overrides.set("iroriReplay", json!({ "enabled": true }));
        overrides.set(
            "iroriLaunchPrograms",
            json!([{ "path": "/bin/true", "args": "", "delaySeconds": 0 }]),
        );

        let idx = GameChangedIndex::compute(&defaults, &overrides);
        assert_eq!(
            idx.total_count(),
            effective_overrides(&defaults, &overrides).len()
        );
        assert!(idx.has_section(GameSection::Launch));
        assert!(idx.has_section(GameSection::DisplayPerformance));
        assert!(idx.has_subtab(GameSection::DisplayPerformance, "gamescope"));
        assert!(idx.has_section(GameSection::PerformanceHud));
        assert!(idx.has_section(GameSection::FrameGen));
        assert!(idx.has_section(GameSection::OptiScaler));
        assert!(idx.has_section(GameSection::ShadersHdr));
        assert!(idx.has_section(GameSection::Replay));
        // On-disk panels must never be flagged.
        assert!(!idx.has_section(GameSection::Mods));
        assert!(!idx.has_section(GameSection::HexPatches));
        assert!(!idx.has_section(GameSection::Artwork));
        assert!(!idx.has_section(GameSection::Changed));
    }

    #[test]
    fn wine_and_display_gpu_overrides_map_to_expected_subtabs() {
        let defaults = GameSettings::default();
        let mut overrides = GameSettingsOverrides::default();
        overrides.set("enableEsync", json!(!defaults.enable_esync));
        overrides.set("enableDXVKFpsLimit", json!(true));

        let idx = GameChangedIndex::compute(&defaults, &overrides);
        assert_eq!(idx.total_count(), 2);
        assert!(idx.has_section(GameSection::Wine));
        assert!(idx.has_subtab(GameSection::Wine, "compatibility"));
        assert!(!idx.has_subtab(GameSection::Wine, "tools"));
        if cfg!(windows) {
            assert!(idx.has_section(GameSection::PerformanceHud));
        } else {
            assert!(idx.has_section(GameSection::DisplayPerformance));
            assert!(idx.has_subtab(GameSection::DisplayPerformance, "display-gpu"));
            assert!(!idx.has_subtab(GameSection::DisplayPerformance, "gamescope"));
        }
    }
}

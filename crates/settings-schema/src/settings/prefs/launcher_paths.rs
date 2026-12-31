//! Custom data folders for external game launchers (`iroriLauncherPaths`).

use serde::{Deserialize, Serialize};

/// Custom data folders for external game launchers (`iroriLauncherPaths`),
/// used when a launcher is portable, installed on another drive, or uses a
/// non-standard config path. Empty strings fall back to automatic discovery.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LauncherPaths {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub heroic: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lutris: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bottles: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub faugus: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub playnite: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub scummvm: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub itch: String,
}

impl LauncherPaths {
    fn non_empty(raw: &str) -> Option<std::path::PathBuf> {
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| irori_core::paths::expand_home(trimmed))
    }

    pub fn heroic_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.heroic)
    }

    pub fn lutris_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.lutris)
    }

    pub fn bottles_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.bottles)
    }

    pub fn faugus_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.faugus)
    }

    pub fn playnite_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.playnite)
    }

    pub fn scummvm_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.scummvm)
    }

    pub fn itch_path(&self) -> Option<std::path::PathBuf> {
        Self::non_empty(&self.itch)
    }

    pub fn for_id(&self, id: &str) -> Option<std::path::PathBuf> {
        match id {
            "heroic" => self.heroic_path(),
            "lutris" => self.lutris_path(),
            "bottles" => self.bottles_path(),
            "faugus" => self.faugus_path(),
            "playnite" => self.playnite_path(),
            "scummvm" => self.scummvm_path(),
            "itch" => self.itch_path(),
            _ => None,
        }
    }

    pub fn set_for_id(&mut self, id: &str, value: Option<String>) {
        let next = value.unwrap_or_default();
        match id {
            "heroic" => self.heroic = next,
            "lutris" => self.lutris = next,
            "bottles" => self.bottles = next,
            "faugus" => self.faugus = next,
            "playnite" => self.playnite = next,
            "scummvm" => self.scummvm = next,
            "itch" => self.itch = next,
            _ => {}
        }
    }
}

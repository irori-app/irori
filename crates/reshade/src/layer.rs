//! The graphics mods Irori puts into a game folder, and what they share.
//!
//! Every graphics mod goes through the same layer: [`crate::detect`] finds
//! the program that draws the game and the folder its files go to,
//! [`crate::fetch`] downloads from the mod's official source into a cache,
//! [`crate::journal`] writes the files with a manifest of their hashes,
//! turns the mod on and off by renaming one file, and removes only what it
//! wrote and nobody changed. A [`GraphicsMod`] names which mod a manifest
//! belongs to, where its manifest is kept and where its downloads are
//! cached.

use std::path::PathBuf;

use irori_core::{GameId, Paths};
use serde::{Deserialize, Serialize};

/// A graphics mod Irori can install into a game.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraphicsMod {
    /// ReShade itself. Manifests written before Irori knew other mods name
    /// no mod and are ReShade's.
    #[default]
    Reshade,
    /// A RenoDX HDR add-on, loaded by ReShade's build with add-on support.
    Renodx,
    /// OptiScaler upscaling and frame generation layer.
    Optiscaler,
    /// User-imported local DLSS / NGX DLL swaps and companions.
    Dlss,
}

impl GraphicsMod {
    /// The mod's name; never translated.
    pub fn name(self) -> &'static str {
        match self {
            GraphicsMod::Reshade => "ReShade",
            GraphicsMod::Renodx => "RenoDX",
            GraphicsMod::Optiscaler => "OptiScaler",
            GraphicsMod::Dlss => "DLSS / NGX",
        }
    }

    /// Whether this is ReShade (for `skip_serializing_if`, so ReShade's
    /// manifests keep the shape they had).
    pub fn is_reshade(&self) -> bool {
        *self == GraphicsMod::Reshade
    }

    /// Root folder holding every game's install manifests for this mod.
    pub fn journals_root(self) -> PathBuf {
        let base = Paths::get().data.join("reshade");
        match self {
            GraphicsMod::Reshade => base,
            GraphicsMod::Renodx => base.join("renodx"),
            GraphicsMod::Optiscaler => base.join("optiscaler"),
            GraphicsMod::Dlss => base.join("dlss"),
        }
    }

    /// Where a game's install manifest of this mod lives.
    pub fn journal_path(self, id: &GameId) -> PathBuf {
        let file = format!("{}.json", irori_core::paths::sanitize(&id.app_name));
        self.journals_root().join(id.runner.id()).join(file)
    }

    /// Where this mod's downloads or local staging files are cached.
    pub fn cache_dir(self) -> PathBuf {
        let base = Paths::get().cache.join("reshade");
        match self {
            GraphicsMod::Reshade => base,
            GraphicsMod::Renodx => base.join("renodx"),
            GraphicsMod::Optiscaler => base.join("optiscaler"),
            GraphicsMod::Dlss => base.join("dlss"),
        }
    }

    /// Folder storing content-addressed user-imported DLSS/NGX DLL blobs.
    pub fn dlss_library_dir() -> PathBuf {
        GraphicsMod::Dlss.journals_root().join("library")
    }

    /// JSON index listing user-imported DLSS/NGX library entries.
    pub fn dlss_library_index() -> PathBuf {
        GraphicsMod::Dlss.journals_root().join("library.json")
    }

    /// Folder storing content-addressed backups of original game DLSS/NGX DLLs.
    pub fn dlss_backups_dir() -> PathBuf {
        GraphicsMod::Dlss.journals_root().join("backups")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_serializes_the_mods() {
        assert_eq!(GraphicsMod::default(), GraphicsMod::Reshade);
        assert_eq!(GraphicsMod::Reshade.name(), "ReShade");
        assert_eq!(GraphicsMod::Renodx.name(), "RenoDX");
        assert_eq!(GraphicsMod::Optiscaler.name(), "OptiScaler");
        assert_eq!(
            serde_json::to_string(&GraphicsMod::Reshade).unwrap(),
            "\"reshade\""
        );
        assert_eq!(
            serde_json::from_str::<GraphicsMod>("\"renodx\"").unwrap(),
            GraphicsMod::Renodx
        );
        assert_eq!(
            serde_json::to_string(&GraphicsMod::Optiscaler).unwrap(),
            "\"optiscaler\""
        );
        assert_eq!(
            serde_json::from_str::<GraphicsMod>("\"optiscaler\"").unwrap(),
            GraphicsMod::Optiscaler
        );
        assert_eq!(GraphicsMod::Dlss.name(), "DLSS / NGX");
        assert_eq!(
            serde_json::to_string(&GraphicsMod::Dlss).unwrap(),
            "\"dlss\""
        );
        assert_eq!(
            serde_json::from_str::<GraphicsMod>("\"dlss\"").unwrap(),
            GraphicsMod::Dlss
        );
    }

    #[test]
    fn optiscaler_paths_sit_under_reshade_roots() {
        let id = GameId::new(irori_core::Runner::Legendary, "MyGame");
        let journal = GraphicsMod::Optiscaler.journal_path(&id);
        assert!(journal.ends_with("reshade/optiscaler/legendary/MyGame.json"));
        let cache = GraphicsMod::Optiscaler.cache_dir();
        assert!(cache.ends_with("reshade/optiscaler"));
    }
}

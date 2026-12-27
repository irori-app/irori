//! Wine and Proton build types split out of `settings/game.rs`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WineKind {
    #[default]
    Wine,
    Proton,
    Crossover,
    Toolkit,
}

/// A Wine or Proton build usable to run Windows games.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct WineInstallation {
    /// `bin/wine` for Wine builds, the `proton` script for Proton.
    pub bin: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: WineKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lib: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lib32: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wineserver: Option<String>,
}

impl WineInstallation {
    pub fn is_proton(&self) -> bool {
        self.kind == WineKind::Proton
    }

    pub fn is_set(&self) -> bool {
        !self.bin.is_empty()
    }
}

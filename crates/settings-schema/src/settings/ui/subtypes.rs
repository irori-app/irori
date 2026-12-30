//! Auxiliary preference types for [`super`]: library backdrop blur, list
//! columns, and Recomp store layout preferences.

use serde::{Deserialize, Serialize};

/// Which media sources appear in the Desktop title bar mini-player
/// (`titleBarMedia`): all system and Irori sources, only Irori's ambient
/// music, or hidden completely. Values a newer Irori writes read as
/// [`TitleBarMediaMode::All`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleBarMediaMode {
    #[default]
    All,
    IroriOnly,
    Off,
}

impl<'de> Deserialize<'de> for TitleBarMediaMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "irori_only" => TitleBarMediaMode::IroriOnly,
            "off" => TitleBarMediaMode::Off,
            _ => TitleBarMediaMode::All,
        })
    }
}

/// Blur level for the library background (`libraryBackgroundBlur`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryBackgroundBlur {
    /// Stronger blur for quiet, low-detail ambience behind dense views.
    Soft,
    /// Full-detail backdrop with no Gaussian blur.
    Sharp,
    /// Soft-focus ambient blur. Last, so newer values fall back to it.
    #[default]
    #[serde(other)]
    Standard,
}

/// Card layout mode for `Stores -> Recomp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecompLayout {
    Wide,
    List,
    /// Last, so any layout added by a newer Irori falls back to the portrait grid.
    #[default]
    #[serde(other)]
    Grid,
}

/// Sort order for `Stores -> Recomp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecompSortPref {
    Downloads,
    Rating,
    Updated,
    Alpha,
    /// Last, so any sort added by a newer Irori falls back to Popular.
    #[default]
    #[serde(other)]
    Popular,
}

/// Persisted view, filter, and favorite defaults for `Stores -> Recomp` (`ui.recomps`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RecompStorePrefs {
    pub layout: RecompLayout,
    pub sort: RecompSortPref,
    pub native_only: bool,
    pub hide_installed: bool,
    pub consoles_only: bool,
    pub steam_deck_only: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub favorites: Vec<String>,
}

/// Row height in the library's List view (`libraryListRowSize`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListRowSize {
    Compact,
    Large,
    /// Last, so a size a newer Irori writes reads as this one.
    #[default]
    #[serde(other)]
    Medium,
}

/// Which data columns the library's List view shows (`libraryListColumns`).
/// Title and actions always stay; narrow windows still drop columns from the
/// chosen set so the title stays readable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ListColumns {
    pub store: bool,
    pub size: bool,
    pub playtime: bool,
    pub last_played: bool,
    pub status: bool,
    /// ProtonDB compatibility column ("On Linux").
    pub compat: bool,
    /// Critic review score column.
    pub score: bool,
}

impl Default for ListColumns {
    fn default() -> Self {
        Self {
            store: true,
            size: false,
            playtime: true,
            last_played: true,
            status: true,
            compat: cfg!(target_os = "linux"),
            score: false,
        }
    }
}

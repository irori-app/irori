//! Auxiliary preference types for [`super`]: library backdrop blur, list
//! columns, Recomp store layout preferences, and declarative pack slots.

use serde::{Deserialize, Serialize};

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

/// Active declarative pack slots (`iroriUi.packSlots`).
///
/// Specific surface/asset slots (`desktopPack`, `bigpicturePack`, `iconPack`,
/// `glyphPack`, `soundPack`) take precedence over `primaryPack`, which in turn
/// takes precedence over legacy `themeName` / `bigPictureTheme` when set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PackSlotsPrefs {
    pub primary_pack: Option<String>,
    pub desktop_pack: Option<String>,
    pub bigpicture_pack: Option<String>,
    pub icon_pack: Option<String>,
    pub glyph_pack: Option<String>,
    pub sound_pack: Option<String>,
}

impl PackSlotsPrefs {
    fn non_empty(slot: Option<&str>) -> Option<&str> {
        slot.map(str::trim).filter(|s| !s.is_empty())
    }

    pub fn is_empty(&self) -> bool {
        [
            self.primary_pack.as_deref(),
            self.desktop_pack.as_deref(),
            self.bigpicture_pack.as_deref(),
            self.icon_pack.as_deref(),
            self.glyph_pack.as_deref(),
            self.sound_pack.as_deref(),
        ]
        .into_iter()
        .all(|s| Self::non_empty(s).is_none())
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn effective_desktop_pack(&self) -> Option<&str> {
        Self::non_empty(self.desktop_pack.as_deref())
            .or_else(|| Self::non_empty(self.primary_pack.as_deref()))
    }

    pub fn effective_bigpicture_pack(&self) -> Option<&str> {
        Self::non_empty(self.bigpicture_pack.as_deref())
            .or_else(|| Self::non_empty(self.primary_pack.as_deref()))
    }

    pub fn effective_icon_pack(&self) -> Option<&str> {
        Self::non_empty(self.icon_pack.as_deref())
            .or_else(|| Self::non_empty(self.primary_pack.as_deref()))
    }

    pub fn effective_glyph_pack(&self) -> Option<&str> {
        Self::non_empty(self.glyph_pack.as_deref())
            .or_else(|| Self::non_empty(self.primary_pack.as_deref()))
    }

    pub fn effective_sound_pack(&self) -> Option<&str> {
        Self::non_empty(self.sound_pack.as_deref())
            .or_else(|| Self::non_empty(self.primary_pack.as_deref()))
    }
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

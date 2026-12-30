//! Local asset selection and layout inheritance.
use serde::{Deserialize, Serialize};

use std::{collections::BTreeMap, sync::Arc};

/// Shared by snapshots. Only the pack reader interprets the versioned values.
type ThemeOverrides = Arc<BTreeMap<String, BTreeMap<u16, serde_json::Value>>>;

// Enumerate each specific slot once for persistence, resolution and inventory.
macro_rules! pack_slots {
    ($($slot:ident => $effective:ident),+ $(,)?) => {
        #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct PackSlotsPrefs {
            pub primary_pack: Option<String>,
            $(pub $slot: Option<String>,)+
            #[serde(skip_serializing_if="BTreeMap::is_empty",deserialize_with="super::read_or_default")]
            pub theme_overrides: ThemeOverrides,
            #[serde(skip_serializing_if="Option::is_none",deserialize_with="super::read_or_default")]
            pub desktop_sources: Option<Arc<[Option<String>; 4]>>,
        }

        impl PackSlotsPrefs {
            pub(super) fn ids(&self) -> impl Iterator<Item=&str> {
                [&self.primary_pack, $(&self.$slot,)+].into_iter()
                    .chain(self.desktop_sources.iter().flat_map(|parts| parts.iter()))
                    .filter_map(|id| id.as_deref()).map(str::trim).filter(|s| !s.is_empty())
            }
            $(pub fn $effective(&self) -> Option<&str> {
                self.resolve(&self.$slot)
            })+
        }
    };
}

pack_slots! {
    desktop_pack => effective_desktop_pack,
    bigpicture_pack => effective_bigpicture_pack,
    icon_pack => effective_icon_pack,
    glyph_pack => effective_glyph_pack,
    sound_pack => effective_sound_pack,
}

impl PackSlotsPrefs {
    /// A reserved settings value outside the pack ID grammar. Older clients
    /// already fall back to bundled assets for an unresolved explicit ID.
    pub const BUILTIN: &'static str = "@irori";

    fn resolve<'a>(&'a self, slot: &'a Option<String>) -> Option<&'a str> {
        let mut ids = slot.iter().chain(&self.primary_pack).map(|s| s.trim());
        ids.find(|id| !id.is_empty())
            .filter(|id| *id != Self::BUILTIN)
    }

    pub fn is_empty(&self) -> bool {
        self.ids().next().is_none()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

// Keep legacy follow defaults and explicit structural opt-ins separate.
// The lists determine both the public fields and the FOLLOW preset.
macro_rules! layout_preferences {
    (appearance: [$($style:ident),+], opt_in: [$($opt:ident),+]) => {
        /// Existing profiles keep local values until a field follows the pack.
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct PackLayoutPrefs {
            $(pub $style: bool,)+
            $(pub $opt: bool,)+
        }
        impl PackLayoutPrefs {
            pub const FOLLOW: Self = Self { $($style: true,)+ $($opt: false,)+ };
        }
    };
}
layout_preferences! {
    appearance: [sidebar, density, radius, lift, wallpaper, hero, tv_background, font, typography, surfaces],
    opt_in: [game_page, home_regions, overlay_style, transitions]
}

impl PackLayoutPrefs {
    pub fn use_local(&mut self, path: &str) {
        match path {
            "iroriUi.fontFamily" => self.font = false,
            "iroriUi.fontSize" => self.typography = false,
            "iroriUi.density" => self.density = false,
            "iroriUi.coverHover" => self.lift = false,
            "iroriUi.coverCorners" => self.radius = false,
            "iroriUi.heroBannerStrength" => self.hero = false,
            p if p.starts_with("iroriUi.libraryBackground") => self.wallpaper = false,
            _ => {}
        }
    }
}

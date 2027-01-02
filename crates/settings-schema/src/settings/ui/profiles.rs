//! Local visual presets reference installed IDs. They never carry accounts,
//! media, permissions, host paths, or accessibility and input preferences.
use super::*;

pub const MAX_THEME_PROFILES: usize = 12;

// Define the persisted fields once so capture and restore cannot drift.
macro_rules! theme_profile {
    ($( $(#[$attr:meta])* $field:ident : $ty:ty => $pref:ident ),+ $(,)?) => {
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct ThemeProfile {
            pub name: String,
            $($(#[$attr])* pub $field: $ty,)+
        }
        impl ThemeProfile {
            pub fn capture(name: String, ui: &UiPrefs) -> Self {
                Self { name, $($field: Clone::clone(&ui.$pref),)+ }
            }
            pub fn restore(&self, ui: &mut UiPrefs) {
                $(ui.$pref.clone_from(&self.$field);)+
            }
        }
    }
}

theme_profile! {
    slots: PackSlotsPrefs => pack_slots,
    layout: PackLayoutPrefs => pack_layout,
    #[serde(default, skip_serializing_if = "SceneChoices::is_empty")]
    scenes: SceneChoices => scenes,
    theme: ThemePreference => theme,
    theme_name: String => theme_name,
    accent: String => accent_color,
    density: Density => density,
    corners: CoverCorners => cover_corners,
    hover: CoverHover => cover_hover,
    fit: CoverFit => cover_fit,
    shape: CoverShape => cover_shape,
    screen_layout: String => big_picture_layout,
    screen_theme: String => big_picture_theme,
    screen_accent: String => big_picture_accent,
    screen_shelves: Option<Vec<String>> => big_picture_shelves,
}

impl ThemeProfile {
    pub fn valid_name(name: &str) -> bool {
        !name.trim().is_empty() && name.chars().count() <= 40 && !name.chars().any(char::is_control)
    }

    pub fn referenced_packs(&self) -> impl Iterator<Item = &str> {
        self.slots.ids().filter(|id| *id != PackSlotsPrefs::BUILTIN)
    }
}

// Ignore an incompatible or damaged preset without resetting unrelated settings.
pub(super) fn read_profiles<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<ThemeProfile>, D::Error> {
    let mut out: Vec<ThemeProfile> = Vec::new();
    if let serde_json::Value::Array(values) = serde_json::Value::deserialize(d)? {
        for value in values.into_iter().take(MAX_THEME_PROFILES) {
            if let Ok(p) = serde_json::from_value::<ThemeProfile>(value)
                && ThemeProfile::valid_name(&p.name)
                && !out.iter().any(|old| old.name.eq_ignore_ascii_case(&p.name))
            {
                out.push(p);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;

/// Activating a preset and following future edits are separate decisions.
/// Missing policies leave older profiles as independent snapshots.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProfilePolicy {
    pub active: Option<String>,
    pub autosave: bool,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub routes: std::collections::BTreeMap<String, String>,
}

impl ProfilePolicy {
    pub fn is_empty(&self) -> bool {
        self.active.is_none() && self.routes.is_empty()
    }
}

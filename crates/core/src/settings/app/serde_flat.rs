//! Non-flattening `Serialize` / `Deserialize` helpers for [`super::AppSettings`].
//!
//! `AppSettings` stores `game: GameSettings` merged into the top-level JSON
//! object to preserve Heroic's `config.json` layout. Using `#[serde(flatten)]`
//! forces serde to buffer into `serde::__private::de::Content` and re-monomorphize
//! `GameSettings` and every nested prefs struct on `FlatMapDeserializer` /
//! `ContentDeserializer`. Serializing and deserializing `GameSettings` and
//! `AppSettingsOwn` directly through `serde_json::from_slice` / `to_vec` keeps
//! the exact flat JSON wire format with a single `serde_json` deserializer path.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Serialize `game` and `own` as one merged JSON object without
/// `#[serde(flatten)]` or `serde_json::value::Serializer` monomorphizations.
pub(super) fn serialize_merged<G, O, S>(game: &G, own: &O, serializer: S) -> Result<S::Ok, S::Error>
where
    G: Serialize,
    O: Serialize,
    S: Serializer,
{
    let game_bytes = serde_json::to_vec(game).map_err(serde::ser::Error::custom)?;
    let own_bytes = serde_json::to_vec(own).map_err(serde::ser::Error::custom)?;
    let mut merged: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&game_bytes).map_err(serde::ser::Error::custom)?;
    let own_map: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&own_bytes).map_err(serde::ser::Error::custom)?;
    merged.extend(own_map);
    merged.serialize(serializer)
}

/// Deserialize a flat JSON object into `(G, O)` via `serde_json::from_slice`
/// so both halves share the single `SliceRead` deserializer path and ignore
/// each other's (and any unknown future) keys.
pub(super) fn deserialize_merged<'de, G, O, D>(deserializer: D) -> Result<(G, O), D::Error>
where
    G: DeserializeOwned,
    O: DeserializeOwned,
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    if !value.is_object() {
        return Err(serde::de::Error::custom(
            "expected a JSON object for AppSettings",
        ));
    }
    let bytes = serde_json::to_vec(&value).map_err(serde::de::Error::custom)?;
    let game: G = serde_json::from_slice(&bytes).map_err(serde::de::Error::custom)?;
    let own: O = serde_json::from_slice(&bytes).map_err(serde::de::Error::custom)?;
    Ok((game, own))
}

macro_rules! define_app_settings {
    (
        $(
            $(#[doc = $doc:expr])*
            $(#[serde($($serde_attr:tt)*)])*
            pub $field:ident : $ty:ty,
        )*
    ) => {
        /// Application-wide settings. Heroic stores these next to the default game
        /// settings in one object; `game` is merged into the top-level JSON object
        /// via custom `Serialize`/`Deserialize` impls to keep that shape without
        /// `#[serde(flatten)]` codegen bloat.
        #[derive(Debug, Clone, PartialEq)]
        pub struct AppSettings {
            pub game: GameSettings,
            $(
                $(#[doc = $doc])*
                pub $field: $ty,
            )*
        }

        #[derive(Serialize, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        struct AppSettingsOwn {
            $(
                $(#[serde($($serde_attr)*)])*
                $field: $ty,
            )*
        }

        impl Default for AppSettingsOwn {
            fn default() -> Self {
                let d = AppSettings::default();
                Self {
                    $($field: d.$field,)*
                }
            }
        }

        impl AppSettingsOwn {
            fn from_ref(app: &AppSettings) -> Self {
                Self {
                    $($field: app.$field.clone(),)*
                }
            }

            fn into_app_settings(self, game: GameSettings) -> AppSettings {
                AppSettings {
                    game,
                    $($field: self.$field,)*
                }
            }
        }

        impl Serialize for AppSettings {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serde_flat::serialize_merged(
                    &self.game,
                    &AppSettingsOwn::from_ref(self),
                    serializer,
                )
            }
        }

        impl<'de> Deserialize<'de> for AppSettings {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let (game, own): (GameSettings, AppSettingsOwn) =
                    serde_flat::deserialize_merged(deserializer)?;
                Ok(own.into_app_settings(game))
            }
        }
    };
}

pub(super) use define_app_settings;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::settings::AppSettings;

    #[test]
    fn flat_roundtrip_preserves_heroic_keys_rom_folder_systems_and_ignores_unknowns() {
        let mut rom_folder_systems = BTreeMap::new();
        rom_folder_systems.insert("/roms/ps2".into(), "ps2".into());
        rom_folder_systems.insert("/roms/snes".into(), "snes".into());
        let app = AppSettings {
            default_install_path: "/games/custom".into(),
            rom_folder_systems,
            game: crate::settings::GameSettings {
                show_fps: true,
                auto_install_dxvk: false,
                ..Default::default()
            },
            ..Default::default()
        };

        let json_str = serde_json::to_string(&app).unwrap();
        let mut val: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        let obj = val.as_object_mut().unwrap();
        // Flat Heroic keys from both `AppSettings` and `GameSettings` live at top level.
        assert_eq!(obj.get("defaultInstallPath").unwrap(), "/games/custom");
        assert_eq!(obj.get("showFps").unwrap(), true);
        assert_eq!(obj.get("autoInstallDxvk").unwrap(), false);
        assert!(!obj.contains_key("game"));
        // PR #631 rom_folder_systems key preserved verbatim.
        assert_eq!(
            obj.get("iroriRomFolderSystems").unwrap()["/roms/ps2"],
            "ps2"
        );

        // Unknown keys from newer versions or Heroic must be ignored cleanly.
        obj.insert(
            "futureUnknownKey".into(),
            serde_json::json!({"nested": 123}),
        );
        let back: AppSettings = serde_json::from_value(val).unwrap();
        assert_eq!(back, app);

        // Empty `rom_folder_systems` is omitted when serializing (`skip_serializing_if`).
        let empty = AppSettings {
            rom_folder_systems: BTreeMap::new(),
            ..Default::default()
        };
        let empty_val = serde_json::to_value(&empty).unwrap();
        assert!(empty_val.get("iroriRomFolderSystems").is_none());
    }

    #[test]
    fn rejects_non_object_json() {
        assert!(serde_json::from_str::<AppSettings>("42").is_err());
        assert!(serde_json::from_str::<AppSettings>("[]").is_err());
        assert!(serde_json::from_str::<AppSettings>("null").is_err());
    }
}

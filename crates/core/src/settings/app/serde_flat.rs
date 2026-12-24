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
#[path = "serde_flat_tests.rs"]
mod tests;

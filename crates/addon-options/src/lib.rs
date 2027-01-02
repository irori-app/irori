//! Typed data only. Targets are closed, localizable and never paths, calls,
//! permissions or secret inputs. All readers validate before using a schema.
#![forbid(unsafe_code)]

// Shared wire declaration only. Options cannot change requested or granted access.
mod data_spec;
pub use data_spec::{
    DataScope, DataValueType, MAX_DATA_ENTRY_BYTES, MAX_DECLARED_DATA_KEYS, MAX_GAME_LIST_LEN,
    PublishedDataKeySpec, validate_data_specs,
};
mod extension_schema;
pub use extension_schema::{
    ExtensionControl, ExtensionSettingField, ExtensionSettingsSchema, MAX_EXTENSION_FIELDS,
    MAX_TEXT_SETTING_CHARS, MAX_TRANSLATION_KEYS, MAX_TRANSLATION_LOCALES,
};
mod permissions;
pub use permissions::{
    AuthPermissions, BackgroundPermissions, ExtensionPermissions, FileAccess, FileGrantTarget,
    FilePickKind, FilePickPermission, FilesPermissions, ImagesPermissions, LaunchPermissions,
    LibraryReadScope, LibraryWriteScope, MAX_BACKGROUND_PLAYING_SECS, MAX_NETWORK_RATE_PER_SEC,
    MIN_BACKGROUND_EVERY_SECS, MIN_BACKGROUND_PLAYING_SECS, NetworkPermissions,
    PeerExtensionsPermissions, TlsPolicy, UiPermissions,
};
mod store;
pub use store::{Selection, Store};

use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const HOME_PRESETS: [&str; 8] = [
    "cinema", "shelves", "wall", "compact", "showcase", "dock", "crossbar", "tiles",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Pack,
    Extension,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Target {
    #[serde(rename = "seed.accent")]
    Accent,
    #[serde(rename = "desktop.card.density")]
    Density,
    #[serde(rename = "desktop.card.hover_lift")]
    Lift,
    #[serde(rename = "desktop.card.radius")]
    Radius,
    #[serde(rename = "desktop.sidebar.style")]
    Sidebar,
    #[serde(rename = "desktop.geometry.typography_scale")]
    Typography,
    #[serde(rename = "desktop.glass.opacity")]
    Opacity,
    #[serde(rename = "desktop.geometry.border_width")]
    Border,
    #[serde(rename = "bigpicture.layout_preset")]
    Home,
    #[serde(rename = "bigpicture.auto_accent")]
    GameAccent,
    #[serde(rename = "setting")]
    Setting,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Label {
    Text(String),
    Translated(BTreeMap<String, String>),
}

impl Label {
    pub fn resolve(&self, locale: &str) -> &str {
        match self {
            Self::Text(value) => value,
            Self::Translated(map) => {
                let normalized = if locale.contains('-') {
                    std::borrow::Cow::Owned(locale.replace('-', "_"))
                } else {
                    std::borrow::Cow::Borrowed(locale)
                };
                map.get(normalized.as_ref())
                    .or_else(|| {
                        normalized
                            .split_once('_')
                            .and_then(|(lang, _)| map.get(lang))
                    })
                    .or_else(|| map.get("en"))
                    .map(String::as_str)
                    .unwrap_or_default()
            }
        }
    }
    pub(crate) fn valid(&self) -> bool {
        let valid = |s: &str| {
            !s.trim().is_empty()
                && s.chars().count() <= 80
                && !s.chars().any(|c| {
                    c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                })
        };
        match self {
            Self::Text(s) => valid(s),
            Self::Translated(map) => {
                map.contains_key("en")
                    && map.len() <= 32
                    && map.iter().all(|(k, v)| {
                        k.len() <= 24
                            && !k.is_empty()
                            && k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                            && valid(v)
                    })
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: String,
    pub label: Label,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    Toggle {
        default: bool,
    },
    Select {
        default: String,
        choices: Vec<Choice>,
    },
    Color {
        default: String,
    },
    Number {
        default: i32,
        min: i32,
        max: i32,
        step: i32,
    },
}

/// Validate an ASCII identifier shared across addon options, card recipes, and scenes.
pub fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && !matches!(s, "__proto__" | "constructor" | "prototype")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

impl Control {
    pub fn initial(&self) -> Value {
        match self {
            Self::Toggle { default } => Value::Bool(*default),
            Self::Select { default, .. } | Self::Color { default } => {
                Value::String(default.clone())
            }
            Self::Number { default, .. } => Value::from(*default),
        }
    }
    pub fn accepts(&self, v: &Value) -> bool {
        match self {
            Self::Toggle { .. } => v.is_boolean(),
            Self::Select { choices, .. } => choices.iter().any(|c| v.as_str() == Some(&c.value)),
            Self::Color { .. } => v.as_str().is_some_and(|s| {
                s.len() == 7
                    && s.strip_prefix('#')
                        .is_some_and(|h| h.bytes().all(|c| c.is_ascii_hexdigit()))
            }),
            Self::Number { min, max, step, .. } => {
                *step > 0
                    && v.as_i64().is_some_and(|n| {
                        let (min, max, step) = (i64::from(*min), i64::from(*max), i64::from(*step));
                        (min..=max).contains(&n) && (n - min) % step == 0
                    })
            }
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Toggle { .. } => "toggle",
            Self::Select { .. } => "select",
            Self::Color { .. } => "color",
            Self::Number { .. } => "number",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub id: String,
    pub label: Label,
    pub target: Target,
    pub control: Control,
}

impl Field {
    fn validate(&self, owner: Owner) -> Result<()> {
        ensure!(
            identifier(&self.id),
            "id: use 1 to 48 ASCII letters, digits, hyphens or underscores"
        );
        ensure!(
            self.label.valid(),
            "label: supply a short label with an English fallback"
        );
        ensure!(
            (owner == Owner::Extension) == (self.target == Target::Setting),
            "target: themes use visual destinations and extensions use setting"
        );
        match &self.control {
            Control::Number { min, max, step, .. } => {
                ensure!(
                    *min >= -10000
                        && *max <= 10000
                        && min < max
                        && *step > 0
                        && (max - min) % step == 0
                        && (max - min) / step <= 200,
                    "number: use an increasing range within -10000 to 10000 with 1 to 200 equal steps"
                );
                match self.target {
                    Target::Lift => ensure!(*min >= 0 && *max <= 6, "hover_lift: use 0 to 6"),
                    Target::Radius => ensure!(*min >= 0 && *max <= 24, "radius: use 0 to 24"),
                    Target::Typography => ensure!(
                        *min >= 80 && *max <= 140,
                        "type scale: use 80 to 140 percent"
                    ),
                    Target::Opacity => {
                        ensure!(*min >= 30 && *max <= 100, "glass: use 30 to 100 percent")
                    }
                    Target::Border => ensure!(
                        *min >= 50 && *max <= 400,
                        "border: use 50 to 400 hundredths"
                    ),
                    Target::Setting => (),
                    _ => bail!("target does not accept numbers"),
                }
            }
            Control::Toggle { .. } => ensure!(
                matches!(self.target, Target::Setting | Target::GameAccent),
                "target does not accept a toggle"
            ),
            Control::Color { .. } => ensure!(
                matches!(self.target, Target::Setting | Target::Accent),
                "target does not accept a color"
            ),
            Control::Select { choices, .. } => {
                ensure!(
                    (2..=24).contains(&choices.len()),
                    "choices: supply 2 to 24 items"
                );
                let mut seen = BTreeSet::new();
                for choice in choices {
                    let v = choice.value.as_str();
                    ensure!(
                        identifier(v) && choice.label.valid() && seen.insert(v),
                        "choices: each item needs a unique value and label"
                    );
                    ensure!(
                        match self.target {
                            Target::Sidebar => matches!(v, "compact" | "standard" | "wide"),
                            Target::Density => matches!(v, "compact" | "comfortable" | "spacious"),
                            Target::Home => HOME_PRESETS.contains(&v),
                            Target::Setting => true,
                            _ => false,
                        },
                        "choices: unsupported value {v:?} for target"
                    );
                }
            }
        }
        ensure!(
            self.control.accepts(&self.control.initial()),
            "default: use a value accepted by the control"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schema {
    pub version: u16,
    pub fields: Vec<Field>,
}

impl Schema {
    pub fn validate(&self, owner: Owner) -> Result<()> {
        ensure!(self.version > 0, "options.version: use a positive integer");
        ensure!(
            (1..=24).contains(&self.fields.len()),
            "options.fields: declare 1 to 24 controls"
        );
        let mut ids = BTreeSet::new();
        let mut targets = BTreeSet::new();
        for (i, f) in self.fields.iter().enumerate() {
            f.validate(owner)
                .with_context(|| format!("options.fields[{i}]"))?;
            ensure!(ids.insert(&f.id), "options.fields[{i}].id: duplicate field");
            ensure!(
                f.target == Target::Setting || targets.insert(f.target),
                "options.fields[{i}].target: already controlled"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

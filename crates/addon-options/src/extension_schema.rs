//! Expanded declarative settings schema for extensions (`text`, `secret`,
//! `multiselect`, `local_origin`, `url`, `folder`, `file`, `button`, `status`,
//! plus per-locale `translations`).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Choice, Label, identifier};

pub const MAX_EXTENSION_FIELDS: usize = 48;
pub const MAX_TEXT_SETTING_CHARS: usize = 2_048;
pub const MAX_TRANSLATION_LOCALES: usize = 16;
pub const MAX_TRANSLATION_KEYS: usize = 400;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExtensionControl {
    Toggle {
        default: bool,
    },
    Select {
        default: String,
        choices: Vec<Choice>,
    },
    Multiselect {
        #[serde(default)]
        default: Vec<String>,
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
    Text {
        #[serde(default)]
        default: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_len: Option<usize>,
    },
    Secret {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
    },
    LocalOrigin {
        #[serde(default)]
        default: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
    },
    Url {
        #[serde(default)]
        default: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
    },
    Folder {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pick_id: Option<String>,
    },
    File {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pick_id: Option<String>,
    },
    Button {
        action_id: String,
    },
    Status {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data_key: Option<String>,
    },
}

impl ExtensionControl {
    pub fn is_secret(&self) -> bool {
        matches!(self, Self::Secret { .. })
    }
    pub fn is_value_bearing(&self) -> bool {
        !matches!(
            self,
            Self::Secret { .. } | Self::Button { .. } | Self::Status { .. }
        )
    }

    pub fn initial(&self) -> Value {
        match self {
            Self::Toggle { default } => Value::Bool(*default),
            Self::Select { default, .. }
            | Self::Color { default }
            | Self::Text { default, .. }
            | Self::LocalOrigin { default, .. }
            | Self::Url { default, .. } => Value::String(default.clone()),
            Self::Multiselect { default, .. } => {
                Value::Array(default.iter().cloned().map(Value::String).collect())
            }
            Self::Number { default, .. } => Value::from(*default),
            _ => Value::Null,
        }
    }

    pub fn accepts(&self, value: &Value) -> bool {
        match self {
            Self::Toggle { .. } => value.is_boolean(),
            Self::Select { choices, .. } => {
                choices.iter().any(|c| value.as_str() == Some(&c.value))
            }
            Self::Multiselect { choices, .. } => value.as_array().is_some_and(|arr| {
                let mut seen = BTreeSet::new();
                arr.iter().all(|v| {
                    v.as_str()
                        .is_some_and(|s| seen.insert(s) && choices.iter().any(|c| c.value == s))
                })
            }),
            Self::Color { .. } => value.as_str().is_some_and(|s| {
                s.len() == 7
                    && s.strip_prefix('#')
                        .is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            }),
            Self::Number { min, max, step, .. } => {
                *step > 0
                    && value.as_i64().is_some_and(|n| {
                        let (lo, hi, st) = (i64::from(*min), i64::from(*max), i64::from(*step));
                        (lo..=hi).contains(&n) && (n - lo) % st == 0
                    })
            }
            Self::Text { max_len, .. } => {
                let cap = max_len
                    .unwrap_or(MAX_TEXT_SETTING_CHARS)
                    .min(MAX_TEXT_SETTING_CHARS);
                value.as_str().is_some_and(|s| {
                    s.chars().count() <= cap && !s.chars().any(|c| c.is_control() && c != '\n')
                })
            }
            Self::LocalOrigin { .. } | Self::Url { .. } => value.as_str().is_some_and(|s| {
                s.is_empty()
                    || (s.len() <= 512
                        && (s.starts_with("http://") || s.starts_with("https://"))
                        && !s.chars().any(|c| c.is_control() || c.is_whitespace()))
            }),
            Self::Folder { .. } | Self::File { .. } => {
                value.is_null()
                    || value
                        .as_str()
                        .is_some_and(|s| s.len() <= 128 && (s.is_empty() || identifier(s)))
            }
            Self::Secret { .. } | Self::Button { .. } | Self::Status { .. } => value.is_null(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionSettingField {
    pub id: String,
    pub label: Label,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Label>,
    pub control: ExtensionControl,
}

impl ExtensionSettingField {
    pub fn validate(&self) -> Result<()> {
        ensure!(identifier(&self.id), "invalid field id");
        ensure!(self.label.valid(), "invalid label");
        ensure!(
            self.description.as_ref().is_none_or(Label::valid),
            "invalid description"
        );
        match &self.control {
            ExtensionControl::Number { min, max, step, .. } => ensure!(
                *min >= -100_000
                    && *max <= 100_000
                    && min < max
                    && *step > 0
                    && (max - min) % step == 0,
                "invalid number range"
            ),
            ExtensionControl::Select { choices, .. }
            | ExtensionControl::Multiselect { choices, .. } => {
                ensure!((1..=48).contains(&choices.len()), "choices: 1..=48 items");
                let mut seen = BTreeSet::new();
                for c in choices {
                    ensure!(
                        identifier(&c.value) && c.label.valid() && seen.insert(&c.value),
                        "invalid choice"
                    );
                }
            }
            ExtensionControl::Button { action_id } => {
                ensure!(identifier(action_id), "invalid action_id")
            }
            ExtensionControl::Status { data_key: Some(k) }
            | ExtensionControl::Folder { pick_id: Some(k) }
            | ExtensionControl::File { pick_id: Some(k) } => {
                ensure!(identifier(k), "invalid identifier")
            }
            _ => {}
        }
        ensure!(
            self.control.accepts(&self.control.initial()),
            "invalid default"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionSettingsSchema {
    pub version: u16,
    #[serde(default)]
    pub fields: Vec<ExtensionSettingField>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, BTreeMap<String, String>>,
}

impl ExtensionSettingsSchema {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version > 0 && self.fields.len() <= MAX_EXTENSION_FIELDS,
            "invalid schema version/size"
        );
        let mut ids = BTreeSet::new();
        for (i, f) in self.fields.iter().enumerate() {
            f.validate()
                .with_context(|| format!("settings_schema.fields[{i}]"))?;
            ensure!(ids.insert(&f.id), "duplicate field '{}'", f.id);
        }
        ensure!(
            self.translations.len() <= MAX_TRANSLATION_LOCALES,
            "too many locales"
        );
        for (loc, entries) in &self.translations {
            ensure!(
                (1..=24).contains(&loc.len())
                    && loc
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
                "invalid locale '{loc}'"
            );
            ensure!(
                entries.len() <= MAX_TRANSLATION_KEYS,
                "too many translation keys"
            );
            for (k, v) in entries {
                ensure!(
                    (1..=96).contains(&k.len()) && !k.chars().any(char::is_control),
                    "invalid key '{k}'"
                );
                ensure!(
                    v.chars().count() <= 512 && !has_forbidden_chars(v),
                    "invalid translation '{k}'"
                );
            }
        }
        Ok(())
    }

    pub fn field(&self, id: &str) -> Option<&ExtensionSettingField> {
        self.fields.iter().find(|f| f.id == id)
    }

    pub fn translate<'a>(&'a self, locale: &str, key: &str) -> Option<&'a str> {
        let norm = locale.replace('_', "-");
        let alt = locale.replace('-', "_");
        let base = norm.split('-').next().unwrap_or(&norm);
        [locale, norm.as_str(), alt.as_str(), base, "en"]
            .into_iter()
            .find_map(|loc| self.translations.get(loc).and_then(|m| m.get(key)))
            .map(String::as_str)
    }
}

fn has_forbidden_chars(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    })
}

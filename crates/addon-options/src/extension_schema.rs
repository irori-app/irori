//! Expanded declarative settings schema for extensions (`text`, `secret`,
//! `multiselect`, `local_origin`, `url`, `folder`, `file`, `button`, `status`,
//! plus per-locale `translations`).
//!
//! Secret fields are never persisted in plaintext options files; they are
//! routed exclusively through `irori-secrets`.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Choice, Label, identifier};

pub const MAX_EXTENSION_FIELDS: usize = 48;
pub const MAX_TEXT_SETTING_CHARS: usize = 2_048;
pub const MAX_TRANSLATION_LOCALES: usize = 16;
pub const MAX_TRANSLATION_KEYS: usize = 400;

/// Rich control types supported by extension settings schemas.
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
    /// Stored exclusively in `irori-secrets`; never returned by `settings.all`.
    Secret {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
    },
    /// User-entered LAN / loopback / Tailscale origin for `host.http.local`.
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
            Self::Secret { .. }
            | Self::Folder { .. }
            | Self::File { .. }
            | Self::Button { .. }
            | Self::Status { .. } => Value::Null,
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
                arr.iter().all(|item| {
                    item.as_str()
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
                        let (min, max, step) = (i64::from(*min), i64::from(*max), i64::from(*step));
                        (min..=max).contains(&n) && (n - min) % step == 0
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
        ensure!(
            identifier(&self.id),
            "id: use 1 to 48 ASCII letters, digits, hyphens or underscores"
        );
        ensure!(
            self.label.valid(),
            "label: supply a short label with an English fallback"
        );
        if let Some(desc) = &self.description {
            ensure!(desc.valid(), "description: invalid label");
        }
        match &self.control {
            ExtensionControl::Number { min, max, step, .. } => {
                ensure!(
                    *min >= -100_000
                        && *max <= 100_000
                        && min < max
                        && *step > 0
                        && (max - min) % step == 0,
                    "number: invalid min/max/step range"
                );
            }
            ExtensionControl::Select { choices, .. }
            | ExtensionControl::Multiselect { choices, .. } => {
                ensure!(
                    (1..=48).contains(&choices.len()),
                    "choices: supply 1 to 48 items"
                );
                let mut seen = BTreeSet::new();
                for c in choices {
                    ensure!(
                        identifier(&c.value) && c.label.valid() && seen.insert(&c.value),
                        "choices: unique identifier and valid label required"
                    );
                }
            }
            ExtensionControl::Button { action_id } => {
                ensure!(
                    identifier(action_id),
                    "button action_id must be an ASCII identifier"
                );
            }
            ExtensionControl::Status {
                data_key: Some(key),
            } => {
                ensure!(
                    identifier(key),
                    "status data_key must be an ASCII identifier"
                );
            }
            ExtensionControl::Folder { pick_id: Some(pid) }
            | ExtensionControl::File { pick_id: Some(pid) } => {
                ensure!(identifier(pid), "pick_id must be an ASCII identifier");
            }
            _ => {}
        }
        ensure!(
            self.control.accepts(&self.control.initial()),
            "default: use a value accepted by the control"
        );
        Ok(())
    }
}

/// Extension settings schema supporting rich controls and optional per-locale translations.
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
        ensure!(self.version > 0, "settings_schema.version must be positive");
        ensure!(
            self.fields.len() <= MAX_EXTENSION_FIELDS,
            "settings_schema.fields: at most {MAX_EXTENSION_FIELDS} fields"
        );
        let mut ids = BTreeSet::new();
        for (i, field) in self.fields.iter().enumerate() {
            field
                .validate()
                .with_context(|| format!("settings_schema.fields[{i}]"))?;
            ensure!(
                ids.insert(&field.id),
                "settings_schema.fields[{i}].id: duplicate field"
            );
        }
        ensure!(
            self.translations.len() <= MAX_TRANSLATION_LOCALES,
            "translations: at most {MAX_TRANSLATION_LOCALES} locales"
        );
        for (locale, entries) in &self.translations {
            ensure!(
                !locale.is_empty()
                    && locale.len() <= 24
                    && locale
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
                "invalid translation locale '{locale}'"
            );
            ensure!(
                entries.len() <= MAX_TRANSLATION_KEYS,
                "translations[{locale}]: at most {MAX_TRANSLATION_KEYS} keys"
            );
            for (k, v) in entries {
                ensure!(
                    !k.is_empty() && k.len() <= 96 && !k.chars().any(char::is_control),
                    "invalid translation key '{k}'"
                );
                ensure!(
                    v.chars().count() <= 512 && !has_forbidden_text_chars(v),
                    "invalid translation value for '{k}'"
                );
            }
        }
        Ok(())
    }

    pub fn field(&self, id: &str) -> Option<&ExtensionSettingField> {
        self.fields.iter().find(|f| f.id == id)
    }

    /// Resolve a translation key with exact-locale then base-language fallback.
    pub fn translate<'a>(&'a self, locale: &str, key: &str) -> Option<&'a str> {
        let norm = locale.replace('_', "-");
        let base = norm.split('-').next().unwrap_or(&norm);
        self.translations
            .get(locale)
            .and_then(|m| m.get(key))
            .or_else(|| self.translations.get(&norm).and_then(|m| m.get(key)))
            .or_else(|| {
                self.translations
                    .get(&locale.replace('-', "_"))
                    .and_then(|m| m.get(key))
            })
            .or_else(|| self.translations.get(base).and_then(|m| m.get(key)))
            .or_else(|| self.translations.get("en").and_then(|m| m.get(key)))
            .map(String::as_str)
    }
}

fn has_forbidden_text_chars(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '\u{200b}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{feff}'
            )
    })
}

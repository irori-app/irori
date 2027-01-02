//! Declarative published data key schema shared by extension manifests and
//! `PublishedDataStore`.

use std::collections::BTreeSet;

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::identifier;

pub const MAX_DECLARED_DATA_KEYS: usize = 64;
pub const MAX_DATA_ENTRY_BYTES: usize = 64 * 1024;
pub const MAX_GAME_LIST_LEN: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataScope {
    Global,
    Game,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataValueType {
    Bool,
    Number,
    String,
    Enum,
    Color,
    Status,
    List,
}

/// Declarative key specification in extension manifest `data`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishedDataKeySpec {
    pub key: String,
    pub scope: DataScope,
    #[serde(rename = "type")]
    pub value_type: DataValueType,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expose: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sync: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enum_values: Vec<String>,
}

impl PublishedDataKeySpec {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            identifier(&self.key),
            "data key '{}' must be a 1..=48 ASCII identifier",
            self.key
        );
        if self.value_type == DataValueType::Enum {
            ensure!(
                (1..=64).contains(&self.enum_values.len())
                    && self
                        .enum_values
                        .iter()
                        .all(|v| !v.trim().is_empty() && v.len() <= 64),
                "enum data key '{}' requires 1..=64 non-empty enum_values",
                self.key
            );
        }
        Ok(())
    }

    pub fn validate_value(&self, value: &Value) -> Result<()> {
        if value.is_null() {
            return Ok(());
        }
        let encoded = serde_json::to_vec(value).context("serialize data value")?;
        ensure!(
            encoded.len() <= MAX_DATA_ENTRY_BYTES,
            "data value for '{}' exceeds {MAX_DATA_ENTRY_BYTES} bytes",
            self.key
        );
        match self.value_type {
            DataValueType::Bool => ensure!(value.is_boolean(), "expected boolean"),
            DataValueType::Number => ensure!(
                value.as_f64().is_some_and(f64::is_finite),
                "expected finite number"
            ),
            DataValueType::String | DataValueType::Status => {
                ensure!(
                    value
                        .as_str()
                        .is_some_and(|s| !s.chars().any(char::is_control)),
                    "expected control-free string"
                );
            }
            DataValueType::Enum => {
                ensure!(
                    value
                        .as_str()
                        .is_some_and(|s| self.enum_values.iter().any(|e| e == s)),
                    "value not in declared enum_values"
                );
            }
            DataValueType::Color => {
                ensure!(
                    value.as_str().is_some_and(|s| {
                        s.len() == 7
                            && s.strip_prefix('#')
                                .is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
                    }),
                    "expected #rrggbb hex color"
                );
            }
            DataValueType::List => {
                ensure!(
                    value
                        .as_array()
                        .is_some_and(|arr| arr.len() <= MAX_GAME_LIST_LEN),
                    "expected array with at most {MAX_GAME_LIST_LEN} items"
                );
            }
        }
        Ok(())
    }
}

pub fn validate_data_specs(specs: &[PublishedDataKeySpec]) -> Result<()> {
    ensure!(
        specs.len() <= MAX_DECLARED_DATA_KEYS,
        "at most {MAX_DECLARED_DATA_KEYS} declared data keys per extension"
    );
    let mut seen = BTreeSet::new();
    for spec in specs {
        spec.validate()?;
        ensure!(seen.insert(&spec.key), "duplicate data key '{}'", spec.key);
    }
    Ok(())
}

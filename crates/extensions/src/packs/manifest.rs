//! `manifest_version: 1` parser and validator for unified declarative packs.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::archive::MAX_MANIFEST_BYTES;

/// Supported pack manifest schema version.
pub const SUPPORTED_PACK_MANIFEST_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackTarget {
    Desktop,
    Bigpicture,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopLayoutConfig {
    #[serde(default)]
    pub sidebar_style: Option<String>,
    #[serde(default)]
    pub card_density: Option<String>,
    #[serde(default)]
    pub hero_backdrop: Option<String>,
    #[serde(default)]
    pub corner_radius_scale: Option<f32>,
    #[serde(default)]
    pub typography_scale: Option<f32>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopPackConfig {
    #[serde(default)]
    pub palette: Option<String>,
    #[serde(default)]
    pub layout: Option<DesktopLayoutConfig>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BigPicturePackConfig {
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub layout_preset: Option<String>,
    #[serde(default)]
    pub carousel_density: Option<String>,
    #[serde(default)]
    pub spotlight_height: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PackAssets {
    #[serde(default)]
    pub preview: Option<String>,
    #[serde(default)]
    pub fonts: Vec<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackManifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub targets: Vec<PackTarget>,
    #[serde(default)]
    pub desktop: Option<DesktopPackConfig>,
    #[serde(default)]
    pub bigpicture: Option<BigPicturePackConfig>,
    #[serde(default)]
    pub assets: PackAssets,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Validates a reverse-DNS-style pack ID (`community.midnight-shelf`).
pub fn is_valid_pack_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && !id.starts_with('.')
        && !id.ends_with('.')
        && !id.contains("..")
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
        })
}

impl PackManifest {
    /// Parse and validate `manifest.json` bytes.
    ///
    /// Unknown JSON keys are preserved and logged with a warning for forward
    /// compatibility; unknown `manifest_version` values are rejected cleanly.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            bail!(
                "manifest.json is {} bytes, exceeding the {} byte limit",
                bytes.len(),
                MAX_MANIFEST_BYTES
            );
        }
        let manifest: Self = serde_json::from_slice(bytes).context("parse pack manifest.json")?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<()> {
        if self.manifest_version != SUPPORTED_PACK_MANIFEST_VERSION {
            bail!(
                "unsupported pack manifest_version {} (supported: {SUPPORTED_PACK_MANIFEST_VERSION})",
                self.manifest_version
            );
        }
        if !is_valid_pack_id(&self.id) {
            bail!("invalid pack id `{}`", self.id);
        }
        if self.name.trim().is_empty() {
            bail!("pack manifest requires a non-empty name");
        }
        if self.version.trim().is_empty() {
            bail!("pack manifest requires a non-empty version");
        }
        if self.targets.is_empty() {
            bail!("pack manifest must declare at least one target (desktop or bigpicture)");
        }
        if !self.extra.is_empty() {
            tracing::warn!(
                pack_id = %self.id,
                keys = ?self.extra.keys().collect::<Vec<_>>(),
                "ignoring unknown keys in pack manifest.json"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_v1_manifest_and_ignores_unknown_keys() {
        let json = br#"{
            "manifest_version": 1,
            "id": "community.midnight-shelf",
            "name": "Midnight Shelf",
            "version": "1.0.0",
            "author": "Test",
            "license": "MIT",
            "targets": ["desktop", "bigpicture"],
            "future_field": true
        }"#;
        let m = PackManifest::parse_bytes(json).unwrap();
        assert_eq!(m.id, "community.midnight-shelf");
        assert_eq!(m.targets, vec![PackTarget::Desktop, PackTarget::Bigpicture]);
        assert!(m.extra.contains_key("future_field"));
    }

    #[test]
    fn rejects_unknown_manifest_version_and_path_traversal_id() {
        let bad_ver = br#"{
            "manifest_version": 99,
            "id": "community.midnight",
            "name": "Midnight",
            "version": "1.0.0",
            "targets": ["desktop"]
        }"#;
        assert!(PackManifest::parse_bytes(bad_ver).is_err());

        let bad_id = br#"{
            "manifest_version": 1,
            "id": "../escape",
            "name": "Bad",
            "version": "1.0.0",
            "targets": ["desktop"]
        }"#;
        assert!(PackManifest::parse_bytes(bad_id).is_err());
    }
}

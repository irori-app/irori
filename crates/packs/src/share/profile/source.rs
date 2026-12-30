//! Dependencies are public pack identifiers plus a release. The sender's
//! free-text labels and author metadata are deliberately not wire fields.
use super::*;
use crate::{
    InstalledPack, PackInventory, PackManifest, is_valid_hub_pack_id, share::studio::PackVersion,
};
use irori_addon_options::{Control, Selection};
use serde_json::Value;
use std::sync::Arc;

const LICENSES: [&str; 12] = [
    "CC0-1.0",
    "CC-BY-4.0",
    "CC-BY-SA-4.0",
    "MIT",
    "Apache-2.0",
    "OFL-1.1",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "GPL-3.0-only",
    "GPL-3.0-or-later",
    "MPL-2.0",
    "ISC",
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Source {
    pub id: String,
    version: String,
    license: Option<String>,
    bytes: u64,
    schema: Option<u16>,
    // Field order and choice indices belong to a specific release and schema.
    values: Vec<i32>,
}

fn size(dir: &Path, depth: u8, left: &mut u32) -> Result<u64> {
    ensure!(
        depth <= 16 && std::fs::symlink_metadata(dir)?.is_dir(),
        "unsupported pack directory"
    );
    let mut bytes = 0u64;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        *left = left.checked_sub(1).context("pack file limit")?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let meta = std::fs::symlink_metadata(entry.path())?;
        let n = if meta.is_dir() {
            size(&entry.path(), depth + 1, left)?
        } else {
            ensure!(meta.is_file(), "unsupported pack entry");
            meta.len()
        };
        bytes = bytes.checked_add(n).context("pack size")?;
    }
    Ok(bytes)
}

fn encode(control: &Control, value: Value) -> Result<i32> {
    let v = match control {
        Control::Color { .. } => value.as_str().and_then(rgb).map(|n| n as i32),
        Control::Select { choices, .. } => choices
            .iter()
            .position(|c| value.as_str() == Some(&c.value))
            .map(|n| n as i32),
        Control::Toggle { .. } => value.as_bool().map(i32::from),
        Control::Number { .. } => value.as_i64().and_then(|n| n.try_into().ok()),
    };
    v.context("invalid theme option")
}

fn decode(control: &Control, value: i32) -> Result<Value> {
    Ok(match control {
        Control::Color { .. } => color(Some(u32::try_from(value)?))?.into(),
        Control::Select { choices, .. } => choices
            .get(usize::try_from(value)?)
            .context("invalid choice")?
            .value
            .clone()
            .into(),
        Control::Toggle { .. } => {
            ensure!(matches!(value, 0 | 1), "invalid switch");
            (value == 1).into()
        }
        Control::Number { .. } => value.into(),
    })
}

impl Source {
    pub(super) fn allowed(m: &PackManifest) -> bool {
        is_valid_hub_pack_id(&m.id) && PackVersion::read(&m.version).is_some()
    }

    pub(super) fn capture(
        service: &PacksService,
        pack: &InstalledPack,
        slots: &PackSlotsPrefs,
    ) -> Result<Self> {
        let m = &pack.manifest;
        let mut values = Vec::new();
        if let Some(schema) = m.options.as_ref() {
            let mut selected = service.load_options(m)?;
            selected.overlay(
                &crate::options::profile_values(slots, &m.id, schema),
                schema,
            );
            for f in &schema.fields {
                values.push(encode(&f.control, selected.get(f))?);
            }
        }
        let mut remaining = 4096;
        Ok(Self {
            id: m.id.clone(),
            version: m.version.clone(),
            license: LICENSES
                .contains(&m.license.as_str())
                .then(|| m.license.clone()),
            bytes: size(&pack.dir, 0, &mut remaining)?,
            schema: m.options.as_ref().map(|s| s.version),
            values,
        })
    }

    pub(super) fn resolve(
        &self,
        inventory: &PackInventory,
        slots: &mut PackSlotsPrefs,
    ) -> Result<Item> {
        ensure!(
            is_valid_hub_pack_id(&self.id)
                && PackVersion::read(&self.version).is_some()
                && self.values.len() <= 64
                && self
                    .license
                    .as_deref()
                    .is_none_or(|s| LICENSES.contains(&s)),
            "invalid profile dependency"
        );
        let pack = inventory
            .get(&self.id)
            .map(|p| &p.manifest)
            .filter(|m| m.version == self.version);
        if let Some(m) = pack {
            ensure!(
                m.options.as_ref().map(|s| s.version) == self.schema,
                "mismatched options"
            );
            if let Some(schema) = m.options.as_ref() {
                ensure!(schema.fields.len() == self.values.len(), "missing options");
                let mut selection = Selection::default();
                for (f, n) in schema.fields.iter().zip(&self.values) {
                    selection.set(f, Some(decode(&f.control, *n)?))?;
                }
                Arc::make_mut(&mut slots.theme_overrides)
                    .entry(self.id.clone())
                    .or_default()
                    .insert(schema.version, serde_json::to_value(selection)?);
            } else {
                ensure!(self.values.is_empty(), "unexpected options");
            }
        }
        Ok(Item {
            id: self.id.clone(),
            version: self.version.clone(),
            license: self.license.clone(),
            bytes: self.bytes,
            available: pack.is_some(),
        })
    }
}

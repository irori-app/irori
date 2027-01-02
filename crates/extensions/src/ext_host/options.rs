//! Keep choices out of the grant and package. The callback to the UI happens
//! only after the same installed version and its consent have been rechecked.
use super::{ExtHostManager, ExtensionManifest};
use anyhow::{Context as _, Result, ensure};
use irori_addon_options::{Owner, Schema, Selection, Store};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) fn parse<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Box<Schema>>, D::Error> {
    let schema = Option::<Box<Schema>>::deserialize(d)?;
    if let Some(s) = &schema {
        s.validate(Owner::Extension)
            .map_err(|e| serde::de::Error::custom(format!("{e:#}")))?;
    }
    Ok(schema)
}

impl ExtHostManager {
    fn installed_settings(&self, expected: &ExtensionManifest) -> Result<Store> {
        let consent = self
            .consent_store()
            .context("extension profiles not initialized")?;
        let (actual, _, _) = consent.verify_installed_before_spawn(&expected.id)?;
        ensure!(
            actual == *expected,
            "extension changed, reopen its settings"
        );
        Ok(Store::new(&consent.layout().config_dir, Owner::Extension))
    }

    /// Backend worker only. Requires an installed and consented manifest.
    pub fn load_options(&self, m: &ExtensionManifest) -> Result<Selection> {
        let schema = m.options.as_deref().context("extension has no settings")?;
        self.installed_settings(m)?.load(&m.id, schema)
    }

    /// Saving never activates an extension or edits a permission grant.
    pub fn save_options(
        &self,
        m: &ExtensionManifest,
        edits: &BTreeMap<String, Option<Value>>,
    ) -> Result<()> {
        let schema = m.options.as_deref().context("extension has no settings")?;
        if edits.is_empty() {
            return Ok(());
        }
        self.installed_settings(m)?.change_many(
            &m.id,
            schema,
            edits.iter().map(|(k, v)| (k.as_str(), v.clone())),
        )?;
        self.pool.invalidate_options(&m.id);
        self.queries.invalidate();
        self.options_revision
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(())
    }
}

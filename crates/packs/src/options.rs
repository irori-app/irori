//! Apply validated author choices to an ephemeral copy before the normal
//! desktop and Big Screen preference and accessibility resolution.
use crate::{BpAutoAccent, PackManifest, PackTarget, PacksService};
use anyhow::{Context as _, Result, ensure};
use irori_addon_options::{Owner, Selection, Store, Target};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, atomic::Ordering},
};

pub(super) fn store(config: &Path) -> Arc<Store> {
    Arc::new(Store::new(config, Owner::Pack))
}

pub(crate) fn validate(m: &PackManifest) -> Result<()> {
    let Some(schema) = m.options.as_ref() else {
        return Ok(());
    };
    ensure!(
        m.manifest_version == 2,
        "options: use pack manifest_version 2"
    );
    schema.validate(Owner::Pack)?;
    for field in &schema.fields {
        let present = match field.target {
            Target::Accent => m.seed.is_some(),
            Target::Lift
            | Target::Radius
            | Target::Density
            | Target::Sidebar
            | Target::Typography
            | Target::Opacity
            | Target::Border => m.targets.contains(&PackTarget::Desktop),
            Target::GameAccent | Target::Home => m.targets.contains(&PackTarget::Bigpicture),
            Target::Setting => false,
        };
        ensure!(
            present,
            "options.{}: missing seed or target surface",
            field.id
        );
    }
    Ok(())
}

pub fn apply(m: &mut PackManifest, selection: &Selection) {
    let Some(schema) = m.options.as_ref() else {
        return;
    };
    for field in &schema.fields {
        let value = selection.get(field);
        match field.target {
            Target::Accent => {
                if let (Some(seed), Value::String(color)) = (&mut m.seed, value) {
                    seed.accent = color;
                }
            }
            Target::Home => {
                m.bigpicture.get_or_insert_default().layout_preset =
                    value.as_str().map(str::to_owned)
            }
            Target::GameAccent => {
                m.bigpicture.get_or_insert_default().auto_accent =
                    Some(if value.as_bool() == Some(true) {
                        BpAutoAccent::AccentOnly
                    } else {
                        BpAutoAccent::Off
                    })
            }
            Target::Density => {
                m.desktop
                    .get_or_insert_default()
                    .card
                    .get_or_insert_default()
                    .density = value.as_str().map(str::to_owned)
            }
            Target::Lift => {
                m.desktop
                    .get_or_insert_default()
                    .card
                    .get_or_insert_default()
                    .hover_lift = value.as_i64().map(|n| n as f32)
            }
            Target::Radius => {
                m.desktop
                    .get_or_insert_default()
                    .card
                    .get_or_insert_default()
                    .radius = value.as_i64().map(|n| n as f32)
            }
            Target::Sidebar => {
                m.desktop
                    .get_or_insert_default()
                    .sidebar
                    .get_or_insert_default()
                    .style = value.as_str().map(str::to_owned)
            }
            Target::Typography => {
                m.desktop
                    .get_or_insert_default()
                    .geometry
                    .get_or_insert_default()
                    .typography_scale = value.as_i64().map(|n| n as f32 / 100.)
            }
            Target::Opacity => {
                m.desktop
                    .get_or_insert_default()
                    .glass
                    .get_or_insert_default()
                    .opacity = value.as_i64().map(|n| n as f32 / 100.)
            }
            Target::Border => {
                m.desktop
                    .get_or_insert_default()
                    .geometry
                    .get_or_insert_default()
                    .border_width = value.as_i64().map(|n| n as f32 / 100.)
            }
            Target::Setting => {}
        }
    }
}

impl PacksService {
    /// Return the author-declared default option values for `m` without reading disk.
    pub fn default_options(m: &PackManifest) -> Option<Arc<BTreeMap<String, Value>>> {
        let schema = m.options.as_ref()?;
        let values = Selection::default().values(schema);
        (!values.is_empty()).then(|| Arc::new(values))
    }

    pub fn composition_revision(&self) -> u64 {
        self.inventory_revision()
            .wrapping_add(self.inventory.option_generation.load(Ordering::Acquire))
    }
    pub fn load_options(&self, m: &PackManifest) -> Result<Selection> {
        let schema = m.options.as_ref().context("no pack options")?;
        self.choices.load(&m.id, schema)
    }
    pub fn change_option(
        &self,
        m: &PackManifest,
        key: &str,
        value: Option<Value>,
    ) -> Result<Selection> {
        validate(m)?;
        let schema = m.options.as_ref().context("no pack options")?;
        let result = self.choices.change(&m.id, schema, key, value)?;
        self.inventory
            .option_generation
            .fetch_add(1, Ordering::Release);
        Ok(result)
    }
    pub fn save_options(
        &self,
        revision: u64,
        id: &str,
        edits: &std::collections::BTreeMap<String, Option<Value>>,
    ) -> Result<()> {
        self.with_current_entry(revision, id, |pack| {
            let schema = pack.manifest.options.as_ref().context("no pack options")?;
            if !edits.is_empty() {
                self.choices.change_many(
                    id,
                    schema,
                    edits.iter().map(|(k, v)| (k.as_str(), v.clone())),
                )?;
                self.inventory
                    .option_generation
                    .fetch_add(1, Ordering::Release);
            }
            Ok(())
        })
    }
    fn resolve_selection(
        &self,
        m: &PackManifest,
        slots: &irori_settings_schema::settings::PackSlotsPrefs,
    ) -> Option<Selection> {
        let schema = m.options.as_ref()?;
        let mut selection = match self.load_options(m) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("cannot read pack choices, using author defaults: {e:#}");
                Selection::default()
            }
        };
        if !slots.theme_overrides.is_empty() {
            let local = profile::read(slots, &m.id, schema);
            selection.overlay(&local, schema);
        }
        Some(selection)
    }

    /// Resolve effective author option values (author defaults + saved choices
    /// + active profile overrides) for `m`. Performs disk I/O; call off-thread.
    pub fn resolved_options(
        &self,
        m: &PackManifest,
        slots: &irori_settings_schema::settings::PackSlotsPrefs,
    ) -> Option<Arc<BTreeMap<String, Value>>> {
        let schema = m.options.as_ref()?;
        let selection = self.resolve_selection(m, slots)?;
        let values = selection.values(schema);
        (!values.is_empty()).then(|| Arc::new(values))
    }

    /// Apply resolved author options to `m` and return the effective option map
    /// for v2 scene `when: "options.<key>"` evaluation. Performs disk I/O; call off-thread.
    pub fn apply_and_resolve_options(
        &self,
        m: &mut PackManifest,
        slots: &irori_settings_schema::settings::PackSlotsPrefs,
    ) -> Option<Arc<BTreeMap<String, Value>>> {
        let selection = self.resolve_selection(m, slots)?;
        let values = m.options.as_ref().map(|schema| selection.values(schema));
        apply(m, &selection);
        values.filter(|v| !v.is_empty()).map(Arc::new)
    }

    pub(crate) fn resolve_options(
        &self,
        m: &mut PackManifest,
        slots: &irori_settings_schema::settings::PackSlotsPrefs,
    ) {
        if let Some(selection) = self.resolve_selection(m, slots) {
            apply(m, &selection);
        }
    }
}

mod profile;
pub(crate) use profile::read as profile_values;
pub use profile::{ProfileOptions, checkpoint, sync_confirmed_look};

#[cfg(test)]
#[path = "options_tests.rs"]
mod tests;

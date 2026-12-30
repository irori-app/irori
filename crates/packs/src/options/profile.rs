//! Named looks share the old settings file as a read-only baseline. A
//! confirmed edit replaces just its profile layer in the appearance commit.
use super::*;
use crate::AppearancePreferences;
use irori_addon_options::Schema;
use irori_settings_schema::settings::{PackSlotsPrefs, ThemeProfile, UiPrefs};
use std::collections::BTreeMap;

pub(crate) fn read(slots: &PackSlotsPrefs, id: &str, schema: &Schema) -> Selection {
    let mut result = Selection::default();
    if let Some(raw) = slots
        .theme_overrides
        .get(id)
        .and_then(|versions| versions.get(&schema.version))
        && let Ok(saved) = serde_json::from_value::<Selection>(raw.clone())
    {
        result.overlay(&saved, schema);
    }
    result
}

#[derive(Clone)]
pub struct ProfileOptions {
    slots: PackSlotsPrefs,
    policy: irori_settings_schema::settings::ProfilePolicy,
    pub inherited: Selection,
}

impl ProfileOptions {
    pub fn for_theme(
        ui: &UiPrefs,
        m: &PackManifest,
        shared: Selection,
    ) -> Result<(Option<Self>, Selection)> {
        if ui.theme_profiles.is_empty() && ui.pack_slots.theme_overrides.is_empty() {
            return Ok((None, shared));
        }
        let schema = m.options.as_ref().context("no controls")?;
        let current = read(&ui.pack_slots, &m.id, schema);
        Ok((
            Some(Self {
                slots: ui.pack_slots.clone(),
                policy: ui.profile_policy.clone(),
                inherited: shared,
            }),
            current,
        ))
    }

    pub fn save(
        &self,
        service: &PacksService,
        settings: &impl AppearancePreferences,
        revision: u64,
        id: &str,
        edits: &BTreeMap<String, Option<Value>>,
    ) -> Result<()> {
        if edits.is_empty() {
            return Ok(());
        }
        service.with_current_entry(revision, id, |pack| {
            let schema = pack.manifest.options.as_ref().context("no controls")?;
            let mut next = read(&self.slots, id, schema);
            for (key, value) in edits {
                let field = schema
                    .fields
                    .iter()
                    .find(|f| &f.id == key)
                    .context("unknown theme choice")?;
                next.set(field, value.clone())?;
            }
            let data = (next != Selection::default())
                .then(|| serde_json::to_value(&next))
                .transpose()?;
            settings.save_appearance(|ui| {
                ensure!(
                    ui.pack_slots == self.slots && ui.profile_policy == self.policy,
                    "appearance changed during edit"
                );
                let layer = Arc::make_mut(&mut ui.pack_slots.theme_overrides);
                if let Some(value) = data {
                    layer
                        .entry(id.to_owned())
                        .or_default()
                        .insert(schema.version, value);
                } else if let Some(versions) = layer.get_mut(id) {
                    versions.remove(&schema.version);
                    if versions.is_empty() {
                        layer.remove(id);
                    }
                }
                Ok(())
            })
        })
    }
}

/// Sync confirmed changes inside the settings transaction. Never update a
/// preset on selection, management, trial preview or cancellation.
pub fn sync_confirmed_look(ui: &mut UiPrefs, previous: &UiPrefs) {
    let Some(name) = ui.profile_policy.active.as_deref() else {
        return;
    };
    if !ui.profile_policy.autosave
        || ui.profile_policy != previous.profile_policy
        || ui.theme_profiles != previous.theme_profiles
    {
        return;
    }
    let Some(index) = ui.theme_profiles.iter().position(|p| p.name == name) else {
        return;
    };
    let saved = &ui.theme_profiles[index];
    // Don't silently adopt an unrelated live appearance after migration.
    if saved != &ThemeProfile::capture(name.to_owned(), previous) {
        return;
    }
    let next = ThemeProfile::capture(name.to_owned(), ui);
    if next != *saved {
        ui.theme_profiles[index] = next;
    }
}

/// One undo point in the same durable write as the visual change. Do not
/// rotate it for renames, mode bindings, app settings or temporary views.
pub fn checkpoint(ui: &mut UiPrefs, previous: &UiPrefs) {
    let before = ThemeProfile::capture(String::new(), previous);
    if before != ThemeProfile::capture(String::new(), ui) {
        ui.previous_look = Some(Arc::new(before));
    }
}

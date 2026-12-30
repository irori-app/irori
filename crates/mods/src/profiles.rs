//! Mod profiles (Default, custom, Play Vanilla, JSON export/import),
//! per-file conflict exclusions, and dependency-aware removal checks.

use std::collections::{BTreeMap, HashSet};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use crate::model::{ModList, ModProfile, ModSource, new_id};

/// Default profile identifier created lazily when profiles are used.
pub const DEFAULT_PROFILE_ID: &str = "default";

/// Ensure a `"Default"` profile exists and mirrors current `ModList` state if
/// no profile is active yet.
pub fn ensure_default_profile(list: &mut ModList) {
    if list.profiles.is_empty() {
        let profile = snapshot_current(list, DEFAULT_PROFILE_ID.into(), "Default".into());
        list.profiles.push(profile);
        list.active_profile = Some(DEFAULT_PROFILE_ID.into());
    } else if list.active_profile.is_none() {
        list.active_profile = list.profiles.first().map(|p| p.id.clone());
    }
}

/// Sync the live `ModList` state (`enabled`, `order`, `disabled_files`,
/// `plugin_order`) back into the currently active profile entry so switching
/// profiles never loses recent edits.
pub fn sync_active_profile(list: &mut ModList) {
    let Some(active_id) = list.active_profile.clone() else {
        return;
    };
    let snap = snapshot_current(list, active_id.clone(), String::new());
    if let Some(existing) = list.profiles.iter_mut().find(|p| p.id == active_id) {
        existing.enabled = snap.enabled;
        existing.order = snap.order;
        existing.disabled_files = snap.disabled_files;
        existing.plugin_order = snap.plugin_order;
    }
}

fn snapshot_current(list: &ModList, id: String, name: String) -> ModProfile {
    ModProfile {
        id,
        name,
        enabled: list
            .mods
            .iter()
            .filter(|m| m.enabled)
            .map(|m| m.id.clone())
            .collect(),
        order: list.mods.iter().map(|m| m.id.clone()).collect(),
        disabled_files: list.disabled_files.clone(),
        plugin_order: list.plugin_order.clone(),
    }
}

/// Create a new named profile cloning the current mod selection & order and
/// switch to it.
pub fn create_profile(list: &mut ModList, name: &str) -> Result<ModProfile> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        bail!("Profile name cannot be empty");
    }
    ensure_default_profile(list);
    sync_active_profile(list);
    let profile = snapshot_current(list, new_id(trimmed), trimmed.to_string());
    list.active_profile = Some(profile.id.clone());
    list.profiles.push(profile.clone());
    Ok(profile)
}

/// Create a clean named profile with zero enabled mods and an empty plugin
/// order, then switch to it while preserving the outgoing profile's state
/// untouched. Used when isolating a Nexus Mods collection from existing mods.
pub fn create_clean_profile(list: &mut ModList, name: &str) -> Result<ModProfile> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        bail!("Profile name cannot be empty");
    }
    ensure_default_profile(list);
    sync_active_profile(list);
    let profile = ModProfile {
        id: new_id(trimmed),
        name: trimmed.to_string(),
        enabled: Vec::new(),
        order: list.mods.iter().map(|m| m.id.clone()).collect(),
        disabled_files: BTreeMap::new(),
        plugin_order: Vec::new(),
    };
    list.profiles.push(profile.clone());
    switch_profile(list, &profile.id)?;
    Ok(profile)
}

/// Switch `list` to `profile_id`, persisting the outgoing profile first and
/// re-applying enabled states, load order, plugin order, and per-file exclusions.
pub fn switch_profile(list: &mut ModList, profile_id: &str) -> Result<()> {
    ensure_default_profile(list);
    if list.active_profile.as_deref() == Some(profile_id) {
        return Ok(());
    }
    sync_active_profile(list);
    let target = list
        .profiles
        .iter()
        .find(|p| p.id == profile_id)
        .cloned()
        .with_context(|| format!("unknown mod profile '{profile_id}'"))?;

    list.reorder(&target.order);
    let enabled_set: HashSet<&str> = target.enabled.iter().map(String::as_str).collect();
    for m in &mut list.mods {
        m.enabled = enabled_set.contains(m.id.as_str());
    }
    list.disabled_files = target.disabled_files;
    list.plugin_order = target.plugin_order;
    list.active_profile = Some(target.id);
    Ok(())
}

/// Delete a custom profile (the last remaining profile cannot be deleted).
pub fn delete_profile(list: &mut ModList, profile_id: &str) -> Result<()> {
    if list.profiles.len() <= 1 {
        bail!("Cannot delete the only mod profile");
    }
    let Some(index) = list.profiles.iter().position(|p| p.id == profile_id) else {
        bail!("Unknown mod profile '{profile_id}'");
    };
    if list.active_profile.as_deref() == Some(profile_id) {
        // Switch while the outgoing profile is still active. Clearing the id
        // would make ensure_default_profile silently select the survivor
        // without loading its order, exclusions or plugin state.
        let next = list
            .profiles
            .iter()
            .find(|p| p.id != profile_id)
            .context("Cannot delete the only mod profile")?
            .id
            .clone();
        switch_profile(list, &next)?;
    }
    list.profiles.remove(index);
    Ok(())
}

/// Toggle whether `rel` inside `mod_id` is excluded from deployment without
/// deleting the file from disk.
pub fn set_file_excluded(list: &mut ModList, mod_id: &str, rel: &str, excluded: bool) {
    let norm = rel.replace('\\', "/").to_ascii_lowercase();
    let entry = list.disabled_files.entry(mod_id.to_string()).or_default();
    if excluded {
        if !entry.iter().any(|p| p == &norm) {
            entry.push(norm);
            entry.sort();
        }
    } else {
        entry.retain(|p| p != &norm);
        if entry.is_empty() {
            list.disabled_files.remove(mod_id);
        }
    }
    sync_active_profile(list);
}

/// Names of other *enabled* mods that declare a dependency on `mod_id`.
/// Used to warn on removal only when real dependents exist.
pub fn dependent_enabled_mods(list: &ModList, mod_id: &str) -> Vec<String> {
    let Some(target) = list.get(mod_id) else {
        return Vec::new();
    };
    let ts_full = match &target.source {
        ModSource::Thunderstore {
            namespace, name, ..
        } => Some(format!("{namespace}-{name}").to_ascii_lowercase()),
        _ => None,
    };
    list.mods
        .iter()
        .filter(|m| m.id != mod_id && m.enabled)
        .filter(|m| {
            m.dependencies.iter().any(|dep| {
                let d = dep.to_ascii_lowercase();
                d == mod_id.to_ascii_lowercase()
                    || ts_full.as_deref().is_some_and(|tf| d == tf)
                    || d == target.name.to_ascii_lowercase()
            })
        })
        .map(|m| m.name.clone())
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportedProfile {
    version: u32,
    name: String,
    mods: Vec<ExportedModRef>,
    #[serde(default)]
    disabled_files: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportedModRef {
    id: String,
    name: String,
    enabled: bool,
    source_key: Option<String>,
}

/// Export the active (or specified) profile to a portable JSON document.
pub fn export_profile_json(list: &ModList, profile_id: Option<&str>) -> Result<String> {
    let target_id = profile_id.or(list.active_profile.as_deref());
    let non_active = target_id
        .filter(|pid| list.active_profile.as_deref() != Some(*pid))
        .and_then(|pid| list.profiles.iter().find(|p| p.id == pid));

    let doc = if let Some(prof) = non_active {
        let enabled_set: HashSet<&str> = prof.enabled.iter().map(String::as_str).collect();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut ordered = Vec::with_capacity(list.mods.len());
        for id in &prof.order {
            if let Some(m) = list.get(id)
                && seen.insert(m.id.as_str())
            {
                ordered.push(m);
            }
        }
        for m in &list.mods {
            if seen.insert(m.id.as_str()) {
                ordered.push(m);
            }
        }
        ExportedProfile {
            version: 1,
            name: prof.name.clone(),
            mods: ordered
                .into_iter()
                .map(|m| ExportedModRef {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    enabled: enabled_set.contains(m.id.as_str()),
                    source_key: m.source.key(),
                })
                .collect(),
            disabled_files: prof.disabled_files.clone(),
        }
    } else {
        let name = target_id
            .and_then(|pid| list.profiles.iter().find(|p| p.id == pid))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Default".into());
        ExportedProfile {
            version: 1,
            name,
            mods: list
                .mods
                .iter()
                .map(|m| ExportedModRef {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    enabled: m.enabled,
                    source_key: m.source.key(),
                })
                .collect(),
            disabled_files: list.disabled_files.clone(),
        }
    };
    serde_json::to_string_pretty(&doc).context("serializing mod profile")
}

fn match_profile_mod<'a>(
    list: &'a ModList,
    item: &ExportedModRef,
) -> Option<&'a crate::model::ModEntry> {
    // The id first: a mod and its additional files share a source key.
    list.mods.iter().find(|m| m.id == item.id).or_else(|| {
        list.mods.iter().find(|m| {
            (item.source_key.is_some() && m.source.key() == item.source_key)
                || m.name.eq_ignore_ascii_case(&item.name)
        })
    })
}

/// Preview the same matches used by import without activating a profile.
pub fn preview_profile_json(list: &ModList, json: &str) -> Result<(String, usize, usize)> {
    let doc: ExportedProfile =
        irori_core_io::json_store::from_str(json).context("invalid mod profile JSON format")?;
    let missing = doc
        .mods
        .iter()
        .filter(|item| match_profile_mod(list, item).is_none())
        .count();
    Ok((
        if doc.name.trim().is_empty() {
            "Imported".into()
        } else {
            doc.name
        },
        doc.mods.len() - missing,
        missing,
    ))
}

/// Import a portable profile JSON into `list`, matching installed mods by id,
/// provider source key, or name, and switching to the newly created profile.
pub fn import_profile_json(list: &mut ModList, json: &str) -> Result<ModProfile> {
    let doc: ExportedProfile =
        irori_core_io::json_store::from_str(json).context("invalid mod profile JSON format")?;
    ensure_default_profile(list);
    sync_active_profile(list);

    let mut order = Vec::new();
    let mut enabled = Vec::new();
    for item in &doc.mods {
        let matched = match_profile_mod(list, item);
        if let Some(m) = matched {
            order.push(m.id.clone());
            if item.enabled {
                enabled.push(m.id.clone());
            }
        }
    }
    let id = new_id(&doc.name);
    let profile = ModProfile {
        id: id.clone(),
        name: if doc.name.trim().is_empty() {
            "Imported".into()
        } else {
            doc.name
        },
        enabled,
        order,
        disabled_files: doc.disabled_files,
        plugin_order: Vec::new(),
    };
    list.profiles.push(profile.clone());
    switch_profile(list, &id)?;
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ModEntry;

    fn entry(id: &str, name: &str, enabled: bool) -> ModEntry {
        ModEntry {
            id: id.into(),
            name: name.into(),
            version: Some("1.0.0".into()),
            author: None,
            summary: None,
            source: ModSource::Thunderstore {
                community: "valheim".into(),
                namespace: "Author".into(),
                name: name.into(),
            },
            addon: false,
            enabled,
            installed_at: String::new(),
            size: 0,
            files: 1,
            dependencies: Vec::new(),
            deploy_to_root: false,
            root_strip_prefix: None,
        }
    }

    #[test]
    fn deleting_active_profile_restores_saved_order_plugins_and_exclusions() {
        let mut list = ModList {
            mods: vec![entry("a-1", "Alpha", true), entry("b-2", "Beta", true)],
            plugin_order: vec!["Alpha.esm".into(), "Beta.esp".into()],
            ..Default::default()
        };
        set_file_excluded(&mut list, "b-2", "ui/a.ini", true);
        let other = create_profile(&mut list, "Other").unwrap();
        let saved = list.profiles[0].clone();
        list.mods.reverse();
        list.mods[1].enabled = false;
        list.plugin_order.reverse();
        list.disabled_files.clear();
        set_file_excluded(&mut list, "a-1", "effects.ini", true);
        delete_profile(&mut list, &other.id).unwrap();
        assert_eq!(list.active_profile.as_deref(), Some(DEFAULT_PROFILE_ID));
        assert_eq!(list.mods[0].id, "a-1");
        assert!(list.mods.iter().all(|m| m.enabled));
        assert_eq!(list.disabled_files, saved.disabled_files);
        assert_eq!(list.plugin_order, saved.plugin_order);
        sync_active_profile(&mut list);
        assert_eq!(list.profiles, vec![saved]);
        assert!(delete_profile(&mut list, DEFAULT_PROFILE_ID).is_err());
    }

    #[test]
    fn profile_switch_export_import_and_disabled_files() {
        let mut list = ModList {
            mods: vec![entry("a-1", "Alpha", true), entry("b-2", "Beta", true)],
            ..Default::default()
        };
        let coop = create_profile(&mut list, "Co-op").unwrap();
        list.get_mut("b-2").unwrap().enabled = false;
        set_file_excluded(&mut list, "a-1", "Textures\\hud.png", true);

        switch_profile(&mut list, DEFAULT_PROFILE_ID).unwrap();
        assert!(list.get("b-2").unwrap().enabled);
        assert!(list.disabled_files.is_empty());

        switch_profile(&mut list, &coop.id).unwrap();
        assert!(!list.get("b-2").unwrap().enabled);
        assert_eq!(
            list.disabled_files.get("a-1").unwrap(),
            &vec!["textures/hud.png".to_string()]
        );

        let exported = export_profile_json(&list, Some(&coop.id)).unwrap();
        let imported = import_profile_json(&mut list, &exported).unwrap();
        assert_eq!(list.active_profile.as_deref(), Some(imported.id.as_str()));
        assert!(!list.get("b-2").unwrap().enabled);

        // Exporting a non-active profile by id uses that profile's saved state, not live list state.
        let exported_default = export_profile_json(&list, Some(DEFAULT_PROFILE_ID)).unwrap();
        let doc: ExportedProfile = serde_json::from_str(&exported_default).unwrap();
        assert_eq!(doc.name, "Default");
        assert!(doc.mods.iter().find(|m| m.id == "b-2").unwrap().enabled);
        assert!(doc.disabled_files.is_empty());
    }

    #[test]
    fn preview_reports_missing_mods_without_switching_profile() {
        let list = ModList {
            mods: vec![entry("a", "One", true)],
            ..Default::default()
        };
        let doc = r#"{"version":1,"name":"Co-op","mods":[{"id":"a","name":"One","enabled":true},{"id":"b","name":"Two","enabled":false}]}"#;
        assert_eq!(
            preview_profile_json(&list, doc).unwrap(),
            ("Co-op".into(), 1, 1)
        );
        assert!(list.active_profile.is_none());
        assert!(preview_profile_json(&list, "[]").is_err());
    }

    #[test]
    fn deleting_the_active_profile_applies_the_next_one() {
        let mut list = ModList {
            mods: vec![entry("a-1", "Alpha", true)],
            ..Default::default()
        };
        let empty = create_clean_profile(&mut list, "Empty").unwrap();
        assert!(!list.get("a-1").unwrap().enabled);

        delete_profile(&mut list, &empty.id).unwrap();

        assert_eq!(list.active_profile.as_deref(), Some(DEFAULT_PROFILE_ID));
        assert!(list.get("a-1").unwrap().enabled);
    }

    #[test]
    fn dependent_enabled_mods_only_reports_enabled_dependents() {
        let mut a = entry("bep-1", "BepInExPack", true);
        a.source = ModSource::Thunderstore {
            community: "valheim".into(),
            namespace: "denikson".into(),
            name: "BepInExPack".into(),
        };
        let mut b = entry("ui-2", "BetterUI", true);
        b.dependencies = vec!["denikson-BepInExPack".into()];
        let mut c = entry("off-3", "DisabledMod", false);
        c.dependencies = vec!["denikson-BepInExPack".into()];
        let list = ModList {
            mods: vec![a, b, c],
            ..Default::default()
        };
        assert_eq!(dependent_enabled_mods(&list, "bep-1"), vec!["BetterUI"]);
    }

    #[test]
    fn clean_profile_isolates_enabled_mods_and_plugin_order() {
        let mut list = ModList {
            mods: vec![entry("a-1", "Alpha", true)],
            plugin_order: vec!["Alpha.esp".into()],
            ..Default::default()
        };
        let col = create_clean_profile(&mut list, "Collection: Pack").unwrap();
        assert!(!list.get("a-1").unwrap().enabled);
        assert!(list.plugin_order.is_empty());
        list.plugin_order = vec!["Pack.esp".into()];
        sync_active_profile(&mut list);

        switch_profile(&mut list, DEFAULT_PROFILE_ID).unwrap();
        assert!(list.get("a-1").unwrap().enabled);
        assert_eq!(list.plugin_order, vec!["Alpha.esp"]);

        switch_profile(&mut list, &col.id).unwrap();
        assert!(!list.get("a-1").unwrap().enabled);
        assert_eq!(list.plugin_order, vec!["Pack.esp"]);
    }

    #[test]
    fn shared_groups_restore_each_profile_after_reload() -> Result<()> {
        use crate::groups::Edit;
        let mut list = ModList {
            mods: vec![
                entry("car", "Car", true),
                entry("audio", "Audio", true),
                entry("garage", "Garage", true),
                entry("dealer", "Dealer", false),
            ],
            plugin_order: vec!["car.esp".into()],
            ..Default::default()
        };
        list.disabled_files
            .insert("car".into(), vec!["a.ini".into()]);
        let photo = create_profile(&mut list, "Photo")?;
        list.reorder(&["garage".into(), "car".into()]);
        list.get_mut("audio").unwrap().enabled = false;
        list.get_mut("garage").unwrap().enabled = false;
        list.plugin_order.clear();
        list.disabled_files.clear();
        switch_profile(&mut list, DEFAULT_PROFILE_ID)?;
        let before = list.clone();
        list.edit_groups(Edit::Create {
            parent: None,
            name: "Vehicles".into(),
            ids: vec![],
        })?;
        let parent = list.groups.folders.keys().next().unwrap().clone();
        list.edit_groups(Edit::Create {
            parent: Some(parent.clone()),
            name: "Skyline".into(),
            ids: list.mods.iter().map(|m| m.id.clone()).collect(),
        })?;
        let child = list.groups.membership["car"].clone();
        assert!(
            list.edit_groups(Edit::Create {
                parent: Some(child.clone()),
                name: "Invalid".into(),
                ids: vec![]
            })
            .is_err()
        );
        for (off, on) in [(&parent, &child), (&child, &parent)] {
            list.edit_groups(Edit::Toggle(off.clone(), false))?;
            list.edit_groups(Edit::Toggle(on.clone(), false))?;
            assert_eq!(list.mods, before.mods);
        }
        list.edit_groups(Edit::Toggle(parent.clone(), false))?;
        assert!(!list.any_enabled());
        switch_profile(&mut list, &photo.id)?;
        list.edit_groups(Edit::Rename(child.clone(), "R33".into()))?;
        list.edit_groups(Edit::Toggle(child.clone(), false))?;
        sync_active_profile(&mut list);
        let mut list: ModList = serde_json::from_slice(&serde_json::to_vec(&list)?)?;
        list.edit_groups(Edit::Toggle(child.clone(), false))?;
        assert_eq!(list.mods.iter().filter(|m| m.enabled).count(), 1);
        assert!(list.get("car").unwrap().enabled);
        assert_eq!(list.mods[0].id, "garage");
        switch_profile(&mut list, DEFAULT_PROFILE_ID)?;
        list.edit_groups(Edit::Toggle(parent, false))?;
        assert_eq!(list.mods, before.mods);
        assert_eq!(list.plugin_order, before.plugin_order);
        assert_eq!(list.disabled_files, before.disabled_files);
        assert_eq!(list.groups.folders[&child].name, "R33");
        list.edit_groups(Edit::Dissolve(child))?;
        assert_eq!(list.mods, before.mods);
        Ok(())
    }

    #[test]
    fn group_keeps_transitive_dependencies_and_suggests_only_exact_sources() -> Result<()> {
        use crate::groups::Edit;
        let mut list = ModList {
            mods: vec![
                entry("base", "Base", true),
                entry("a", "A", true),
                entry("b", "B", true),
                entry("c", "C", true),
            ],
            ..Default::default()
        };
        list.mods[1].dependencies.push("Author-Base".into());
        list.mods[2].dependencies.push("a".into());
        for i in [2, 3] {
            list.mods[i].source = ModSource::Nexus {
                domain: "game".into(),
                mod_id: 1,
                file_id: i as u64,
            };
        }
        assert_eq!(list.group_suggestions().len(), 1);
        list.edit_groups(Edit::Dismiss("nexus:game:1".into()))?;
        assert!(list.group_suggestions().is_empty());
        list.edit_groups(Edit::Create {
            parent: None,
            name: "Resources".into(),
            ids: vec!["base".into(), "a".into(), "c".into()],
        })?;
        let id = list.groups.membership["a"].clone();
        let impact = list.group_impact(&id, false)?;
        assert_eq!(impact.protected.len(), 2);
        list.edit_groups(Edit::Toggle(id.clone(), false))?;
        assert!(list.mods[0].enabled && list.mods[1].enabled && !list.mods[3].enabled);
        list.mods[3].dependencies.push("missing".into());
        assert!(list.edit_groups(Edit::Toggle(id.clone(), false)).is_err());
        assert!(!list.mods[3].enabled);
        list.mods[3].dependencies.clear();
        list.edit_groups(Edit::Toggle(id, false))?;
        assert!(list.mods[3].enabled);
        Ok(())
    }
}

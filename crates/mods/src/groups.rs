//! Organization never participates in deployment priority. Membership is shared,
//! while each profile remembers exactly which switches a group action changed.
use crate::{ModList, ModSource, profiles::DEFAULT_PROFILE_ID};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Groups {
    pub folders: BTreeMap<String, Folder>,
    pub membership: BTreeMap<String, String>,
    pub dismissed: BTreeSet<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folder {
    pub name: String,
    pub parent: Option<String>,
    paused: BTreeMap<String, BTreeSet<String>>,
}
#[derive(Clone, Debug)]
pub enum Edit {
    Create {
        parent: Option<String>,
        name: String,
        ids: Vec<String>,
    },
    Rename(String, String),
    Dissolve(String),
    Move(Vec<String>, Option<String>),
    Dismiss(String),
    Toggle(String, bool),
}
#[derive(Default, Debug, PartialEq)]
pub struct Impact {
    pub enable: bool,
    pub change: BTreeSet<String>,
    pub protected: BTreeSet<String>,
    pub missing: BTreeSet<String>,
}
impl Groups {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
    pub fn contains(&self, group: &str, id: &str) -> bool {
        self.membership.get(id).is_some_and(|g| {
            g == group || self.folders.get(g).and_then(|f| f.parent.as_deref()) == Some(group)
        })
    }
    pub(crate) fn replace(&mut self, old: &str, new: &str) {
        if let Some(group) = self.membership.remove(old) {
            self.membership.insert(new.into(), group);
        }
        for f in self.folders.values_mut() {
            for ids in f.paused.values_mut() {
                if ids.remove(old) {
                    ids.insert(new.into());
                }
            }
        }
    }
    fn valid_name(&self, name: &str, parent: &Option<String>, except: Option<&str>) -> Result<()> {
        ensure!(
            !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control),
            "Invalid group name"
        );
        ensure!(
            !self.folders.iter().any(|(k, f)| Some(k.as_str()) != except
                && &f.parent == parent
                && f.name.to_lowercase() == name.to_lowercase()),
            "Duplicate group name"
        );
        Ok(())
    }
}
impl ModList {
    /// Only exact provider-page matches. Titles alone do not identify add-ons.
    pub fn group_suggestions(&self) -> BTreeMap<String, Vec<String>> {
        let mut candidates = BTreeMap::<String, Vec<String>>::new();
        for m in &self.mods {
            if matches!(
                m.source,
                ModSource::Nexus { .. } | ModSource::GameBanana { .. }
            ) && let Some(key) = m.source.key()
                && !self.groups.dismissed.contains(&key)
                && !self.groups.membership.contains_key(&m.id)
            {
                candidates.entry(key).or_default().push(m.id.clone());
            }
        }
        candidates.retain(|_, ids| ids.len() > 1);
        candidates
    }
    /// Index the local manifest once per review, including ambiguous names.
    pub fn dependency_aliases(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut names = BTreeMap::<String, BTreeSet<String>>::new();
        for m in &self.mods {
            for alias in [
                m.id.clone(),
                m.name.clone(),
                m.source
                    .key()
                    .and_then(|s| s.strip_prefix("ts:").map(str::to_owned))
                    .unwrap_or_default(),
            ] {
                if !alias.is_empty() {
                    names
                        .entry(alias.to_ascii_lowercase())
                        .or_default()
                        .insert(m.id.clone());
                }
            }
        }
        names
    }
    pub fn group_impact(&self, key: &str, force: bool) -> Result<Impact> {
        let f = self
            .groups
            .folders
            .get(key)
            .ok_or_else(|| anyhow::anyhow!("Unknown group"))?;
        let profile = self.active_profile.as_deref().unwrap_or(DEFAULT_PROFILE_ID);
        let members: Vec<_> = self
            .mods
            .iter()
            .filter(|m| self.groups.contains(key, &m.id))
            .collect();
        // A parent may have paused this subgroup (or vice versa).
        // A partial restoration must never turn optional components on.
        let mut paused = f.paused.get(profile).cloned().unwrap_or_default();
        if !members.iter().any(|m| m.enabled) {
            for folder in self.groups.folders.values() {
                if let Some(ids) = folder.paused.get(profile) {
                    paused.extend(ids.iter().cloned());
                }
            }
        }
        let restoring = !force && members.iter().any(|m| !m.enabled && paused.contains(&m.id));
        let enable = force || restoring || !members.iter().any(|m| m.enabled);
        let mut plan = Impact {
            enable,
            ..Default::default()
        };
        for m in members {
            if m.enabled != enable && (!restoring || paused.contains(&m.id)) {
                plan.change.insert(m.id.clone());
            }
        }
        // Resolve declared dependencies to unique installed IDs. Include transitive
        // dependencies, even when the intermediate library belongs to the group.
        let names = self.dependency_aliases();
        loop {
            let mut changed = false;
            for m in &self.mods {
                if !(if enable {
                    plan.change.contains(&m.id)
                } else {
                    m.enabled && !plan.change.contains(&m.id)
                }) {
                    continue;
                }
                for dep in &m.dependencies {
                    let ids = names.get(&dep.to_ascii_lowercase());
                    if enable && ids.is_none_or(|s| s.len() != 1) {
                        plan.missing.insert(dep.clone());
                        continue;
                    }
                    for id in ids.into_iter().flatten() {
                        if enable {
                            if self.get(id).is_some_and(|d| !d.enabled) {
                                changed |= plan.change.insert(id.clone());
                            }
                        } else if plan.change.remove(id) {
                            plan.protected.insert(id.clone());
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        Ok(plan)
    }
    pub fn edit_groups(&mut self, edit: Edit) -> Result<()> {
        match edit {
            Edit::Create { parent, name, ids } => {
                let name = name.trim();
                self.groups.valid_name(name, &parent, None)?;
                ensure!(
                    parent.as_ref().is_none_or(|p| self
                        .groups
                        .folders
                        .get(p)
                        .is_some_and(|g| g.parent.is_none())),
                    "Invalid parent"
                );
                ensure!(ids.iter().all(|id| self.get(id).is_some()), "Unknown mod");
                let id = crate::model::new_id(name);
                self.groups.folders.insert(
                    id.clone(),
                    Folder {
                        name: name.into(),
                        parent,
                        ..Default::default()
                    },
                );
                self.edit_groups(Edit::Move(ids, Some(id)))?;
            }
            Edit::Rename(id, name) => {
                let f = self
                    .groups
                    .folders
                    .get(&id)
                    .ok_or_else(|| anyhow::anyhow!("Unknown group"))?;
                self.groups.valid_name(name.trim(), &f.parent, Some(&id))?;
                if let Some(f) = self.groups.folders.get_mut(&id) {
                    f.name = name.trim().into();
                }
            }
            Edit::Dissolve(id) => {
                let old = self
                    .groups
                    .folders
                    .remove(&id)
                    .ok_or_else(|| anyhow::anyhow!("Unknown group"))?;
                for f in self.groups.folders.values_mut() {
                    if f.parent.as_ref() == Some(&id) {
                        f.parent = None;
                    }
                }
                self.groups.membership.retain(|_, g| {
                    if *g != id {
                        return true;
                    }
                    if let Some(p) = &old.parent {
                        g.clone_from(p);
                        true
                    } else {
                        false
                    }
                });
            }
            Edit::Move(ids, to) => {
                ensure!(
                    to.as_ref()
                        .is_none_or(|k| self.groups.folders.contains_key(k))
                        && ids.iter().all(|id| self.get(id).is_some()),
                    "Unknown destination or mod"
                );
                for id in ids {
                    if let Some(g) = &to {
                        self.groups.membership.insert(id.clone(), g.clone());
                    } else {
                        self.groups.membership.remove(&id);
                    }
                    let dest = to
                        .as_ref()
                        .and_then(|k| self.groups.folders.get(k))
                        .and_then(|f| f.parent.clone());
                    for (k, f) in &mut self.groups.folders {
                        if Some(k) != to.as_ref() && Some(k) != dest.as_ref() {
                            for paused in f.paused.values_mut() {
                                paused.remove(&id);
                            }
                        }
                    }
                }
            }
            Edit::Dismiss(key) => {
                self.groups.dismissed.insert(key);
            }
            Edit::Toggle(id, force) => {
                let plan = self.group_impact(&id, force)?;
                ensure!(plan.missing.is_empty(), "Unresolved dependencies");
                if plan.change.is_empty() {
                    return Ok(());
                }
                for m in &mut self.mods {
                    if plan.change.contains(&m.id) {
                        m.enabled = plan.enable;
                    }
                }
                let profile = self.active_profile.as_deref().unwrap_or(DEFAULT_PROFILE_ID);
                if plan.enable {
                    for f in self.groups.folders.values_mut() {
                        if let Some(ids) = f.paused.get_mut(profile) {
                            ids.retain(|id| !plan.change.contains(id));
                            if ids.is_empty() {
                                f.paused.remove(profile);
                            }
                        }
                    }
                } else if let Some(f) = self.groups.folders.get_mut(&id) {
                    f.paused.insert(profile.into(), plan.change);
                }
            }
        }
        Ok(())
    }
}

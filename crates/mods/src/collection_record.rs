//! Which mods each installed collection holds (`collections.json` beside
//! `mods.json`), and what removing one would take away from the others.

mod recovery;
use std::collections::HashSet;
use std::path::PathBuf;

use anyhow::Result;
use irori_core_io::json_store;
use serde::{Deserialize, Serialize};

use crate::ModLibrary;
use crate::model::{ModList, ModSource};
use crate::profiles::{DEFAULT_PROFILE_ID, dependent_enabled_mods, sync_active_profile};

/// A collection that was installed, completely or in part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledCollection {
    pub slug: String,
    pub name: String,
    /// The profile that was active when it was installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The revision that is installed; unknown for records made before it
    /// was noted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u32>,
    pub mods: Vec<CollectionMember>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionMember {
    pub id: String,
    pub source: ModSource,
    /// Installed by the collection, not there before it.
    pub added: bool,
}

/// One installed mod of a collection that is to be removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub id: String,
    pub name: String,
    /// The user had it before the collection.
    pub preexisting: bool,
    /// Names of other installed collections that hold it.
    pub collections: Vec<String>,
    /// Names of other profiles that have it enabled.
    pub profiles: Vec<String>,
    /// Names of enabled mods outside the collection that need it.
    pub dependents: Vec<String>,
}

impl Removal {
    /// Whether removing it takes something away from elsewhere.
    pub fn in_use(&self) -> bool {
        !(self.collections.is_empty() && self.profiles.is_empty() && self.dependents.is_empty())
    }

    /// Whether to remove it unless the user says otherwise.
    pub fn by_default(&self) -> bool {
        !self.preexisting && !self.in_use()
    }
}

fn record_file(lib: &ModLibrary) -> PathBuf {
    lib.root().join("collections.json")
}

impl ModLibrary {
    pub fn collections(&self) -> Result<Vec<InstalledCollection>> {
        Ok(json_store::read(&record_file(self))?.unwrap_or_default())
    }

    pub fn save_collections(&self, all: &[InstalledCollection]) -> Result<()> {
        json_store::write(&record_file(self), &all)
    }
}

/// Note that the collection `slug` holds `member`. Installing it again keeps
/// what an earlier run added.
pub fn record_member(
    all: &mut Vec<InstalledCollection>,
    slug: &str,
    name: &str,
    profile: Option<&str>,
    member: CollectionMember,
) {
    let at = all.iter().position(|c| c.slug == slug).unwrap_or_else(|| {
        all.push(InstalledCollection {
            slug: slug.to_string(),
            name: name.to_string(),
            profile: profile.map(str::to_string),
            revision: None,
            mods: Vec::new(),
        });
        all.len() - 1
    });
    let Some(collection) = all.get_mut(at) else {
        return;
    };
    match collection.mods.iter_mut().find(|m| m.id == member.id) {
        Some(known) => known.added |= member.added,
        None => collection.mods.push(member),
    }
}

impl InstalledCollection {
    /// Note that an install of revision `number` ran. One that did not get
    /// every mod keeps the earlier number, so the update stays on offer.
    pub fn ran(&mut self, number: u32, complete: bool) {
        if number > 0 && (complete || self.revision.is_none()) {
            self.revision = Some(number);
        }
    }

    /// Whether `latest` is newer than what is installed.
    pub fn outdated(&self, latest: u32) -> bool {
        self.revision.is_some_and(|r| r < latest)
    }
}

/// The installed mod a member stands for now: an update gives it a new id.
fn resolve<'a>(list: &'a ModList, member: &CollectionMember) -> Option<&'a str> {
    let found = list.get(&member.id).or_else(|| {
        let exact = list.mods.iter().find(|m| m.source == member.source);
        // An additional file must not turn into the mod's main one.
        let any_version = || list.find_source(&member.source);
        exact
            .or_else(any_version)
            .filter(|m| !m.addon || m.source == member.source)
    })?;
    Some(found.id.as_str())
}

/// The collection's installed mods. `file_ids` are the Nexus files of its
/// revision, used when it was installed before Irori kept a record.
fn members(
    list: &ModList,
    record: Option<&InstalledCollection>,
    file_ids: &[u64],
) -> Vec<(String, bool)> {
    let mut seen = HashSet::new();
    let found: Vec<(String, bool)> = match record {
        Some(record) => record
            .mods
            .iter()
            .filter_map(|m| Some((resolve(list, m)?.to_string(), m.added)))
            .collect(),
        None => list
            .mods
            .iter()
            .filter(|m| matches!(&m.source, ModSource::Nexus { file_id, .. } if file_ids.contains(file_id)))
            .map(|m| (m.id.clone(), true))
            .collect(),
    };
    found
        .into_iter()
        .filter(|(id, _)| seen.insert(id.clone()))
        .collect()
}

/// Where an install Irori did not note most likely went: the profile with
/// most of its mods enabled, the active one if several have as many.
fn home_profile(list: &ModList, ids: &HashSet<&str>) -> Option<String> {
    list.profiles
        .iter()
        .max_by_key(|p| {
            let held = p.enabled.iter().filter(|id| ids.contains(id.as_str()));
            (held.count(), list.active_profile.as_ref() == Some(&p.id))
        })
        .map(|p| p.id.clone())
}

/// Note a collection installed before Irori kept a record, if every file it
/// requires is there. Returns whether it was noted.
pub fn adopt(
    list: &ModList,
    all: &mut Vec<InstalledCollection>,
    slug: &str,
    name: &str,
    required: &[u64],
    file_ids: &[u64],
    revision: u32,
) -> bool {
    let there = |file: &u64| {
        list.mods
            .iter()
            .any(|m| matches!(&m.source, ModSource::Nexus { file_id, .. } if file_id == file))
    };
    if required.is_empty() || !required.iter().all(there) {
        return false;
    }
    // A record without a revision learns it once all of one is there.
    if let Some(known) = all.iter_mut().find(|c| c.slug == slug) {
        let learns = known.revision.is_none() && revision > 0;
        if learns {
            known.revision = Some(revision);
        }
        return learns;
    }
    let mut list = list.clone();
    sync_active_profile(&mut list);
    let found = members(&list, None, file_ids);
    let ids: HashSet<&str> = found.iter().map(|(id, _)| id.as_str()).collect();
    let profile = home_profile(&list, &ids);
    for (id, added) in &found {
        if let Some(entry) = list.get(id) {
            let member = CollectionMember {
                id: id.clone(),
                source: entry.source.clone(),
                added: *added,
            };
            record_member(all, slug, name, profile.as_deref(), member);
        }
    }
    if let Some(noted) = all.iter_mut().find(|c| c.slug == slug) {
        noted.ran(revision, true);
    }
    true
}

/// What removing the collection `slug` would touch, mods in use first.
pub fn removals(
    list: &ModList,
    all: &[InstalledCollection],
    slug: &str,
    file_ids: &[u64],
) -> Vec<Removal> {
    let mut list = list.clone();
    sync_active_profile(&mut list);
    let record = all.iter().find(|c| c.slug == slug);
    let found = members(&list, record, file_ids);
    let going: HashSet<&str> = found.iter().map(|(id, _)| id.as_str()).collect();
    // The profile the collection went into is the one it is removed from.
    let home = match record {
        Some(r) => r.profile.clone(),
        None => home_profile(&list, &going),
    }
    .unwrap_or_else(|| DEFAULT_PROFILE_ID.into());
    let mut out: Vec<Removal> = found
        .iter()
        .filter_map(|(id, added)| {
            let entry = list.get(id)?;
            let needed_by: Vec<String> = list
                .mods
                .iter()
                .filter(|m| !going.contains(m.id.as_str()))
                .map(|m| m.name.clone())
                .collect();
            Some(Removal {
                id: id.clone(),
                name: entry.name.clone(),
                preexisting: !added,
                collections: all
                    .iter()
                    .filter(|c| c.slug != slug)
                    .filter(|c| c.mods.iter().any(|m| resolve(&list, m) == Some(id)))
                    .map(|c| c.name.clone())
                    .collect(),
                profiles: list
                    .profiles
                    .iter()
                    .filter(|p| p.id != home && p.enabled.contains(id))
                    .map(|p| p.name.clone())
                    .collect(),
                dependents: dependent_enabled_mods(&list, id)
                    .into_iter()
                    .filter(|n| needed_by.contains(n))
                    .collect(),
            })
        })
        .collect();
    out.sort_by_key(|r| (r.by_default(), r.name.to_lowercase()));
    out
}

/// The installed mods the collection switches on its own in the current
/// profile: not those the user had before, nor those another collection that
/// is on, or a mod outside it, needs.
fn switched(list: &ModList, all: &[InstalledCollection], slug: &str) -> Vec<String> {
    let found = removals(list, all, slug, &[]);
    let going: HashSet<&str> = found.iter().map(|r| r.id.as_str()).collect();
    let enabled = |id: &str| list.get(id).is_some_and(|m| m.enabled);
    let held_by_one_that_is_on: HashSet<&str> = all
        .iter()
        .filter(|c| c.slug != slug)
        .filter(|c| {
            c.mods
                .iter()
                .filter_map(|m| resolve(list, m))
                .any(|id| !going.contains(id) && enabled(id))
        })
        .flat_map(|c| c.mods.iter().filter_map(|m| resolve(list, m)))
        .collect();
    let any_added = found.iter().any(|r| !r.preexisting);
    found
        .iter()
        .filter(|r| !(any_added && r.preexisting))
        .filter(|r| r.dependents.is_empty() && !held_by_one_that_is_on.contains(r.id.as_str()))
        .map(|r| r.id.clone())
        .collect()
}

/// How many of the mods the collection switches are on, and how many there
/// are. A collection that switches none counts all of its mods.
pub fn enabled_count(list: &ModList, all: &[InstalledCollection], slug: &str) -> (usize, usize) {
    let mut ids = switched(list, all, slug);
    if ids.is_empty() {
        ids = removals(list, all, slug, &[])
            .into_iter()
            .map(|r| r.id)
            .collect();
    }
    let on = ids
        .iter()
        .filter(|id| list.get(id).is_some_and(|m| m.enabled))
        .count();
    (on, ids.len())
}

/// Switch the collection on or off in the current profile. On takes all of
/// its mods; off leaves those on that something else needs. Returns how many
/// stay on although switching off.
pub fn set_enabled(list: &mut ModList, all: &[InstalledCollection], slug: &str, on: bool) -> usize {
    let members: Vec<String> = removals(list, all, slug, &[])
        .into_iter()
        .map(|r| r.id)
        .collect();
    let targets = if on {
        members.clone()
    } else {
        switched(list, all, slug)
    };
    for m in &mut list.mods {
        if targets.contains(&m.id) {
            m.enabled = on;
        }
    }
    if on {
        return 0;
    }
    members
        .iter()
        .filter(|id| list.get(id).is_some_and(|m| m.enabled))
        .count()
}

#[cfg(test)]
mod tests;

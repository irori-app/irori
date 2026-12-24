//! Which mods each installed collection holds (`collections.json` beside
//! `mods.json`), and what removing one would take away from the others.

use std::collections::HashSet;
use std::path::PathBuf;

use anyhow::Result;
use irori_core::json_store;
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
        Some(r) => r
            .profile
            .clone()
            .unwrap_or_else(|| DEFAULT_PROFILE_ID.into()),
        None => list
            .active_profile
            .clone()
            .unwrap_or_else(|| DEFAULT_PROFILE_ID.into()),
    };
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

#[cfg(test)]
mod tests;

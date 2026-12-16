//! Merging imported favourites and manual categories into [`UserData`].

use std::collections::{BTreeMap, BTreeSet, HashMap};

use irori_core::GameId;

use crate::userdata::{UserData, UserDataService};

/// Counts produced by [`UserDataService::merge_collections_and_favourites`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CollectionMergeSummary {
    pub favourites_added: usize,
    pub collections_added: usize,
    pub collections_extended: usize,
    pub collections_skipped: usize,
}

/// Counts produced by [`UserDataService::remove_imported_collections_and_favourites`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CollectionRemoveSummary {
    pub favourites_removed: usize,
    pub collections_deleted: usize,
    pub collections_trimmed: usize,
}

impl UserDataService {
    /// Merge imported favourites (propagating across copy groups) and manual
    /// categories into user data in a single write, matching existing manual
    /// category names case-insensitively and skipping names already taken by a
    /// smart category.
    pub fn merge_collections_and_favourites(
        &self,
        favourites: &[GameId],
        collections: &BTreeMap<String, Vec<GameId>>,
    ) -> CollectionMergeSummary {
        let fav_groups: Vec<(String, Vec<String>)> = favourites
            .iter()
            .map(|id| (id.key(), self.keys_with_copies(std::slice::from_ref(id))))
            .collect();
        let mut summary = CollectionMergeSummary::default();
        self.update_if(None, |d| {
            let (next, changed) = apply_collections_and_favourites(d, &fav_groups, collections);
            summary = next;
            changed
        });
        summary
    }

    /// Safely remove previously imported Steam favourites and collection
    /// memberships in a single write: deletes a manual category only when
    /// removing the imported Steam games leaves it empty, preserving games
    /// from other stores or added manually in Irori.
    pub fn remove_imported_collections_and_favourites(
        &self,
        favourites: &[GameId],
        collections: &BTreeMap<String, Vec<GameId>>,
    ) -> CollectionRemoveSummary {
        let fav_groups: Vec<(String, Vec<String>)> = favourites
            .iter()
            .map(|id| (id.key(), self.keys_with_copies(std::slice::from_ref(id))))
            .collect();
        let mut summary = CollectionRemoveSummary::default();
        self.update_if(None, |d| {
            let (next, changed) = remove_collections_and_favourites(d, &fav_groups, collections);
            summary = next;
            changed
        });
        summary
    }
}

pub(crate) fn remove_collections_and_favourites(
    d: &mut UserData,
    fav_groups: &[(String, Vec<String>)],
    collections: &BTreeMap<String, Vec<GameId>>,
) -> (CollectionRemoveSummary, bool) {
    let mut summary = CollectionRemoveSummary::default();
    let mut changed = false;
    for (primary, keys) in fav_groups {
        if d.favourites.contains(primary) {
            summary.favourites_removed += 1;
        }
        for key in keys {
            if d.favourites.remove(key) {
                changed = true;
            }
        }
    }
    let manual_by_lower: HashMap<String, String> = d
        .categories
        .keys()
        .map(|name| (name.to_lowercase(), name.clone()))
        .collect();
    for (name, ids) in collections {
        let Some(existing) = manual_by_lower.get(&name.to_lowercase()).cloned() else {
            continue;
        };
        let remove_keys: BTreeSet<String> = ids.iter().map(GameId::key).collect();
        let Some(set) = d.categories.get_mut(&existing) else {
            continue;
        };
        let before = set.len();
        set.retain(|k| !remove_keys.contains(k));
        let empty = set.is_empty();
        if empty {
            d.categories.remove(&existing);
            d.category_looks.remove(&existing);
            summary.collections_deleted += 1;
            changed = true;
        } else if set.len() < before {
            summary.collections_trimmed += 1;
            changed = true;
        }
    }
    (summary, changed)
}

pub(crate) fn apply_collections_and_favourites(
    d: &mut UserData,
    fav_groups: &[(String, Vec<String>)],
    collections: &BTreeMap<String, Vec<GameId>>,
) -> (CollectionMergeSummary, bool) {
    let mut summary = CollectionMergeSummary::default();
    let mut changed = false;
    for (primary, keys) in fav_groups {
        if !d.favourites.contains(primary) {
            summary.favourites_added += 1;
        }
        for key in keys {
            if d.favourites.insert(key.clone()) {
                changed = true;
            }
        }
    }
    let smart_names: BTreeSet<String> = d
        .smart_categories
        .values()
        .map(|s| s.name.to_lowercase())
        .collect();
    let mut manual_by_lower: HashMap<String, String> = d
        .categories
        .keys()
        .map(|name| (name.to_lowercase(), name.clone()))
        .collect();
    for (name, ids) in collections {
        if ids.is_empty() {
            continue;
        }
        let lower = name.to_lowercase();
        if smart_names.contains(&lower) {
            summary.collections_skipped += 1;
            continue;
        }
        if let Some(existing) = manual_by_lower.get(&lower).cloned() {
            let entry = d.categories.entry(existing).or_default();
            let before = entry.len();
            entry.extend(ids.iter().map(GameId::key));
            if entry.len() > before {
                summary.collections_extended += 1;
                changed = true;
            }
        } else {
            let set: BTreeSet<String> = ids.iter().map(GameId::key).collect();
            d.categories.insert(name.clone(), set);
            manual_by_lower.insert(lower, name.clone());
            summary.collections_added += 1;
            changed = true;
        }
    }
    (summary, changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SmartCategory;
    use irori_core::Runner;

    #[test]
    fn merge_collections_and_favourites_is_copy_aware_case_insensitive_and_idempotent() {
        let mut d = UserData::default();
        d.categories
            .insert("RPG".into(), ["gog:1".to_string()].into());
        let smart: SmartCategory = serde_json::from_value(serde_json::json!({
            "name": "Short",
            "match": "all",
            "rules": [{"rule": "favourite"}],
            "leaveOut": []
        }))
        .unwrap();
        d.smart_categories.insert("s-1".into(), smart);

        let portal = GameId::new(Runner::Steam, "620");
        let hl = GameId::new(Runner::Steam, "70");
        let fav_groups = vec![(portal.key(), vec![portal.key(), "gog:620".to_string()])];
        let mut cols = BTreeMap::new();
        cols.insert("rpg".into(), vec![portal.clone()]);
        cols.insert("Co-op".into(), vec![portal.clone(), hl.clone()]);
        cols.insert("short".into(), vec![hl.clone()]);

        let (summary, changed) = apply_collections_and_favourites(&mut d, &fav_groups, &cols);
        assert!(changed);
        assert_eq!(
            summary,
            CollectionMergeSummary {
                favourites_added: 1,
                collections_added: 1,
                collections_extended: 1,
                collections_skipped: 1,
            }
        );
        assert!(d.favourites.contains("steam:620"));
        assert!(d.favourites.contains("gog:620"));
        assert!(d.categories["RPG"].contains("steam:620"));
        assert_eq!(d.categories["Co-op"].len(), 2);
        assert!(!d.categories.contains_key("short"));

        let (again, changed_again) = apply_collections_and_favourites(&mut d, &fav_groups, &cols);
        assert!(!changed_again);
        assert_eq!(again.favourites_added, 0);
        assert_eq!(again.collections_added, 0);
        assert_eq!(again.collections_extended, 0);
        assert_eq!(again.collections_skipped, 1);
    }

    #[test]
    fn remove_imported_trims_merged_categories_preserving_non_steam_and_deletes_empty() {
        let mut d = UserData::default();
        d.favourites.insert("steam:620".into());
        d.favourites.insert("gog:1".into());
        d.categories.insert(
            "RPG".into(),
            ["gog:1".to_string(), "steam:620".to_string()].into(),
        );
        d.categories
            .insert("SteamOnly".into(), ["steam:70".to_string()].into());

        let portal = GameId::new(Runner::Steam, "620");
        let hl = GameId::new(Runner::Steam, "70");
        let cols = BTreeMap::from([
            ("rpg".into(), vec![portal.clone()]),
            ("SteamOnly".into(), vec![hl]),
        ]);
        let fav_groups = vec![(portal.key(), vec![portal.key()])];
        let (summary, changed) = remove_collections_and_favourites(&mut d, &fav_groups, &cols);
        assert!(changed);
        assert_eq!(
            summary,
            CollectionRemoveSummary {
                favourites_removed: 1,
                collections_deleted: 1,
                collections_trimmed: 1,
            }
        );
        assert!(!d.favourites.contains("steam:620"));
        assert!(d.favourites.contains("gog:1"));
        assert_eq!(d.categories["RPG"], ["gog:1".to_string()].into());
        assert!(!d.categories.contains_key("SteamOnly"));
    }
}

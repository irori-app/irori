//! Unified tab-strip ordering and visibility helpers supporting both smart
//! (`TabKey::Collection`) and manual (`TabKey::ManualCollection`) collections.

use std::collections::BTreeSet;

use super::{SavedViews, TabKey};

/// Every collection tab (smart and manual) in the user's canonical category
/// order (pinned first, then by name).
pub fn all_collection_tabs(user: &irori_services::UserData) -> Vec<TabKey> {
    user.categories_in_order()
        .into_iter()
        .map(|(cat, _)| match cat {
            irori_services::CategoryRef::Smart(id) => TabKey::Collection(id),
            irori_services::CategoryRef::Manual(name) => TabKey::ManualCollection(name),
        })
        .collect()
}

impl SavedViews {
    /// Resolve every tab in the top strip (presets, smart collections, and
    /// manual collections) into a deterministic list, preserving saved order
    /// and placing newly discovered collections right after `Favorites`.
    pub fn resolved_tabs_all(&self, collections: &[TabKey]) -> Vec<TabKey> {
        let mut valid: BTreeSet<TabKey> = [
            TabKey::All,
            TabKey::Installed,
            TabKey::Favorites,
            TabKey::RecentlyAdded,
        ]
        .into_iter()
        .collect();
        for key in collections {
            valid.insert(key.clone());
        }

        let mut out = Vec::with_capacity(valid.len());
        let mut seen = BTreeSet::new();
        for key in &self.tab_order {
            if valid.contains(key) && seen.insert(key.clone()) {
                out.push(key.clone());
            }
        }
        for preset in [
            TabKey::All,
            TabKey::Installed,
            TabKey::Favorites,
            TabKey::RecentlyAdded,
        ] {
            if seen.insert(preset.clone()) {
                out.push(preset);
            }
        }
        for key in collections {
            if seen.insert(key.clone()) {
                if let Some(fav_ix) = out.iter().position(|t| *t == TabKey::Favorites) {
                    let mut insert_at = fav_ix + 1;
                    while matches!(
                        out.get(insert_at),
                        Some(TabKey::Collection(_) | TabKey::ManualCollection(_))
                    ) {
                        insert_at += 1;
                    }
                    out.insert(insert_at, key.clone());
                } else {
                    out.push(key.clone());
                }
            }
        }
        out
    }

    pub fn visible_tabs_all(&self, collections: &[TabKey]) -> Vec<TabKey> {
        let vis: Vec<TabKey> = self
            .resolved_tabs_all(collections)
            .into_iter()
            .filter(|k| !self.is_tab_hidden(k))
            .collect();
        if vis.is_empty() {
            vec![TabKey::All]
        } else {
            vis
        }
    }

    pub fn set_tab_hidden_all(
        &mut self,
        key: &TabKey,
        hidden: bool,
        collections: &[TabKey],
    ) -> bool {
        if hidden {
            if !self.hidden_tabs.contains(key) && self.visible_tabs_all(collections).len() <= 1 {
                return false;
            }
            self.hidden_tabs.insert(key.clone())
        } else {
            self.hidden_tabs.remove(key)
        }
    }

    pub fn move_tab_all(&mut self, from: &TabKey, to: &TabKey, collections: &[TabKey]) -> bool {
        if from == to {
            return false;
        }
        let mut order = self.resolved_tabs_all(collections);
        let Some(from_ix) = order.iter().position(|k| k == from) else {
            return false;
        };
        let Some(to_ix) = order.iter().position(|k| k == to) else {
            return false;
        };
        let moved = order.remove(from_ix);
        order.insert(to_ix, moved);
        self.tab_order = order;
        true
    }

    pub fn shift_tab_all(&mut self, key: &TabKey, by: isize, collections: &[TabKey]) -> bool {
        let mut order = self.resolved_tabs_all(collections);
        let Some(from) = order.iter().position(|k| k == key) else {
            return false;
        };
        let to = from as isize + by;
        if to < 0 || to as usize >= order.len() {
            return false;
        }
        let moved = order.remove(from);
        order.insert(to as usize, moved);
        self.tab_order = order;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chips::{active_tab_for_collections, manual_collection_filter};

    #[test]
    fn manual_collections_appear_after_favorites_and_match_active_tab() {
        let mut views = SavedViews::default();
        let cols = vec![
            TabKey::Collection("smart-1".into()),
            TabKey::ManualCollection("Steam RPG".into()),
        ];
        let tabs = views.resolved_tabs_all(&cols);
        assert_eq!(
            tabs,
            vec![
                TabKey::All,
                TabKey::Installed,
                TabKey::Favorites,
                TabKey::Collection("smart-1".into()),
                TabKey::ManualCollection("Steam RPG".into()),
                TabKey::RecentlyAdded,
            ]
        );
        let filter = manual_collection_filter("Steam RPG");
        assert_eq!(
            active_tab_for_collections(&filter, None, &cols),
            Some(TabKey::ManualCollection("Steam RPG".into()))
        );
        assert!(views.set_tab_hidden_all(
            &TabKey::ManualCollection("Steam RPG".into()),
            true,
            &cols
        ));
        assert!(
            !views
                .visible_tabs_all(&cols)
                .contains(&TabKey::ManualCollection("Steam RPG".into()))
        );
    }
}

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
        self.resolved_tabs_with_emulated(collections, false)
    }

    /// Resolve every tab in the top strip, optionally including the built-in
    /// `Emulated` preset when emulated games are present or being viewed.
    /// When `TabKey::Emulated` is included and has no saved slot in `tab_order`
    /// yet, it defaults to right before `RecentlyAdded` (or at the end).
    pub fn resolved_tabs_with_emulated(
        &self,
        collections: &[TabKey],
        include_emulated: bool,
    ) -> Vec<TabKey> {
        let mut valid: BTreeSet<TabKey> = [
            TabKey::All,
            TabKey::Installed,
            TabKey::Favorites,
            TabKey::RecentlyAdded,
        ]
        .into_iter()
        .collect();
        if include_emulated {
            valid.insert(TabKey::Emulated);
        }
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
        if include_emulated && seen.insert(TabKey::Emulated) {
            if let Some(recent_ix) = out.iter().position(|t| *t == TabKey::RecentlyAdded) {
                out.insert(recent_ix, TabKey::Emulated);
            } else {
                out.push(TabKey::Emulated);
            }
        }
        out
    }

    pub fn visible_tabs_all(&self, collections: &[TabKey]) -> Vec<TabKey> {
        self.visible_tabs_with_emulated(collections, false)
    }

    pub fn visible_tabs_with_emulated(
        &self,
        collections: &[TabKey],
        include_emulated: bool,
    ) -> Vec<TabKey> {
        let vis: Vec<TabKey> = self
            .resolved_tabs_with_emulated(collections, include_emulated)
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
        self.set_tab_hidden_with_emulated(key, hidden, collections, false)
    }

    pub fn set_tab_hidden_with_emulated(
        &mut self,
        key: &TabKey,
        hidden: bool,
        collections: &[TabKey],
        include_emulated: bool,
    ) -> bool {
        if hidden {
            if !self.hidden_tabs.contains(key)
                && self
                    .visible_tabs_with_emulated(collections, include_emulated)
                    .len()
                    <= 1
            {
                return false;
            }
            self.hidden_tabs.insert(key.clone())
        } else {
            self.hidden_tabs.remove(key)
        }
    }

    pub fn move_tab_all(&mut self, from: &TabKey, to: &TabKey, collections: &[TabKey]) -> bool {
        self.move_tab_with_emulated(from, to, collections, false)
    }

    pub fn move_tab_with_emulated(
        &mut self,
        from: &TabKey,
        to: &TabKey,
        collections: &[TabKey],
        include_emulated: bool,
    ) -> bool {
        if from == to {
            return false;
        }
        let with_emulated = include_emulated
            || *from == TabKey::Emulated
            || *to == TabKey::Emulated
            || self.tab_order.contains(&TabKey::Emulated);
        let mut order = self.resolved_tabs_with_emulated(collections, with_emulated);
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
        self.shift_tab_with_emulated(key, by, collections, false)
    }

    pub fn shift_tab_with_emulated(
        &mut self,
        key: &TabKey,
        by: isize,
        collections: &[TabKey],
        include_emulated: bool,
    ) -> bool {
        let with_emulated = include_emulated || *key == TabKey::Emulated;
        let mut order = self.resolved_tabs_with_emulated(collections, with_emulated);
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
#[path = "manual_tabs_tests.rs"]
mod tests;

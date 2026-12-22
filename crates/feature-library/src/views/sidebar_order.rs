//! Unified custom ordering for pinned sidebar entries (built-in library presets,
//! smart collections, and manual collections mixed together).

use std::collections::BTreeSet;

use super::{SavedViews, TabKey};

impl SavedViews {
    /// Resolve all currently pinned sidebar items into display order: entries
    /// listed in [`Self::pinned_sidebar_order`] keep their saved slots, while
    /// newly pinned presets and categories append in their default order
    /// (`pinned_presets` first, then `pinned_categories`).
    pub fn resolved_sidebar_pins(&self, pinned_categories: &[TabKey]) -> Vec<TabKey> {
        let mut valid: BTreeSet<TabKey> = self.pinned_presets.iter().cloned().collect();
        for key in pinned_categories {
            valid.insert(key.clone());
        }

        let mut out = Vec::with_capacity(valid.len());
        let mut seen = BTreeSet::new();
        for key in &self.pinned_sidebar_order {
            if valid.contains(key) && seen.insert(key.clone()) {
                out.push(key.clone());
            }
        }
        for key in &self.pinned_presets {
            if seen.insert(key.clone()) {
                out.push(key.clone());
            }
        }
        for key in pinned_categories {
            if seen.insert(key.clone()) {
                out.push(key.clone());
            }
        }
        out
    }

    /// Move pinned sidebar entry `from` to `to`'s slot in the unified sidebar
    /// order. Returns `true` when the order changed.
    pub fn move_sidebar_pin(
        &mut self,
        from: &TabKey,
        to: &TabKey,
        pinned_categories: &[TabKey],
    ) -> bool {
        if from == to {
            return false;
        }
        let mut order = self.resolved_sidebar_pins(pinned_categories);
        let Some(from_ix) = order.iter().position(|k| k == from) else {
            return false;
        };
        let Some(to_ix) = order.iter().position(|k| k == to) else {
            return false;
        };
        if from_ix == to_ix {
            return false;
        }
        let moved = order.remove(from_ix);
        order.insert(to_ix, moved);
        self.pinned_sidebar_order = order;
        true
    }

    /// Append a newly pinned item to `pinned_sidebar_order` if the user has
    /// already customized the order, so it lands at the end instead of ahead
    /// of reordered items.
    pub fn append_sidebar_pin(&mut self, key: &TabKey) -> bool {
        if self.pinned_sidebar_order.is_empty() || self.pinned_sidebar_order.contains(key) {
            return false;
        }
        self.pinned_sidebar_order.push(key.clone());
        true
    }

    /// Drop an unpinned or deleted item from `pinned_sidebar_order`.
    pub fn remove_sidebar_pin(&mut self, key: &TabKey) -> bool {
        let before = self.pinned_sidebar_order.len();
        self.pinned_sidebar_order.retain(|k| k != key);
        self.pinned_sidebar_order.len() != before
    }

    /// Keep a renamed manual collection in its custom sidebar slot.
    pub fn rename_manual_sidebar_pin(&mut self, from: &str, to: &str) -> bool {
        if from == to {
            return false;
        }
        let old_key = TabKey::ManualCollection(from.to_owned());
        let new_key = TabKey::ManualCollection(to.to_owned());
        if !self.pinned_sidebar_order.contains(&old_key) {
            return false;
        }
        self.pinned_sidebar_order.retain(|k| k != &new_key);
        if let Some(slot) = self
            .pinned_sidebar_order
            .iter_mut()
            .find(|k| **k == old_key)
        {
            *slot = new_key;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_order_preserves_presets_then_categories_and_omits_json_field() {
        let mut views = SavedViews::default();
        views.set_preset_pinned(&TabKey::Installed, true);
        views.set_preset_pinned(&TabKey::Favorites, true);
        let cats = vec![
            TabKey::ManualCollection("Co-op".into()),
            TabKey::Collection("smart-1".into()),
        ];

        assert_eq!(
            views.resolved_sidebar_pins(&cats),
            vec![
                TabKey::Installed,
                TabKey::Favorites,
                TabKey::ManualCollection("Co-op".into()),
                TabKey::Collection("smart-1".into()),
            ]
        );
        let raw = serde_json::to_value(&views).unwrap();
        assert!(raw.get("pinnedSidebarOrder").is_none());
    }

    #[test]
    fn move_sidebar_pin_mixes_presets_and_collections_and_survives_rename_and_unpin() {
        let mut views = SavedViews::default();
        views.set_preset_pinned(&TabKey::Installed, true);
        views.set_preset_pinned(&TabKey::Favorites, true);
        let coop = TabKey::ManualCollection("Co-op".into());
        let smart = TabKey::Collection("smart-1".into());
        let cats = vec![coop.clone(), smart.clone()];

        // Move smart collection ahead of Installed preset.
        assert!(views.move_sidebar_pin(&smart, &TabKey::Installed, &cats));
        assert_eq!(
            views.resolved_sidebar_pins(&cats),
            vec![
                smart.clone(),
                TabKey::Installed,
                TabKey::Favorites,
                coop.clone()
            ]
        );

        // Move Installed preset after Co-op (to the end).
        assert!(views.move_sidebar_pin(&TabKey::Installed, &coop, &cats));
        assert_eq!(
            views.resolved_sidebar_pins(&cats),
            vec![
                smart.clone(),
                TabKey::Favorites,
                coop.clone(),
                TabKey::Installed
            ]
        );

        // Moving onto self or an unpinned entry is a no-op.
        assert!(!views.move_sidebar_pin(&smart, &smart, &cats));
        assert!(!views.move_sidebar_pin(&TabKey::All, &smart, &cats));

        // Renaming a manual collection keeps its slot.
        assert!(views.rename_manual_sidebar_pin("Co-op", "Couch Co-op"));
        let renamed_coop = TabKey::ManualCollection("Couch Co-op".into());
        let cats_after_rename = vec![renamed_coop.clone(), smart.clone()];
        assert_eq!(
            views.resolved_sidebar_pins(&cats_after_rename),
            vec![
                smart.clone(),
                TabKey::Favorites,
                renamed_coop.clone(),
                TabKey::Installed,
            ]
        );

        // Newly pinned preset appends to the end of custom order.
        assert!(views.set_preset_pinned(&TabKey::All, true));
        assert_eq!(
            views.resolved_sidebar_pins(&cats_after_rename),
            vec![
                smart.clone(),
                TabKey::Favorites,
                renamed_coop.clone(),
                TabKey::Installed,
                TabKey::All,
            ]
        );

        // Unpinning a preset removes it from custom order cleanly.
        assert!(views.set_preset_pinned(&TabKey::Favorites, false));
        assert_eq!(
            views.resolved_sidebar_pins(&cats_after_rename),
            vec![smart, renamed_coop, TabKey::Installed, TabKey::All,]
        );
    }
}

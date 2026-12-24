//! Headless catalog multi-selection state for `Stores > Mods`.
//!
//! Kept outside the GPUI entity so eligibility, range picks, caps, and filter
//! pruning are unit-tested deterministically without opening a window.

use std::collections::HashSet;

use irori_services_mods::{ModStoreAction, ModStoreCard};

/// Maximum number of mods allowed in a single batch install.
pub(super) const MAX_BULK_ITEMS: usize = 50;

/// Why a catalog card cannot be added to a bulk install batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SkipReason {
    /// Already installed and no newer version is detected.
    UpToDate,
    /// Free Nexus Mods account requires clicking download inside Irori's Nexus window.
    NexusBrowser,
    /// Steam Workshop item is already subscribed.
    WorkshopSubscribed,
}

/// Return `Some(reason)` when `card` cannot be included in a batch install.
pub(super) fn card_skip_reason(card: &ModStoreCard) -> Option<SkipReason> {
    if matches!(card.action, ModStoreAction::SteamWorkshopSubscribe { .. }) {
        return card
            .installed_mod_id
            .is_some()
            .then_some(SkipReason::WorkshopSubscribed);
    }
    if matches!(card.action, ModStoreAction::NexusBrowser { .. }) {
        return Some(SkipReason::NexusBrowser);
    }
    if card.installed_mod_id.is_some() && !card.has_update {
        return Some(SkipReason::UpToDate);
    }
    None
}

/// Whether `card` can be picked for bulk installation.
pub(super) fn is_card_eligible(card: &ModStoreCard) -> bool {
    card_skip_reason(card).is_none()
}

/// Result of a selection mutation (`toggle`, `extend_to`, or `select_all`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SelectOutcome {
    pub changed: bool,
    pub capped: bool,
}

/// Catalog cards picked for bulk installation.
#[derive(Debug, Default)]
pub(super) struct CardSelection {
    active: bool,
    picked: HashSet<String>,
    anchor: Option<String>,
}

impl CardSelection {
    pub(super) fn is_active(&self) -> bool {
        self.active
    }

    pub(super) fn start(&mut self) {
        self.active = true;
    }

    pub(super) fn end(&mut self) {
        self.active = false;
        self.picked.clear();
        self.anchor = None;
    }

    pub(super) fn clear(&mut self) {
        self.picked.clear();
        self.anchor = None;
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        self.picked.contains(id)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.picked.len()
    }

    /// Count how many shown cards are eligible for bulk installation.
    pub(super) fn eligible_count(&self, order: &[ModStoreCard]) -> usize {
        order.iter().filter(|c| is_card_eligible(c)).count()
    }

    /// Whether every eligible visible card is picked (or the batch cap is full).
    pub(super) fn all_eligible_selected(&self, order: &[ModStoreCard]) -> bool {
        let eligible = self.eligible_count(order);
        if eligible == 0 {
            return false;
        }
        let target = eligible.min(MAX_BULK_ITEMS);
        let selected_visible = order
            .iter()
            .filter(|c| is_card_eligible(c) && self.picked.contains(&c.id))
            .count();
        selected_visible >= target
    }

    /// Toggle one card if it is eligible. Enters selection mode on eligible pick.
    pub(super) fn toggle(&mut self, id: &str, order: &[ModStoreCard]) -> SelectOutcome {
        let Some(card) = order.iter().find(|c| c.id == id) else {
            return SelectOutcome::default();
        };
        if !is_card_eligible(card) {
            return SelectOutcome::default();
        }
        self.active = true;
        if self.picked.remove(id) {
            self.anchor = Some(id.to_string());
            return SelectOutcome {
                changed: true,
                capped: false,
            };
        }
        if self.picked.len() >= MAX_BULK_ITEMS {
            return SelectOutcome {
                changed: false,
                capped: true,
            };
        }
        self.picked.insert(id.to_string());
        self.anchor = Some(id.to_string());
        SelectOutcome {
            changed: true,
            capped: false,
        }
    }

    /// Shift-click range selection from anchor to `id`, skipping ineligible cards
    /// and stopping once `MAX_BULK_ITEMS` is reached.
    pub(super) fn extend_to(&mut self, id: &str, order: &[ModStoreCard]) -> SelectOutcome {
        let Some(target_ix) = order.iter().position(|c| c.id == id) else {
            return SelectOutcome::default();
        };
        let Some(target) = order.get(target_ix) else {
            return SelectOutcome::default();
        };
        if !is_card_eligible(target) {
            return SelectOutcome::default();
        }
        let Some(anchor_ix) = self
            .anchor
            .as_deref()
            .and_then(|a| order.iter().position(|c| c.id == a))
        else {
            return self.toggle(id, order);
        };
        self.active = true;
        let (lo, hi) = (anchor_ix.min(target_ix), anchor_ix.max(target_ix));
        let mut changed = false;
        let mut capped = false;
        if let Some(slice) = order.get(lo..=hi) {
            for card in slice.iter().filter(|c| is_card_eligible(c)) {
                if self.picked.contains(&card.id) {
                    continue;
                }
                if self.picked.len() >= MAX_BULK_ITEMS {
                    capped = true;
                    break;
                }
                self.picked.insert(card.id.clone());
                changed = true;
            }
        }
        self.anchor = Some(id.to_string());
        SelectOutcome { changed, capped }
    }

    /// Select all eligible visible cards up to `MAX_BULK_ITEMS`.
    pub(super) fn select_all(&mut self, order: &[ModStoreCard]) -> SelectOutcome {
        self.active = true;
        let mut changed = false;
        let mut capped = false;
        for card in order.iter().filter(|c| is_card_eligible(c)) {
            if self.picked.contains(&card.id) {
                continue;
            }
            if self.picked.len() >= MAX_BULK_ITEMS {
                capped = true;
                break;
            }
            self.picked.insert(card.id.clone());
            changed = true;
        }
        SelectOutcome { changed, capped }
    }

    /// Drop picks that are no longer visible or no longer eligible (e.g. after
    /// filtering, searching, or an install finishing). Preserves picks on Load more.
    pub(super) fn keep_shown(&mut self, order: &[ModStoreCard]) {
        if self.picked.is_empty() {
            return;
        }
        let eligible_ids: HashSet<&str> = order
            .iter()
            .filter(|c| is_card_eligible(c))
            .map(|c| c.id.as_str())
            .collect();
        self.picked.retain(|id| eligible_ids.contains(id.as_str()));
        if let Some(anchor) = &self.anchor
            && !eligible_ids.contains(anchor.as_str())
        {
            self.anchor = None;
        }
    }

    /// Return the picked eligible cards in display order.
    pub(super) fn picked(&self, order: &[ModStoreCard]) -> Vec<ModStoreCard> {
        order
            .iter()
            .filter(|c| is_card_eligible(c) && self.picked.contains(&c.id))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use irori_services_mods::StoreModProviderKind;

    use super::*;

    fn card(id: &str, action: ModStoreAction, installed: bool, has_update: bool) -> ModStoreCard {
        ModStoreCard {
            id: id.into(),
            provider: StoreModProviderKind::Thunderstore,
            name: id.into(),
            author: "author".into(),
            version: Some("1.0.0".into()),
            summary: String::new(),
            icon_url: None,
            page_url: None,
            downloads: 100,
            likes: 10,
            updated_at: None,
            categories: Vec::new(),
            dependencies: Vec::new(),
            installed_mod_id: installed.then(|| id.into()),
            installed_version: installed.then(|| "0.9.0".into()),
            has_update,
            action,
        }
    }

    fn ts_action(name: &str) -> ModStoreAction {
        ModStoreAction::DirectThunderstore {
            community: "repo".into(),
            namespace: "ns".into(),
            name: name.into(),
            version: "1.0.0".into(),
            dep_count: 0,
        }
    }

    #[test]
    fn eligibility_skips_up_to_date_nexus_free_and_subscribed_workshop() {
        let new_ts = card("a", ts_action("a"), false, false);
        let upd_ts = card("b", ts_action("b"), true, true);
        let done_ts = card("c", ts_action("c"), true, false);
        let nx_free = card(
            "d",
            ModStoreAction::NexusBrowser {
                domain: "skyrim".into(),
                mod_id: 1,
                files_url: "https://nexusmods.com".into(),
            },
            false,
            false,
        );
        let ws_sub = card(
            "e",
            ModStoreAction::SteamWorkshopSubscribe {
                app_id: 1,
                published_file_id: 2,
            },
            true,
            false,
        );
        let ws_new = card(
            "f",
            ModStoreAction::SteamWorkshopSubscribe {
                app_id: 1,
                published_file_id: 3,
            },
            false,
            false,
        );

        assert_eq!(card_skip_reason(&new_ts), None);
        assert_eq!(card_skip_reason(&upd_ts), None);
        assert_eq!(card_skip_reason(&done_ts), Some(SkipReason::UpToDate));
        assert_eq!(card_skip_reason(&nx_free), Some(SkipReason::NexusBrowser));
        assert_eq!(
            card_skip_reason(&ws_sub),
            Some(SkipReason::WorkshopSubscribed)
        );
        assert_eq!(card_skip_reason(&ws_new), None);
    }

    #[test]
    fn range_select_skips_ineligible_and_preserves_display_order() {
        let cards = vec![
            card("m1", ts_action("m1"), false, false),
            card("m2", ts_action("m2"), true, false), // UpToDate
            card("m3", ts_action("m3"), true, true),  // Update
            card("m4", ts_action("m4"), false, false),
        ];
        let mut sel = CardSelection::default();
        assert!(sel.toggle("m1", &cards).changed);
        assert!(sel.extend_to("m4", &cards).changed);
        let ids: Vec<String> = sel.picked(&cards).into_iter().map(|c| c.id).collect();
        assert_eq!(ids, vec!["m1", "m3", "m4"]);
        assert!(sel.all_eligible_selected(&cards));
    }

    #[test]
    fn select_all_enforces_cap_and_keep_shown_prunes_filtered_items() {
        let cards: Vec<ModStoreCard> = (0..60)
            .map(|i| card(&format!("m{i}"), ts_action(&format!("m{i}")), false, false))
            .collect();
        let mut sel = CardSelection::default();
        let out = sel.select_all(&cards);
        assert!(out.changed);
        assert!(out.capped);
        assert_eq!(sel.len(), MAX_BULK_ITEMS);
        assert!(sel.all_eligible_selected(&cards));

        // Load more appends cards without dropping existing picks.
        let mut expanded = cards.clone();
        expanded.push(card("m60", ts_action("m60"), false, false));
        sel.keep_shown(&expanded);
        assert_eq!(sel.len(), MAX_BULK_ITEMS);

        // Narrowing filter drops hidden items.
        sel.keep_shown(&cards[..3]);
        assert_eq!(sel.len(), 3);
    }
}

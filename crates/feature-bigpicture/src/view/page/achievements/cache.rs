//! Cached row layout and summary counts for the Big Picture Achievements tab.
//!
//! Filtering, sorting, rarity-tier counting, and set grouping run outside
//! `Render::render`, keyed by `(list_rev, list_ptr, list_len, filter)` so
//! frame draws only index precomputed rows inside `v_virtual_list`.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Hsla, Pixels, SharedString, Size, px, size};
use irori_core::achievement_sets::{SetProgress, sets};
use irori_core::util::{parse_rfc3339, sort_by};
use irori_core::{Achievement, AchievementGroup};
use irori_ui::i18n::t;

use crate::view::{AchievementFilter, AchievementSort, Colors};

/// Height of one achievement row, in rem.
pub(crate) const ACH_ROW_REMS: f32 = 4.65;
/// Height of a set heading row, in rem.
pub(crate) const ACH_SET_REMS: f32 = 2.65;

/// Global unlock rarity tier, matching console trophy tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RarityTier {
    UltraRare,
    Rare,
    Uncommon,
    Common,
}

impl RarityTier {
    pub(crate) const ALL: [Self; 4] = [Self::UltraRare, Self::Rare, Self::Uncommon, Self::Common];

    pub fn classify(rarity_pct: f32) -> Self {
        if rarity_pct > 0.0 && rarity_pct < 10.0 {
            Self::UltraRare
        } else if rarity_pct > 0.0 && rarity_pct < 25.0 {
            Self::Rare
        } else if rarity_pct > 0.0 && rarity_pct < 50.0 {
            Self::Uncommon
        } else {
            Self::Common
        }
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::UltraRare => "bigpicture.ach.rarity_ultra_rare",
            Self::Rare => "bigpicture.ach.rarity_rare",
            Self::Uncommon => "bigpicture.ach.rarity_uncommon",
            Self::Common => "bigpicture.ach.rarity_common",
        })
    }

    pub fn color(self, c: Colors) -> Hsla {
        match self {
            Self::UltraRare => c.yellow,
            Self::Rare => c.primary,
            Self::Uncommon => c.info,
            Self::Common => c.muted_foreground,
        }
    }
}

/// Compute `(unlocked, total)` counts for each [`RarityTier`].
pub(crate) fn rarity_tier_counts(list: &[Achievement]) -> [(RarityTier, usize, usize); 4] {
    let mut counts = [
        (RarityTier::UltraRare, 0usize, 0usize),
        (RarityTier::Rare, 0usize, 0usize),
        (RarityTier::Uncommon, 0usize, 0usize),
        (RarityTier::Common, 0usize, 0usize),
    ];
    for a in list {
        let slot = match RarityTier::classify(a.rarity) {
            RarityTier::UltraRare => &mut counts[0],
            RarityTier::Rare => &mut counts[1],
            RarityTier::Uncommon => &mut counts[2],
            RarityTier::Common => &mut counts[3],
        };
        slot.2 += 1;
        if a.is_unlocked() {
            slot.1 += 1;
        }
    }
    counts
}

/// One row inside the virtualized Big Picture Achievements list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AchRow {
    /// Heading of an achievement set (index into [`AchCache::sets`]).
    Set(usize),
    /// Focusable achievement row (`item_ix` is the 0-based gamepad index,
    /// `ach_ix` indexes into `PageExtras::achievement_list`).
    Item { item_ix: usize, ach_ix: usize },
}

/// Filter and sort achievement indices according to `filter`, optional `rarity`, and `sort`.
pub(crate) fn filtered_indices(
    list: &[Achievement],
    filter: AchievementFilter,
    rarity: Option<RarityTier>,
    sort: AchievementSort,
) -> Vec<usize> {
    let mut indices: Vec<usize> = list
        .iter()
        .enumerate()
        .filter(|(_, a)| match filter {
            AchievementFilter::All => true,
            AchievementFilter::Unlocked => a.is_unlocked(),
            AchievementFilter::Locked => !a.is_unlocked(),
        })
        .filter(|(_, a)| rarity.is_none_or(|tier| RarityTier::classify(a.rarity) == tier))
        .map(|(ix, _)| ix)
        .collect();
    let rarity_asc_key = |r: f32| if r > 0.0 { r } else { f32::INFINITY };
    sort_by(&mut indices, |&ia, &ib| {
        let Some(a) = list.get(ia) else {
            return std::cmp::Ordering::Equal;
        };
        let Some(b) = list.get(ib) else {
            return std::cmp::Ordering::Equal;
        };
        let by_name = || {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        };
        match sort {
            AchievementSort::Suggested => b
                .is_unlocked()
                .cmp(&a.is_unlocked())
                .then_with(|| {
                    if a.is_unlocked() {
                        let ta = a.unlock_time().and_then(parse_rfc3339).unwrap_or(i64::MIN);
                        let tb = b.unlock_time().and_then(parse_rfc3339).unwrap_or(i64::MIN);
                        tb.cmp(&ta)
                    } else {
                        b.rarity.total_cmp(&a.rarity)
                    }
                })
                .then_with(by_name),
            AchievementSort::Rarest => rarity_asc_key(a.rarity)
                .total_cmp(&rarity_asc_key(b.rarity))
                .then_with(|| b.is_unlocked().cmp(&a.is_unlocked()))
                .then_with(by_name),
            AchievementSort::Common => b
                .rarity
                .total_cmp(&a.rarity)
                .then_with(|| b.is_unlocked().cmp(&a.is_unlocked()))
                .then_with(by_name),
            AchievementSort::Points => b
                .points
                .cmp(&a.points)
                .then_with(|| b.true_points.cmp(&a.true_points))
                .then_with(|| b.is_unlocked().cmp(&a.is_unlocked()))
                .then_with(by_name),
            AchievementSort::Name => by_name(),
        }
    });
    indices
}

/// Build virtualized rows (interleaving set headings when `sets` is non-empty)
/// and the `item_ix -> (row_ix, ach_ix)` lookup table.
pub(crate) fn build_rows(
    list: &[Achievement],
    set_list: &[SetProgress],
    filter: AchievementFilter,
    rarity: Option<RarityTier>,
    sort: AchievementSort,
) -> (Vec<AchRow>, Vec<(usize, usize)>) {
    let order = filtered_indices(list, filter, rarity, sort);
    if set_list.is_empty() {
        let mut rows = Vec::with_capacity(order.len());
        let mut items = Vec::with_capacity(order.len());
        for (item_ix, ach_ix) in order.into_iter().enumerate() {
            rows.push(AchRow::Item { item_ix, ach_ix });
            items.push((item_ix, ach_ix));
        }
        return (rows, items);
    }

    let set_of: HashMap<Option<&AchievementGroup>, usize> = set_list
        .iter()
        .enumerate()
        .map(|(ix, s)| (s.group.as_ref(), ix))
        .collect();
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); set_list.len()];
    for ach_ix in order {
        let group = list.get(ach_ix).and_then(|a| a.group.as_ref());
        if let Some(&set_ix) = set_of.get(&group)
            && let Some(bucket) = buckets.get_mut(set_ix)
        {
            bucket.push(ach_ix);
        }
    }

    let mut rows = Vec::with_capacity(list.len() + set_list.len());
    let mut items = Vec::with_capacity(list.len());
    for (set_ix, bucket) in buckets.into_iter().enumerate() {
        if bucket.is_empty() {
            continue;
        }
        rows.push(AchRow::Set(set_ix));
        for ach_ix in bucket {
            let item_ix = items.len();
            let row_ix = rows.len();
            rows.push(AchRow::Item { item_ix, ach_ix });
            items.push((row_ix, ach_ix));
        }
    }
    (rows, items)
}

/// Precomputed rows, set headings, summary stats, and `v_virtual_list` sizes.
#[derive(Debug)]
pub(crate) struct AchCache {
    rev: u64,
    list_ptr: usize,
    list_len: usize,
    filter: Option<AchievementFilter>,
    rarity: Option<Option<RarityTier>>,
    sort: Option<AchievementSort>,
    pub(crate) total_count: usize,
    pub(crate) unlocked_count: usize,
    pub(crate) hardcore_count: usize,
    pub(crate) points_unlocked: u64,
    pub(crate) points_total: u64,
    pub(crate) rarity_counts: [(RarityTier, usize, usize); 4],
    pub(crate) sets: Rc<Vec<SetProgress>>,
    pub(crate) rows: Rc<Vec<AchRow>>,
    /// Maps focusable `item_ix` -> `(row_ix_in_virtual_list, ach_ix_in_source_list)`.
    items: Vec<(usize, usize)>,
    sizes_rem: Pixels,
    pub(crate) sizes: Rc<Vec<Size<Pixels>>>,
}

impl Default for AchCache {
    fn default() -> Self {
        Self {
            rev: 0,
            list_ptr: 0,
            list_len: 0,
            filter: None,
            rarity: None,
            sort: None,
            total_count: 0,
            unlocked_count: 0,
            hardcore_count: 0,
            points_unlocked: 0,
            points_total: 0,
            rarity_counts: [
                (RarityTier::UltraRare, 0, 0),
                (RarityTier::Rare, 0, 0),
                (RarityTier::Uncommon, 0, 0),
                (RarityTier::Common, 0, 0),
            ],
            sets: Rc::default(),
            rows: Rc::default(),
            items: Vec::new(),
            sizes_rem: px(0.),
            sizes: Rc::default(),
        }
    }
}

impl AchCache {
    /// Recompute cached rows and summary counts only when the list, filter, rarity, or sort changed.
    pub(crate) fn sync(
        &mut self,
        rev: u64,
        list: Option<&Arc<Vec<Achievement>>>,
        filter: AchievementFilter,
        rarity: Option<RarityTier>,
        sort: AchievementSort,
    ) {
        let (ptr, len) = match list {
            Some(arc) => (Arc::as_ptr(arc) as usize, arc.len()),
            None => (0, 0),
        };
        if self.rev == rev
            && self.list_ptr == ptr
            && self.list_len == len
            && self.filter == Some(filter)
            && self.rarity == Some(rarity)
            && self.sort == Some(sort)
        {
            return;
        }
        let list_changed = self.rev != rev || self.list_ptr != ptr || self.list_len != len;
        self.rev = rev;
        self.list_ptr = ptr;
        self.list_len = len;
        self.filter = Some(filter);
        self.rarity = Some(rarity);
        self.sort = Some(sort);
        self.sizes_rem = px(0.);

        let Some(slice) = list.map(|arc| arc.as_slice()).filter(|s| !s.is_empty()) else {
            self.total_count = 0;
            self.unlocked_count = 0;
            self.hardcore_count = 0;
            self.points_unlocked = 0;
            self.points_total = 0;
            self.rarity_counts = [
                (RarityTier::UltraRare, 0, 0),
                (RarityTier::Rare, 0, 0),
                (RarityTier::Uncommon, 0, 0),
                (RarityTier::Common, 0, 0),
            ];
            self.sets = Rc::default();
            self.rows = Rc::default();
            self.items.clear();
            self.sizes = Rc::default();
            return;
        };

        if list_changed {
            self.total_count = slice.len();
            self.unlocked_count = slice.iter().filter(|a| a.is_unlocked()).count();
            self.hardcore_count = slice
                .iter()
                .filter(|a| a.hardcore_unlocked_at.is_some())
                .count();
            self.points_total = slice.iter().map(|a| u64::from(a.points)).sum();
            self.points_unlocked = slice
                .iter()
                .filter(|a| a.is_unlocked())
                .map(|a| u64::from(a.points))
                .sum();
            self.rarity_counts = rarity_tier_counts(slice);
            self.sets = Rc::new(sets(slice));
        }

        let (rows, items) = build_rows(slice, &self.sets, filter, rarity, sort);
        self.rows = Rc::new(rows);
        self.items = items;
    }

    /// Recompute row pixel heights only when `rem` or row count changed.
    pub(crate) fn ensure_sizes(&mut self, rem: Pixels) {
        if self.sizes_rem == rem && self.sizes.len() == self.rows.len() {
            return;
        }
        self.sizes_rem = rem;
        self.sizes = Rc::new(
            self.rows
                .iter()
                .map(|row| {
                    let h = match row {
                        AchRow::Set(_) => ACH_SET_REMS,
                        AchRow::Item { .. } => ACH_ROW_REMS,
                    };
                    size(px(0.), rem * h)
                })
                .collect(),
        );
    }

    pub(crate) fn item_len(&self) -> usize {
        self.items.len()
    }

    /// Virtual list row index to scroll to for focusable achievement `item_ix`.
    /// When focusing the very first achievement under a set heading, scrolls to
    /// row 0 so the first set heading stays visible.
    pub(crate) fn scroll_target(&self, item_ix: usize) -> usize {
        if item_ix == 0 {
            return 0;
        }
        self.items.get(item_ix).map_or(0, |&(row_ix, _)| row_ix)
    }

    /// Source achievement corresponding to focusable `item_ix`.
    pub(crate) fn achievement_at<'a>(
        &self,
        item_ix: usize,
        list: Option<&'a [Achievement]>,
    ) -> Option<&'a Achievement> {
        let &(_, ach_ix) = self.items.get(item_ix)?;
        list?.get(ach_ix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(id: &str, name: &str, rarity: f32, unlocked: Option<&str>) -> Achievement {
        Achievement {
            id: id.into(),
            name: name.into(),
            visible: true,
            rarity,
            unlocked_at: unlocked.map(String::from),
            ..Default::default()
        }
    }

    #[test]
    fn cache_groups_by_set_and_maps_gamepad_item_indices() {
        let base = AchievementGroup {
            id: "base".into(),
            name: "Base Game".into(),
            order: 0,
            ..Default::default()
        };
        let dlc = AchievementGroup {
            id: "dlc".into(),
            name: "Expansion".into(),
            dlc_app_id: Some("200".into()),
            order: 1,
            achievable: Some(false),
            ..Default::default()
        };
        let list = Arc::new(vec![
            Achievement {
                group: Some(base.clone()),
                points: 10,
                hardcore_unlocked_at: Some("2026-12-01T10:00:00Z".into()),
                ..mk("a1", "Alpha", 50.0, Some("2026-12-01T10:00:00Z"))
            },
            Achievement {
                group: Some(base),
                points: 25,
                ..mk("a2", "Beta", 15.0, None)
            },
            Achievement {
                group: Some(dlc),
                points: 50,
                ..mk("a3", "Gamma", 5.0, None)
            },
        ]);

        let mut cache = AchCache::default();
        cache.sync(
            1,
            Some(&list),
            AchievementFilter::All,
            None,
            AchievementSort::Suggested,
        );
        assert_eq!(cache.total_count, 3);
        assert_eq!(cache.unlocked_count, 1);
        assert_eq!(cache.hardcore_count, 1);
        assert_eq!(cache.points_total, 85);
        assert_eq!(cache.points_unlocked, 10);
        assert_eq!(cache.sets.len(), 2);
        // Expected rows: Set(0), Item(0, a1), Item(1, a2), Set(1), Item(2, a3)
        assert_eq!(
            cache.rows.as_slice(),
            &[
                AchRow::Set(0),
                AchRow::Item {
                    item_ix: 0,
                    ach_ix: 0
                },
                AchRow::Item {
                    item_ix: 1,
                    ach_ix: 1
                },
                AchRow::Set(1),
                AchRow::Item {
                    item_ix: 2,
                    ach_ix: 2
                },
            ]
        );
        assert_eq!(cache.item_len(), 3);
        assert_eq!(cache.scroll_target(0), 0);
        assert_eq!(cache.scroll_target(1), 2);
        assert_eq!(cache.scroll_target(2), 4);
        assert_eq!(
            cache.achievement_at(2, Some(&list)).map(|a| a.id.as_str()),
            Some("a3")
        );

        // Filtering to Unlocked omits the empty DLC set heading.
        cache.sync(
            1,
            Some(&list),
            AchievementFilter::Unlocked,
            None,
            AchievementSort::Suggested,
        );
        assert_eq!(
            cache.rows.as_slice(),
            &[
                AchRow::Set(0),
                AchRow::Item {
                    item_ix: 0,
                    ach_ix: 0
                }
            ]
        );
        assert_eq!(cache.item_len(), 1);
    }

    #[test]
    fn cache_keeps_flat_list_when_single_or_no_sets() {
        let list = Arc::new(vec![
            mk("u1", "Unlocked", 68.5, Some("2026-12-01T10:00:00Z")),
            mk("l1", "Rare", 4.2, None),
            mk("h1", "Common Locked", 14.0, None),
        ]);
        let mut cache = AchCache::default();
        cache.sync(
            1,
            Some(&list),
            AchievementFilter::Locked,
            None,
            AchievementSort::Suggested,
        );
        assert!(cache.sets.is_empty());
        // Locked sorted by rarity descending: h1 (14.0) before l1 (4.2).
        assert_eq!(
            cache.rows.as_slice(),
            &[
                AchRow::Item {
                    item_ix: 0,
                    ach_ix: 2
                },
                AchRow::Item {
                    item_ix: 1,
                    ach_ix: 1
                },
            ]
        );
        assert_eq!(
            cache.achievement_at(0, Some(&list)).map(|a| a.id.as_str()),
            Some("h1")
        );
    }

    #[test]
    fn cache_sorts_by_rarest_points_and_name() {
        let list = Arc::new(vec![
            Achievement {
                points: 10,
                ..mk("a", "Zeta", 40.0, Some("2026-12-01T10:00:00Z"))
            },
            Achievement {
                points: 50,
                ..mk("b", "Alpha", 4.5, None)
            },
            Achievement {
                points: 25,
                ..mk("c", "Mid", 12.0, None)
            },
        ]);
        let mut cache = AchCache::default();
        cache.sync(
            1,
            Some(&list),
            AchievementFilter::All,
            None,
            AchievementSort::Rarest,
        );
        assert_eq!(
            cache.achievement_at(0, Some(&list)).map(|a| a.id.as_str()),
            Some("b")
        );
        cache.sync(
            1,
            Some(&list),
            AchievementFilter::All,
            None,
            AchievementSort::Points,
        );
        assert_eq!(
            cache.achievement_at(0, Some(&list)).map(|a| a.id.as_str()),
            Some("b")
        );
        assert_eq!(
            cache.achievement_at(1, Some(&list)).map(|a| a.id.as_str()),
            Some("c")
        );
        cache.sync(
            1,
            Some(&list),
            AchievementFilter::All,
            None,
            AchievementSort::Name,
        );
        assert_eq!(
            cache.achievement_at(0, Some(&list)).map(|a| a.id.as_str()),
            Some("b")
        );
        assert_eq!(
            cache.achievement_at(2, Some(&list)).map(|a| a.id.as_str()),
            Some("a")
        );
    }
}

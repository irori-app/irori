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

use crate::colors::Colors;
use crate::row_helpers;

/// Filter applied to the full Achievements list in the Big Picture Game Page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AchievementFilter {
    #[default]
    All,
    Unlocked,
    Locked,
}

impl AchievementFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Unlocked, Self::Locked];

    pub fn step_wrap(self, delta: isize) -> Self {
        row_helpers::cycle_slice(&Self::ALL, self, delta)
    }
}

/// Sort order applied to the full Achievements list in the Big Picture Game Page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AchievementSort {
    #[default]
    Suggested,
    Rarest,
    Common,
    Points,
    Name,
}

impl AchievementSort {
    pub const ALL: [Self; 5] = [
        Self::Suggested,
        Self::Rarest,
        Self::Common,
        Self::Points,
        Self::Name,
    ];

    pub fn next(self) -> Self {
        row_helpers::cycle_slice(&Self::ALL, self, 1)
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::Suggested => "bigpicture.ach.sort_suggested",
            Self::Rarest => "bigpicture.ach.sort_rarest",
            Self::Common => "bigpicture.ach.sort_common",
            Self::Points => "bigpicture.ach.sort_points",
            Self::Name => "bigpicture.ach.sort_name",
        })
    }
}

/// Height of one achievement row, in rem.
pub const ACH_ROW_REMS: f32 = 4.65;
/// Height of a set heading row, in rem.
pub const ACH_SET_REMS: f32 = 2.65;

/// Global unlock rarity tier, matching console trophy tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RarityTier {
    UltraRare,
    Rare,
    Uncommon,
    Common,
}

impl RarityTier {
    pub const ALL: [Self; 4] = [Self::UltraRare, Self::Rare, Self::Uncommon, Self::Common];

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
pub fn rarity_tier_counts(list: &[Achievement]) -> [(RarityTier, usize, usize); 4] {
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
pub enum AchRow {
    /// Heading of an achievement set (index into [`AchCache::sets`]).
    Set(usize),
    /// Focusable achievement row (`item_ix` is the 0-based gamepad index,
    /// `ach_ix` indexes into `PageExtras::achievement_list`).
    Item { item_ix: usize, ach_ix: usize },
}

/// Filter and sort achievement indices according to `filter`, optional `rarity`, and `sort`.
pub fn filtered_indices(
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
pub fn build_rows(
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
pub struct AchCache {
    rev: u64,
    list_ptr: usize,
    list_len: usize,
    filter: Option<AchievementFilter>,
    rarity: Option<Option<RarityTier>>,
    sort: Option<AchievementSort>,
    pub total_count: usize,
    pub partial: bool,
    pub latest: Option<usize>,
    pub unlocked_count: usize,
    pub hardcore_count: usize,
    pub points_unlocked: u64,
    pub points_total: u64,
    pub rarity_counts: [(RarityTier, usize, usize); 4],
    pub sets: Rc<Vec<SetProgress>>,
    pub rows: Rc<Vec<AchRow>>,
    /// Maps focusable `item_ix` -> `(row_ix_in_virtual_list, ach_ix_in_source_list)`.
    items: Vec<(usize, usize)>,
    sizes_rem: Pixels,
    pub sizes: Rc<Vec<Size<Pixels>>>,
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
            partial: false,
            latest: None,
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
    pub fn sync(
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
            self.partial = false;
            self.latest = None;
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
            self.partial = Achievement::partial_list(slice);
            self.latest = slice
                .iter()
                .enumerate()
                .filter(|(_, a)| a.is_unlocked())
                .max_by_key(|(_, a)| a.unlock_time().and_then(parse_rfc3339).unwrap_or(i64::MIN))
                .map(|(i, _)| i);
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
    pub fn ensure_sizes(&mut self, rem: Pixels) {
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

    pub fn item_len(&self) -> usize {
        self.items.len()
    }

    /// Virtual list row index to scroll to for focusable achievement `item_ix`.
    /// When focusing the very first achievement under a set heading, scrolls to
    /// row 0 so the first set heading stays visible.
    pub fn scroll_target(&self, item_ix: usize) -> usize {
        if item_ix == 0 {
            return 0;
        }
        self.items.get(item_ix).map_or(0, |&(row_ix, _)| row_ix)
    }

    /// Source achievement corresponding to focusable `item_ix`.
    pub fn achievement_at<'a>(
        &self,
        item_ix: usize,
        list: Option<&'a [Achievement]>,
    ) -> Option<&'a Achievement> {
        let &(_, ach_ix) = self.items.get(item_ix)?;
        list?.get(ach_ix)
    }
}

#[cfg(test)]
mod tests;

//! Pure filtering, sorting, rarity-tier classification, and summary data
//! structures for desktop game achievements.

use std::cmp::Ordering;
use std::collections::HashMap;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla, SharedString};
use irori_core::achievement_sets::SetProgress;
use irori_core::util::{parse_rfc3339, sort_by, sort_by_key};
use irori_core::{Achievement, AchievementGroup};
use irori_ui::i18n::{t, t_args};

/// Which achievements the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AchievementFilter {
    #[default]
    All,
    Unlocked,
    Locked,
}

impl AchievementFilter {
    pub(super) const ALL: [AchievementFilter; 3] = [
        AchievementFilter::All,
        AchievementFilter::Unlocked,
        AchievementFilter::Locked,
    ];

    pub(super) fn count_label(self, count: usize) -> SharedString {
        let key = match self {
            AchievementFilter::All => "game.achievements.filter_all_count",
            AchievementFilter::Unlocked => "game.achievements.filter_unlocked_count",
            AchievementFilter::Locked => "game.achievements.filter_locked_count",
        };
        t_args(key, &[("count", &count.to_string())])
    }
}

/// How the list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AchievementSort {
    /// Unlocked first (newest unlock first), then the likeliest next.
    #[default]
    Suggested,
    Name,
    /// Fewest players first.
    Rarest,
    /// Most players first.
    Common,
    /// Worth most first.
    Points,
}

impl AchievementSort {
    pub const ALL: [AchievementSort; 5] = [
        AchievementSort::Suggested,
        AchievementSort::Name,
        AchievementSort::Rarest,
        AchievementSort::Common,
        AchievementSort::Points,
    ];

    pub(super) fn label(self) -> SharedString {
        t(match self {
            AchievementSort::Suggested => "game.achievements.sort_suggested",
            AchievementSort::Name => "game.achievements.sort_name",
            AchievementSort::Rarest => "game.achievements.sort_rarest",
            AchievementSort::Common => "game.achievements.sort_common",
            AchievementSort::Points => "game.achievements.sort_points",
        })
    }
}

/// Global-rarity tier mirroring Big Picture's rarity breakdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RarityTier {
    UltraRare,
    Rare,
    Uncommon,
    #[default]
    Common,
}

impl RarityTier {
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
            Self::UltraRare => "game.achievements.rarity_ultra_rare",
            Self::Rare => "game.achievements.rarity_rare",
            Self::Uncommon => "game.achievements.rarity_uncommon",
            Self::Common => "game.achievements.rarity_common",
        })
    }

    pub fn color(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        match self {
            Self::UltraRare => theme.warning,
            Self::Rare => theme.primary,
            Self::Uncommon => theme.info,
            Self::Common => theme.muted_foreground,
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

/// Most recently unlocked achievement (by `unlock_time` timestamp, falling back
/// to the first unlocked achievement when timestamps are absent).
pub fn latest_unlocked(list: &[Achievement]) -> Option<&Achievement> {
    let mut best: Option<(&Achievement, Option<i64>)> = None;
    for ach in list.iter().filter(|a| a.is_unlocked()) {
        let ts = unlock_ts(ach);
        let replace = match best {
            None => true,
            Some((_, best_ts)) => ts > best_ts,
        };
        if replace {
            best = Some((ach, ts));
        }
    }
    best.map(|(ach, _)| ach)
}

/// Most likely next achievement to unlock (furthest progress, then highest
/// global rarity percentage), excluding unearnable DLC achievements and hidden
/// achievements.
pub fn next_up_achievement(list: &[Achievement]) -> Option<&Achievement> {
    list.iter()
        .filter(|a| !a.is_unlocked() && !a.is_unearnable() && a.visible)
        .min_by(|a, b| next_first(a, b))
}

/// What the list shows and in which order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListView {
    pub filter: AchievementFilter,
    pub rarity: Option<RarityTier>,
    pub sort: AchievementSort,
    /// Search text; empty for none.
    pub query: String,
}

impl ListView {
    #[cfg(test)]
    pub(super) fn of(filter: AchievementFilter) -> Self {
        Self {
            filter,
            ..Self::default()
        }
    }
}

/// `text` for comparing without letter case or accents' case.
fn folded(text: &str) -> String {
    text.trim().to_lowercase()
}

/// Whether `a` matches the folded search `query`: its name or description,
/// when the user may see them (`shows`).
fn matches(a: &Achievement, query: &str, shows: bool) -> bool {
    query.is_empty()
        || (shows && (folded(&a.name).contains(query) || folded(&a.description).contains(query)))
}

fn unlock_ts(a: &Achievement) -> Option<i64> {
    a.unlock_time().and_then(parse_rfc3339)
}

/// The order of locked achievements: furthest progress first, then the
/// most common (the likeliest next unlock).
fn next_first(a: &Achievement, b: &Achievement) -> Ordering {
    let pa = a.progress.unwrap_or(0.0);
    let pb = b.progress.unwrap_or(0.0);
    pb.total_cmp(&pa)
        .then_with(|| b.rarity.partial_cmp(&a.rarity).unwrap_or(Ordering::Equal))
}

/// Filter and order achievements: unlocked first (newest unlock first), then
/// locked ones in [`next_first`] order. Returns indices into `list`.
pub fn arrange(list: &[Achievement], filter: AchievementFilter) -> Vec<usize> {
    let mut out: Vec<usize> = list
        .iter()
        .enumerate()
        .filter(|(_, a)| match filter {
            AchievementFilter::All => true,
            AchievementFilter::Unlocked => a.is_unlocked(),
            AchievementFilter::Locked => !a.is_unlocked(),
        })
        .map(|(ix, _)| ix)
        .collect();
    sort_by(&mut out, |&a, &b| {
        let (Some(a), Some(b)) = (list.get(a), list.get(b)) else {
            return Ordering::Equal;
        };
        match (a.is_unlocked(), b.is_unlocked()) {
            (true, true) => unlock_ts(b).cmp(&unlock_ts(a)),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => next_first(a, b),
        }
    });
    out
}

/// The achievements `view` keeps, in its order. Returns indices into
/// `list`. `shows` says which the user may read (not covered).
pub fn arrange_view(
    list: &[Achievement],
    view: &ListView,
    shows: impl Fn(&Achievement) -> bool,
) -> Vec<usize> {
    let query = folded(&view.query);
    let mut out = arrange(list, view.filter);
    out.retain(|&ix| {
        let Some(a) = list.get(ix) else {
            return false;
        };
        let rarity_ok = view
            .rarity
            .is_none_or(|tier| RarityTier::classify(a.rarity) == tier);
        rarity_ok && matches(a, &query, shows(a))
    });
    let by_name = |a: &Achievement| (!shows(a), folded(&a.name));
    // A rarity of 0 means the store didn't say: those go last either way.
    let rarity = |a: &Achievement, rarest: bool| {
        if a.rarity <= 0.0 {
            f32::INFINITY
        } else if rarest {
            a.rarity
        } else {
            -a.rarity
        }
    };
    match view.sort {
        AchievementSort::Suggested => {}
        AchievementSort::Name => {
            out.sort_by_key(|&ix| list.get(ix).map(&by_name).unwrap_or((true, String::new())));
        }
        AchievementSort::Rarest | AchievementSort::Common => {
            let rarest = view.sort == AchievementSort::Rarest;
            out.sort_by(|&a, &b| {
                let ra = list.get(a).map_or(f32::INFINITY, |x| rarity(x, rarest));
                let rb = list.get(b).map_or(f32::INFINITY, |x| rarity(x, rarest));
                ra.total_cmp(&rb)
            });
        }
        AchievementSort::Points => {
            sort_by_key(&mut out, |&ix| {
                std::cmp::Reverse(list.get(ix).map_or(0, |a| a.points))
            });
        }
    }
    out
}

/// One line of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// The heading of a set: an index into [`sets`].
    Set(usize),
    /// An achievement: an index into the list.
    Item(usize),
}

/// The list's lines: the achievements `view` keeps ([`arrange_view`]),
/// under a heading per set when there are `sets`. A set the view empties is
/// left out.
pub fn rows(
    list: &[Achievement],
    view: &ListView,
    sets: &[SetProgress],
    shows: impl Fn(&Achievement) -> bool,
) -> Vec<Row> {
    let order = arrange_view(list, view, shows);
    if sets.is_empty() {
        return order.into_iter().map(Row::Item).collect();
    }
    let set_of: HashMap<Option<&AchievementGroup>, usize> = sets
        .iter()
        .enumerate()
        .map(|(ix, s)| (s.group.as_ref(), ix))
        .collect();
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); sets.len()];
    for ix in order {
        if let Some(item) = list.get(ix)
            && let Some(&set) = set_of.get(&item.group.as_ref())
            && let Some(bucket) = buckets.get_mut(set)
        {
            bucket.push(ix);
        }
    }
    let mut out = Vec::with_capacity(list.len() + sets.len());
    for (set, items) in buckets.into_iter().enumerate() {
        if !items.is_empty() {
            out.push(Row::Set(set));
            out.extend(items.into_iter().map(Row::Item));
        }
    }
    out
}

/// What a game's achievements add up to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub partial: bool,
    pub total: usize,
    pub unlocked: usize,
    pub hardcore: usize,
    pub points_total: u64,
    pub points_unlocked: u64,
    /// Locked achievements whose names are covered.
    pub hidden: usize,
    /// Locked achievements of sets the player can't earn; they count in
    /// `total`, as the store counts them.
    pub unearnable: usize,
    /// Per-rarity-tier `(tier, unlocked, total)` breakdown.
    pub rarity_counts: [(RarityTier, usize, usize); 4],
}

impl Summary {
    pub fn of(list: &[Achievement]) -> Self {
        let unlocked = list.iter().filter(|a| a.is_unlocked()).count();
        Self {
            partial: Achievement::partial_list(list),
            total: list.len(),
            unlocked,
            hardcore: list
                .iter()
                .filter(|a| a.hardcore_unlocked_at.is_some())
                .count(),
            points_total: list.iter().map(|a| a.points as u64).sum(),
            points_unlocked: list
                .iter()
                .filter(|a| a.is_unlocked())
                .map(|a| a.points as u64)
                .sum(),
            hidden: list
                .iter()
                .filter(|a| !a.is_unlocked() && !a.visible)
                .count(),
            unearnable: list.iter().filter(|a| a.is_unearnable()).count(),
            rarity_counts: rarity_tier_counts(list),
        }
    }

    pub fn percent(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.unlocked as f32 / self.total as f32 * 100.0
        }
    }
}

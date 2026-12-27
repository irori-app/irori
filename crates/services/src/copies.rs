//! Copies of one game owned on several stores, shown as one library entry.
//!
//! Irori matches copies by itself only where a mistake is unlikely: the same
//! title once folded ([`crate::search::fold`]), on different stores, with no
//! store holding two games of that title (two editions, a remake) and no
//! release years more than a year apart (DOOM and DOOM). Games the user
//! added, ROMs and DLC are never matched. The user combines other copies
//! and separates wrong ones (`GameOverrides::copy_of`), which wins over the
//! matching and travels with sync like the other overrides.
//!
//! Each entry shows its default copy: an installed one first, then the one
//! the user picked (`GameOverrides::default_copy`), then the one played last,
//! then the first store in Irori's order. Every copy keeps its own
//! [`GameId`], playtime and achievements; only the list shows them as one.
//!
//! Games Irori leaves apart that are linked to the same Steam app (another
//! edition, a remaster sold under the same app) are offered as *possible
//! copies* (`possible`); the user links them or keeps them apart, which
//! stands like a separation.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use irori_core::{GameId, GameInfo, Runner};

use crate::userdata::UserData;

/// The library's games, sorted into entries.
#[derive(Debug, Default)]
pub struct Grouped {
    /// One game per entry: its default copy, or the game itself.
    pub entries: Vec<Arc<GameInfo>>,
    /// The copies an entry's default copy stands for.
    pub others: Vec<Arc<GameInfo>>,
    /// Each entry of several copies: its copies, the default one first.
    pub groups: Vec<Arc<[GameId]>>,
}

/// Default runners excluded from automatic title-based copy grouping.
fn default_non_auto_group() -> HashSet<Runner> {
    HashSet::from([Runner::Sideload, Runner::Emulation])
}

/// The year a release date starts with.
fn release_year(game: &GameInfo, enrichment: &[crate::library::EnrichmentBucket]) -> Option<i32> {
    let date = crate::library::enrichment_for(enrichment, game.runner_ref(), &game.app_name)
        .and_then(|e| e.release_date.as_deref())
        .or(game.release_date.as_deref())?;
    date.get(..4)?.parse().ok()
}

/// Compact title bucket avoiding a heap `Vec` for singleton titles.
enum TitleSlot {
    One(usize),
    Many(Vec<usize>),
}

/// Union-find over the games' positions.
struct Sets(Vec<usize>);

impl Sets {
    fn find(&mut self, mut i: usize) -> usize {
        while let Some(&parent) = self.0.get(i) {
            if parent == i {
                break;
            }
            let grand = self.0.get(parent).copied().unwrap_or(parent);
            if let Some(slot) = self.0.get_mut(i) {
                *slot = grand;
            }
            i = grand;
        }
        i
    }

    fn union(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            if let Some(slot) = self.0.get_mut(b.max(a)) {
                *slot = a.min(b);
            }
            true
        } else {
            false
        }
    }
}

fn runners_unique(games: &[Arc<GameInfo>], same: &[usize]) -> bool {
    if same.len() <= 4 {
        for (a_pos, &a) in same.iter().enumerate() {
            let Some(ra) = games.get(a).map(|g| g.runner_ref()) else {
                continue;
            };
            for &b in same.get(a_pos + 1..).unwrap_or(&[]) {
                if games.get(b).is_some_and(|g| g.runner_ref() == ra) {
                    return false;
                }
            }
        }
        return true;
    }
    let mut runners: Vec<&Runner> = same
        .iter()
        .filter_map(|&i| games.get(i).map(|g| g.runner_ref()))
        .collect();
    runners.sort();
    runners.windows(2).all(|w| !matches!(w, [a, b] if a == b))
}

/// Sort `games` into entries. With `enabled` false every game is its own.
/// Copies in `store_priority` break ties in that order ahead of remaining
/// stores in [`Runner::ALL`] order (still below installed, manual
/// `default_copy`, and `last_played`).
pub fn group(
    games: Vec<Arc<GameInfo>>,
    user: &UserData,
    enabled: bool,
    store_priority: &[Runner],
) -> Grouped {
    let non_auto_group = default_non_auto_group();
    group_with_enrichment(games, user, enabled, store_priority, &non_auto_group, &[])
}

/// [`group`] reading enriched release dates from `enrichment` without cloning `GameInfo`.
pub(crate) fn group_with_enrichment(
    games: Vec<Arc<GameInfo>>,
    user: &UserData,
    enabled: bool,
    store_priority: &[Runner],
    non_auto_group: &HashSet<Runner>,
    enrichment: &[crate::library::EnrichmentBucket],
) -> Grouped {
    if !enabled || games.len() < 2 {
        return Grouped {
            entries: games,
            ..Default::default()
        };
    }
    let has_overrides = !user.overrides.is_empty();
    let copy_of = |g: &GameInfo| -> Option<&str> {
        if !has_overrides {
            return None;
        }
        let key = g.key_str();
        user.overrides
            .get(key.as_str())
            .and_then(|o| o.copy_of.as_deref())
    };
    let mut sets = Sets((0..games.len()).collect());
    let mut any_union = false;

    // Irori's own matches, by folded title.
    let mut by_title: HashMap<String, TitleSlot> = HashMap::with_capacity(games.len());
    for (i, g) in games.iter().enumerate() {
        if non_auto_group.contains(g.runner_ref()) || g.is_dlc || copy_of(g) == Some("") {
            continue;
        }
        let title = crate::search::fold(&g.title);
        if !title.is_empty() {
            by_title
                .entry(title)
                .and_modify(|slot| match slot {
                    TitleSlot::One(first) => *slot = TitleSlot::Many(vec![*first, i]),
                    TitleSlot::Many(list) => list.push(i),
                })
                .or_insert(TitleSlot::One(i));
        }
    }
    for slot in by_title.values() {
        let TitleSlot::Many(same) = slot else {
            continue;
        };
        if !runners_unique(&games, same) {
            continue;
        }
        let (mut lo, mut hi): (Option<i32>, Option<i32>) = (None, None);
        for &i in same {
            if let Some(y) = games.get(i).and_then(|g| release_year(g, enrichment)) {
                lo = Some(lo.map_or(y, |cur| cur.min(y)));
                hi = Some(hi.map_or(y, |cur| cur.max(y)));
            }
        }
        if lo.zip(hi).is_none_or(|(l, h)| h - l <= 1)
            && let Some((&first, rest)) = same.split_first()
        {
            for &i in rest {
                any_union |= sets.union(first, i);
            }
        }
    }
    // The user's own, which win. Build the position index only when needed.
    if has_overrides
        && user
            .overrides
            .values()
            .any(|o| o.copy_of.as_deref().is_some_and(|t| !t.is_empty()))
    {
        let position: HashMap<String, usize> = games
            .iter()
            .enumerate()
            .map(|(i, g)| (g.key_str().as_str().to_owned(), i))
            .collect();
        for (i, g) in games.iter().enumerate() {
            if let Some(target) = copy_of(g).filter(|t| !t.is_empty())
                && let Some(&j) = position.get(target)
            {
                any_union |= sets.union(i, j);
            }
        }
    }
    if !any_union {
        return Grouped {
            entries: games,
            ..Default::default()
        };
    }

    let (mut roots, mut counts) = (vec![0usize; games.len()], vec![0usize; games.len()]);
    for (i, slot) in roots.iter_mut().enumerate() {
        let root = sets.find(i);
        *slot = root;
        if let Some(c) = counts.get_mut(root) {
            *c += 1;
        }
    }
    let mut multi: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, &root) in roots.iter().enumerate() {
        if counts.get(root).copied().unwrap_or(0) > 1 {
            multi.entry(root).or_default().push(i);
        }
    }
    let copy_rank = |ix: usize| {
        let Some(g) = games.get(ix) else {
            return (
                true,
                true,
                std::cmp::Reverse(i64::MIN),
                (usize::MAX, ""),
                ix,
            );
        };
        let key = g.key_str();
        let played = user
            .playtime
            .get(key.as_str())
            .and_then(|p| p.last_played.as_deref())
            .and_then(irori_core::util::parse_rfc3339)
            .unwrap_or(i64::MIN);
        let chosen = has_overrides
            && user
                .overrides
                .get(key.as_str())
                .is_some_and(|o| o.default_copy);
        let runner = g.runner_ref();
        let store_ord = store_priority
            .iter()
            .position(|r| r == runner)
            .map(|p| (p, ""))
            .unwrap_or_else(|| {
                let fb = Runner::ALL
                    .iter()
                    .position(|r| r == runner)
                    .unwrap_or(Runner::ALL.len());
                (store_priority.len() + fb, runner.id())
            });
        (
            !g.is_installed,
            !chosen,
            std::cmp::Reverse(played),
            store_ord,
            ix,
        )
    };
    let mut out = Grouped {
        entries: Vec::with_capacity(games.len().saturating_sub(multi.len())),
        others: Vec::new(),
        groups: Vec::with_capacity(multi.len()),
    };
    for (i, &root) in roots.iter().enumerate() {
        if i != root {
            continue;
        }
        if counts.get(root).copied().unwrap_or(0) == 1 {
            if let Some(g) = games.get(i) {
                out.entries.push(g.clone());
            }
            continue;
        }
        let Some(mut copies) = multi.remove(&root) else {
            continue;
        };
        irori_core::util::sort_by_key(&mut copies, |&ix| copy_rank(ix));
        out.groups.push(
            copies
                .iter()
                .filter_map(|&ix| games.get(ix).map(|g| g.id()))
                .collect::<Vec<_>>()
                .into(),
        );
        if let Some((&first, rest)) = copies.split_first() {
            if let Some(g) = games.get(first) {
                out.entries.push(g.clone());
            }
            out.others
                .extend(rest.iter().filter_map(|&ix| games.get(ix).cloned()));
        }
    }
    out
}

/// One game that might be another copy of an entry: the game, the Steam
/// app it is linked to, and whether the user keeps it apart.
pub struct Candidate {
    pub game: Arc<GameInfo>,
    pub steam_app: Option<u32>,
    pub kept_apart: bool,
}

/// The games among `candidates` that may be copies of the entry whose
/// copies are `group` and whose Steam apps are `apps`: linked to one of
/// those apps, not DLC, not in the entry already and not kept apart by the
/// user. Each other entry is offered once, by the first of its copies
/// (`entry_of` names a game's entry).
pub(crate) fn possible(
    group: &[GameId],
    apps: &[u32],
    candidates: impl IntoIterator<Item = Candidate>,
    entry_of: impl Fn(&GameId) -> GameId,
) -> Vec<Arc<GameInfo>> {
    let mut seen: Vec<GameId> = Vec::new();
    let mut out = Vec::new();
    for c in candidates {
        let id = c.game.id();
        if c.game.is_dlc
            || c.kept_apart
            || group.contains(&id)
            || !c.steam_app.is_some_and(|app| apps.contains(&app))
        {
            continue;
        }
        let entry = entry_of(&id);
        if seen.contains(&entry) || group.contains(&entry) {
            continue;
        }
        seen.push(entry);
        out.push(c.game);
    }
    out
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;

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
fn release_year(
    game: &GameInfo,
    enrichment: &HashMap<GameId, crate::library::GameEnrichment>,
) -> Option<i32> {
    let date = enrichment
        .get(&game.id())
        .and_then(|e| e.release_date.as_deref())
        .or(game.release_date.as_deref())?;
    date.get(..4)?.parse().ok()
}

/// Union-find over the games' positions.
struct Sets(Vec<usize>);

impl Sets {
    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[b.max(a)] = a.min(b);
        }
    }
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
    group_with_enrichment(
        games,
        user,
        enabled,
        store_priority,
        &non_auto_group,
        &HashMap::new(),
    )
}

/// [`group`] reading enriched release dates from `enrichment` without cloning `GameInfo`.
pub(crate) fn group_with_enrichment(
    games: Vec<Arc<GameInfo>>,
    user: &UserData,
    enabled: bool,
    store_priority: &[Runner],
    non_auto_group: &HashSet<Runner>,
    enrichment: &HashMap<GameId, crate::library::GameEnrichment>,
) -> Grouped {
    if !enabled || games.len() < 2 {
        return Grouped {
            entries: games,
            ..Default::default()
        };
    }
    let keys: Vec<String> = games.iter().map(|g| g.id().key()).collect();
    let position: HashMap<&str, usize> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();
    let copy_of = |i: usize| {
        user.overrides
            .get(&keys[i])
            .and_then(|o| o.copy_of.as_deref())
    };
    let mut sets = Sets((0..games.len()).collect());

    // Irori's own matches, by folded title.
    let mut by_title: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, g) in games.iter().enumerate() {
        if non_auto_group.contains(g.runner_ref()) || g.is_dlc || copy_of(i) == Some("") {
            continue;
        }
        let title = crate::search::fold(&g.title);
        if !title.is_empty() {
            by_title.entry(title).or_default().push(i);
        }
    }
    for same in by_title.values().filter(|s| s.len() > 1) {
        let mut runners: Vec<&Runner> = same.iter().map(|&i| games[i].runner_ref()).collect();
        runners.sort();
        let one_per_store = runners.windows(2).all(|w| w[0] != w[1]);
        let years: Vec<i32> = same
            .iter()
            .filter_map(|&i| release_year(&games[i], enrichment))
            .collect();
        let same_years = match (years.iter().min(), years.iter().max()) {
            (Some(lo), Some(hi)) => hi - lo <= 1,
            _ => true,
        };
        if one_per_store && same_years {
            for &i in &same[1..] {
                sets.union(same[0], i);
            }
        }
    }
    // The user's own, which win.
    for i in 0..games.len() {
        if let Some(target) = copy_of(i).filter(|t| !t.is_empty())
            && let Some(&j) = position.get(target)
        {
            sets.union(i, j);
        }
    }

    let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..games.len() {
        let root = sets.find(i);
        members.entry(root).or_default().push(i);
    }
    let last_played = |i: usize| {
        user.playtime
            .get(&keys[i])
            .and_then(|p| p.last_played.as_deref())
            .and_then(irori_core::util::parse_rfc3339)
            .unwrap_or(i64::MIN)
    };
    let chosen = |i: usize| user.overrides.get(&keys[i]).is_some_and(|o| o.default_copy);
    let store_order = |i: usize| {
        let runner = games[i].runner_ref();
        if let Some(pos) = store_priority.iter().position(|r| r == runner) {
            return (pos, "");
        }
        let fallback = Runner::ALL
            .iter()
            .position(|r| r == runner)
            .unwrap_or(Runner::ALL.len());
        (store_priority.len() + fallback, runner.id())
    };

    let mut out = Grouped::default();
    let mut roots: Vec<usize> = members.keys().copied().collect();
    roots.sort_unstable();
    for root in roots {
        let mut copies = members.remove(&root).unwrap_or_default();
        if copies.len() == 1 {
            out.entries.push(games[copies[0]].clone());
            continue;
        }
        irori_core::util::sort_by_key(&mut copies, |&i| {
            (
                !games[i].is_installed,
                !chosen(i),
                std::cmp::Reverse(last_played(i)),
                store_order(i),
                i,
            )
        });
        out.groups.push(
            copies
                .iter()
                .map(|&i| games[i].id())
                .collect::<Vec<_>>()
                .into(),
        );
        out.entries.push(games[copies[0]].clone());
        out.others
            .extend(copies[1..].iter().map(|&i| games[i].clone()));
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

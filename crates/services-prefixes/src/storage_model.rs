//! Headless storage view sorting, treemap partitioning, and cleanup selection
//! state (GPUI-free) shared by `irori-settings` and storage tests.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::storage::{Cleanup, CleanupItem, CleanupKind, GameSize, StorageReport};

/// Allowed choices (in MB) for `AppSettings::art_cache_limit`.
pub const ART_CACHE_LIMIT_OPTIONS: [u32; 6] = [0, 512, 1024, 2048, 5120, 10240];

/// Whether a cleanup category may contain saves or user files and requires manual review.
pub fn is_check_saves(kind: CleanupKind) -> bool {
    matches!(
        kind,
        CleanupKind::OrphanPrefixes | CleanupKind::SteamLeftovers | CleanupKind::StrayFolders
    )
}

/// Whether an item is chosen until the user says otherwise.
pub fn chosen_by_default(kind: CleanupKind) -> bool {
    matches!(
        kind,
        CleanupKind::DownloadLeftovers
            | CleanupKind::UnusedWineBuilds
            | CleanupKind::ArtCache
            | CleanupKind::Logs
    )
}

/// How the storage game list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GameSort {
    #[default]
    Size,
    LastPlayed,
    Name,
}

/// Sort `items` by `sort` using `game` to project each item's [`GameSize`].
pub fn sort_games_by<T>(items: &mut [T], sort: GameSort, game: impl Fn(&T) -> &GameSize) {
    let played = |g: &GameSize| {
        g.last_played
            .as_deref()
            .and_then(irori_core::util::parse_rfc3339)
    };
    match sort {
        GameSort::Size => items.sort_by_key(|x| std::cmp::Reverse(game(x).bytes)),
        GameSort::LastPlayed => items.sort_by(|a, b| {
            let (ga, gb) = (game(a), game(b));
            played(ga).cmp(&played(gb)).then(gb.bytes.cmp(&ga.bytes))
        }),
        GameSort::Name => items.sort_by(|a, b| {
            let (ga, gb) = (game(a), game(b));
            ga.title
                .to_lowercase()
                .cmp(&gb.title.to_lowercase())
                .then(gb.bytes.cmp(&ga.bytes))
        }),
    }
}

/// Flatten and sort all games in `report` according to `sort`.
pub fn sorted_games(report: &StorageReport, sort: GameSort) -> Vec<GameSize> {
    let mut games: Vec<GameSize> = report
        .disks
        .iter()
        .flat_map(|d| d.games.iter().cloned())
        .collect();
    sort_games_by(&mut games, sort, |g| g);
    games
}

/// Split non-zero games into major treemap tiles and a grouped tail based on
/// `max_tiles` and `cluster_min_share`.
pub fn partition_treemap(
    games: &[GameSize],
    max_tiles: usize,
    cluster_min_share: f64,
) -> (Vec<&GameSize>, Vec<&GameSize>) {
    let nonzero: Vec<&GameSize> = games.iter().filter(|g| g.bytes > 0).collect();
    let total: f64 = nonzero.iter().map(|g| g.bytes as f64).sum();
    if total <= 0. {
        return (Vec::new(), Vec::new());
    }
    let threshold = total * cluster_min_share;
    let (mut major, mut minor) = (Vec::new(), Vec::new());
    for g in nonzero {
        if major.len() >= max_tiles || (major.len() >= 4 && (g.bytes as f64) < threshold) {
            minor.push(g);
        } else {
            major.push(g);
        }
    }
    if minor.len() == 1
        && let Some(single) = minor.pop()
    {
        major.push(single);
    }
    (major, minor)
}

/// Whole days since `last_played` (RFC 3339), if it was ever played.
pub fn days_since(last_played: Option<&str>, now: i64) -> Option<i64> {
    let at = irori_core::util::parse_rfc3339(last_played?)?;
    Some((now - at).max(0) / 86_400)
}

/// Which cleanup items the user has chosen, kept across rescans.
#[derive(Debug, Default)]
pub struct CleanupSelection {
    chosen: HashMap<CleanupKind, HashSet<PathBuf>>,
    seen: HashSet<PathBuf>,
}

impl CleanupSelection {
    pub fn sync(&mut self, report: &StorageReport) {
        for cleanup in &report.cleanups {
            let chosen = self.chosen.entry(cleanup.kind).or_default();
            chosen.retain(|path| cleanup.items.iter().any(|i| &i.path == path));
            for item in &cleanup.items {
                if self.seen.insert(item.path.clone()) && chosen_by_default(cleanup.kind) {
                    chosen.insert(item.path.clone());
                }
            }
        }
    }

    pub fn is_chosen(&self, kind: CleanupKind, path: &PathBuf) -> bool {
        self.chosen.get(&kind).is_some_and(|c| c.contains(path))
    }

    pub fn set(&mut self, kind: CleanupKind, path: PathBuf, chosen: bool) {
        let set = self.chosen.entry(kind).or_default();
        if chosen {
            set.insert(path);
        } else {
            set.remove(&path);
        }
    }

    pub fn set_all(&mut self, cleanup: &Cleanup, chosen: bool) {
        for item in &cleanup.items {
            self.set(cleanup.kind, item.path.clone(), chosen);
        }
    }

    pub fn items<'a>(&self, cleanup: &'a Cleanup) -> Vec<&'a CleanupItem> {
        cleanup
            .items
            .iter()
            .filter(|i| self.is_chosen(cleanup.kind, &i.path))
            .collect()
    }

    pub fn bytes(&self, cleanup: &Cleanup) -> u64 {
        self.items(cleanup).iter().map(|i| i.bytes).sum()
    }
}

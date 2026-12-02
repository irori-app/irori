use super::model::*;
use super::*;
use irori_core::GameId;
use irori_services::storage::{Cleanup, CleanupItem, DiskUsage, ItemNote};

fn item(path: &str, bytes: u64) -> CleanupItem {
    CleanupItem {
        path: path.into(),
        bytes,
        note: ItemNote::None,
    }
}

fn report(prefixes: &[&str], logs: bool) -> StorageReport {
    StorageReport {
        disks: Vec::new(),
        cleanups: vec![
            Cleanup {
                kind: CleanupKind::OrphanPrefixes,
                items: prefixes.iter().map(|p| item(p, 100)).collect(),
            },
            Cleanup {
                kind: CleanupKind::Logs,
                items: if logs { vec![item("/logs", 7)] } else { vec![] },
            },
        ],
    }
}

#[test]
fn prefixes_wait_to_be_chosen_while_the_rest_is_chosen() {
    let report = report(&["/p/A", "/p/B"], true);
    let mut selection = Selection::default();
    selection.sync(&report);
    let prefixes = &report.cleanups[0];
    let logs = &report.cleanups[1];
    assert!(selection.items(prefixes).is_empty());
    assert_eq!(selection.bytes(logs), 7);
    selection.set(CleanupKind::OrphanPrefixes, "/p/B".into(), true);
    assert_eq!(selection.items(prefixes), [&prefixes.items[1]]);
    selection.set_all(prefixes, true);
    assert_eq!(selection.bytes(prefixes), 200);
    selection.set_all(prefixes, false);
    assert_eq!(selection.bytes(prefixes), 0);
}

fn sized(app: &str, bytes: u64, played: Option<&str>) -> GameSize {
    GameSize {
        id: GameId::new(irori_core::Runner::Gog, app),
        title: app.into(),
        bytes,
        last_played: played.map(str::to_owned),
    }
}

#[test]
fn games_sort_by_size_or_by_how_long_ago_they_were_played() {
    let disk = |games| DiskUsage {
        drive: irori_services::storage::Drive {
            name: String::new(),
            mount: "/".into(),
            total: 1,
            free: 0,
        },
        games,
        support: Default::default(),
    };
    let report = StorageReport {
        disks: vec![
            disk(vec![
                sized("big", 900, Some("2026-11-01T10:00:00Z")),
                sized("old", 100, Some("2025-01-01T10:00:00Z")),
            ]),
            disk(vec![sized("never", 50, None)]),
        ],
        cleanups: Vec::new(),
    };
    let order = |sort| -> Vec<String> {
        sorted_games(&report, sort)
            .into_iter()
            .map(|g| g.title)
            .collect()
    };
    assert_eq!(order(GameSort::Size), ["big", "old", "never"]);
    assert_eq!(order(GameSort::LastPlayed), ["never", "old", "big"]);
    assert_eq!(order(GameSort::Name), ["big", "never", "old"]);
}

#[test]
fn treemap_groups_multiple_tiny_tail_games() {
    let games = vec![
        sized("a", 400, None),
        sized("b", 250, None),
        sized("c", 200, None),
        sized("d", 120, None),
        sized("tiny1", 15, None),
        sized("tiny2", 10, None),
    ];
    let (major, minor) = partition_treemap(&games);
    assert_eq!(major.len(), 4);
    assert_eq!(minor.len(), 2);
}

#[test]
fn days_since_counts_whole_days() {
    let now = irori_core::util::parse_rfc3339("2026-11-10T12:00:00Z").unwrap();
    assert_eq!(days_since(Some("2026-11-10T08:00:00Z"), now), Some(0));
    assert_eq!(days_since(Some("2026-05-01T12:00:00Z"), now), Some(193));
    assert_eq!(days_since(None, now), None);
    assert_eq!(days_since(Some("garbage"), now), None);
    // A clock behind the record never counts backwards.
    assert_eq!(days_since(Some("2026-12-01T00:00:00Z"), now), Some(0));
}

#[test]
fn what_may_hold_saves_waits_to_be_chosen() {
    for kind in [
        CleanupKind::OrphanPrefixes,
        CleanupKind::SteamLeftovers,
        CleanupKind::StrayFolders,
        CleanupKind::ShaderCaches,
    ] {
        assert!(!chosen_by_default(kind), "{kind:?}");
    }
    assert!(chosen_by_default(CleanupKind::Logs));
}

#[test]
fn a_rescan_keeps_choices_and_forgets_what_is_gone() {
    let mut selection = Selection::default();
    selection.sync(&report(&["/p/A", "/p/B"], true));
    selection.set(CleanupKind::OrphanPrefixes, "/p/A".into(), true);
    selection.set(CleanupKind::Logs, "/logs".into(), false);

    // B went, C is new, logs are still offered.
    let next = report(&["/p/A", "/p/C"], true);
    selection.sync(&next);
    assert!(selection.is_chosen(CleanupKind::OrphanPrefixes, &"/p/A".into()));
    assert!(!selection.is_chosen(CleanupKind::OrphanPrefixes, &"/p/C".into()));
    // What the user left out stays out.
    assert!(!selection.is_chosen(CleanupKind::Logs, &"/logs".into()));

    // C gone again: forgotten.
    selection.sync(&report(&["/p/A"], false));
    assert!(!selection.is_chosen(CleanupKind::OrphanPrefixes, &"/p/C".into()));
    assert_eq!(selection.bytes(&next.cleanups[0]), 100);
}

use super::model::*;
use super::*;
use irori_core::GameId;
use irori_services_prefixes::storage::{Cleanup, CleanupItem, DiskUsage, Holding, ItemNote};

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
        drive: irori_services_prefixes::storage::Drive {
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
    assert!(is_check_saves(CleanupKind::OrphanPrefixes));
    assert!(is_check_saves(CleanupKind::SteamLeftovers));
    assert!(is_check_saves(CleanupKind::StrayFolders));
    assert!(!is_check_saves(CleanupKind::ShaderCaches));
    assert!(!is_check_saves(CleanupKind::ArtCache));
}

#[test]
fn holdings_link_to_cleanable_categories() {
    assert_eq!(
        holding_cleanup_target(Holding::Prefix),
        Some(CleanupKind::OrphanPrefixes)
    );
    assert_eq!(
        holding_cleanup_target(Holding::WineBuild),
        Some(CleanupKind::UnusedWineBuilds)
    );
    assert_eq!(
        holding_cleanup_target(Holding::IroriData),
        Some(CleanupKind::ArtCache)
    );
    assert_eq!(
        holding_cleanup_target(Holding::Unfinished),
        Some(CleanupKind::DownloadLeftovers)
    );
    assert_eq!(holding_cleanup_target(Holding::Emulators), None);
    assert_eq!(holding_cleanup_target(Holding::Game), None);
}

#[test]
fn cache_and_driver_item_labels_hide_internal_paths() {
    crate::i18n::register();
    let cases = [
        (
            CleanupItem {
                path: "/home/user/.cache/irori/images/orig".into(),
                bytes: 100,
                note: ItemNote::ArtOriginals,
            },
            "images/orig",
        ),
        (
            CleanupItem {
                path: "/home/user/.cache/irori/images/thumbs".into(),
                bytes: 100,
                note: ItemNote::ArtThumbnails,
            },
            "images/thumbs",
        ),
        (
            CleanupItem {
                path: "/home/user/.cache/irori/cache/stores".into(),
                bytes: 100,
                note: ItemNote::StoreCatalogs,
            },
            "cache/stores",
        ),
        (
            CleanupItem {
                path: "/home/user/.cache/mesa_shader_cache_db".into(),
                bytes: 100,
                note: ItemNote::DriverShaders,
            },
            "mesa_shader_cache_db",
        ),
    ];
    for (ci, forbidden) in cases {
        let label = item_label(&ci);
        assert!(
            !label.contains(forbidden),
            "label {label:?} should not expose internal path {forbidden:?}"
        );
    }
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

#[gpui_kit::test]
fn storage_keeps_games_and_selection_visible_with_the_map(cx: &mut gpui_kit::TestAppContext) {
    let (handle, panel) = crate::ui_tests::open(cx, StoragePanel::new);
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    let mut data = report(&["/p/A"], true);
    data.disks.push(DiskUsage {
        drive: irori_services_prefixes::storage::Drive {
            name: "Disk".into(),
            mount: "/".into(),
            total: 1024,
            free: 512,
        },
        games: vec![sized("example", 128, None)],
        support: Default::default(),
    });
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| p.set_report_for_test(data, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    assert_eq!(vcx.read(|cx| panel.read(cx).selected_cleanup_bytes()), 7);
    let map = vcx
        .debug_bounds("storage-map")
        .expect("map visible by default");
    let disk = vcx
        .debug_bounds("storage-disk-0")
        .expect("drive card visible");
    let rows = vcx
        .debug_bounds("storage-installed")
        .expect("searchable games visible");
    let summary = vcx
        .debug_bounds("storage-summary")
        .expect("selection before tabs");
    assert!(rows.top() >= map.bottom() && summary.bottom() <= map.top());
    assert!(
        (map.top() - disk.top()).abs() <= gpui_kit::px(1.),
        "Games by size card top ({:?}) should align with drive card top ({:?})",
        map.top(),
        disk.top()
    );

    // Clicking List switches the Games by size card body from treemap to ranked list.
    assert!(vcx.debug_bounds("storage-map-list").is_none());
    let list_tab = vcx
        .debug_bounds("storage-toggle-list")
        .expect("list toggle pill visible");
    vcx.simulate_click(list_tab.center(), gpui_kit::Modifiers::default());
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("storage-map-list").is_some(),
        "clicking List should render the ranked size list inside Games by size"
    );
    let map_tab = vcx
        .debug_bounds("storage-toggle-map")
        .expect("map toggle pill visible");
    vcx.simulate_click(map_tab.center(), gpui_kit::Modifiers::default());
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(vcx.debug_bounds("storage-map-list").is_none());

    // Installed games renders past 9 rows without clipping inside the card.
    let mut many = report(&[], false);
    many.disks.push(DiskUsage {
        drive: irori_services_prefixes::storage::Drive {
            name: "Disk".into(),
            mount: "/".into(),
            total: 1024 * 20,
            free: 1024,
        },
        games: (0..12)
            .map(|i| sized(&format!("game-{i}"), 128 * (12 - i as u64), None))
            .collect(),
        support: Default::default(),
    });
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| p.set_report_for_test(many, cx));
        w.refresh();
        let _ = w.draw(cx);
    });
    assert!(
        vcx.debug_bounds("storage-game-row-11").is_some(),
        "12th installed game row must render without getting cut off at 9 rows"
    );
}

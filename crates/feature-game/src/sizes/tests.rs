use super::*;
use irori_core::LanguageSize;

fn info() -> InstallInfo {
    InstallInfo {
        download_size: 100,
        disk_size: 200,
        ..Default::default()
    }
}

#[test]
fn manifest_totals_plus_selected_dlcs() {
    let mut dlcs = HashMap::new();
    dlcs.insert("a".to_string(), InstallSize::new(10, 20));
    dlcs.insert("b".to_string(), InstallSize::new(1, 2));
    let selected: BTreeSet<String> = ["a".to_string()].into();
    assert_eq!(
        install_size(&info(), None, &selected, &dlcs),
        InstallSize::new(110, 220)
    );
    // A selected DLC whose size is unknown adds nothing.
    let selected: BTreeSet<String> = ["c".to_string()].into();
    assert_eq!(
        install_size(&info(), None, &selected, &dlcs),
        InstallSize::new(100, 200)
    );
}

#[test]
fn per_language_sizes() {
    let mut i = info();
    i.language_sizes = vec![
        LanguageSize {
            language: "*".into(),
            download_size: 50,
            disk_size: 60,
        },
        LanguageSize {
            language: "en-US".into(),
            download_size: 5,
            disk_size: 6,
        },
        LanguageSize {
            language: "de-DE".into(),
            download_size: 7,
            disk_size: 8,
        },
    ];
    let none = BTreeSet::new();
    let sizes = HashMap::new();
    assert_eq!(
        install_size(&i, Some("de-de"), &none, &sizes),
        InstallSize::new(57, 68)
    );
    // Unknown language: shared files only.
    assert_eq!(
        install_size(&i, Some("fr-FR"), &none, &sizes),
        InstallSize::new(50, 60)
    );
    i.language_sizes.remove(0);
    // No shared entry and no match: fall back to the manifest totals.
    assert_eq!(
        install_size(&i, Some("fr-FR"), &none, &sizes),
        InstallSize::new(100, 200)
    );
}

#[test]
fn verdicts() {
    crate::i18n::register();
    let space = DiskSpace {
        free: 1000,
        total: 4000,
        writable: true,
    };
    assert_eq!(DiskVerdict::evaluate(None, 10), DiskVerdict::Unknown);
    assert_eq!(DiskVerdict::evaluate(Some(space), 0), DiskVerdict::Unknown);
    assert_eq!(
        DiskVerdict::evaluate(Some(space), 400),
        DiskVerdict::Fits { left_after: 600 }
    );
    assert_eq!(
        DiskVerdict::evaluate(Some(space), 1500),
        DiskVerdict::TooSmall { missing: 500 }
    );
    let ro = DiskSpace {
        writable: false,
        ..space
    };
    assert_eq!(DiskVerdict::evaluate(Some(ro), 1), DiskVerdict::NotWritable);
    assert!(
        DiskVerdict::TooSmall { missing: 2048 }
            .message(Some(space))
            .contains("2.0 KiB")
    );
}

#[test]
fn bar_fractions() {
    let space = DiskSpace {
        free: 1000,
        total: 4000,
        writable: true,
    };
    assert_eq!(disk_bar_fractions(space, 400), (0.75, 0.1));
    // The install segment never exceeds the free part.
    assert_eq!(disk_bar_fractions(space, 9000), (0.75, 0.25));
    assert_eq!(
        disk_bar_fractions(DiskSpace { total: 0, ..space }, 1),
        (0.0, 0.0)
    );
}

#[test]
fn remaining_after_resume() {
    assert_eq!(remaining(1000, None), 1000);
    assert_eq!(remaining(1000, Some(25.0)), 750);
    assert_eq!(remaining(1000, Some(150.0)), 0);
}

#[test]
fn labels() {
    assert_eq!(install_button_label("Install", 0), "Install");
    assert_eq!(
        install_button_label("Install", 3 * 1024 * 1024 * 1024),
        "Install · 3.0 GiB"
    );
}

#[cfg(windows)]
#[test]
fn readonly_directory_attribute_does_not_block_installation() {
    let dir = tempfile::tempdir().unwrap();
    let original = std::fs::metadata(dir.path()).unwrap().permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(dir.path(), readonly).unwrap();
    let result = disk_space(dir.path());
    std::fs::set_permissions(dir.path(), original).unwrap();
    assert!(result.unwrap().writable);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn real_disk_space() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("not/yet/created");
    assert_eq!(existing_ancestor(&missing).as_deref(), Some(dir.path()));
    let space = disk_space(&missing).unwrap();
    assert!(space.total >= space.free);
    assert!(space.writable);
}

#[test]
fn modify_verdict_does_not_double_count_installed_game() {
    let gib = 1024 * 1024 * 1024;
    let space = DiskSpace {
        free: 100 * gib,
        total: 500 * gib,
        writable: true,
    };
    // 140 GiB game already installed on a drive with 100 GiB free, no changes:
    // must NOT report "Short by 40 GiB".
    assert_eq!(
        modify_disk_verdict(Some(space), 140 * gib, 140 * gib, 0, 0),
        DiskVerdict::Fits {
            left_after: 100 * gib
        }
    );
    // Adding a 20 GiB DLC needs only 20 GiB extra.
    assert_eq!(
        modify_disk_verdict(Some(space), 160 * gib, 140 * gib, 20 * gib, 0),
        DiskVerdict::Fits {
            left_after: 80 * gib
        }
    );
    // Adding a 120 GiB DLC exceeds the 100 GiB free by 20 GiB.
    assert_eq!(
        modify_disk_verdict(Some(space), 260 * gib, 140 * gib, 120 * gib, 0),
        DiskVerdict::TooSmall { missing: 20 * gib }
    );
    // Removing a 30 GiB DLC increases free space after update.
    assert_eq!(
        modify_disk_verdict(Some(space), 110 * gib, 140 * gib, 0, 30 * gib),
        DiskVerdict::Fits {
            left_after: 130 * gib
        }
    );
    // When the store didn't record install_size_bytes (0), fall back to DLC delta.
    assert_eq!(
        modify_disk_verdict(Some(space), 140 * gib, 0, 0, 0),
        DiskVerdict::Fits {
            left_after: 100 * gib
        }
    );
    assert_eq!(
        modify_disk_verdict(Some(space), 145 * gib, 0, 5 * gib, 0),
        DiskVerdict::Fits {
            left_after: 95 * gib
        }
    );
    assert_eq!(
        modify_disk_verdict(Some(space), 145 * gib, 0, 120 * gib, 0),
        DiskVerdict::TooSmall { missing: 20 * gib }
    );
    // Read-only drive still reports NotWritable.
    let ro = DiskSpace {
        writable: false,
        ..space
    };
    assert_eq!(
        modify_disk_verdict(Some(ro), 140 * gib, 140 * gib, 0, 0),
        DiskVerdict::NotWritable
    );
    assert_eq!(
        modify_disk_verdict(None, 140 * gib, 140 * gib, 0, 0),
        DiskVerdict::Unknown
    );
}

#[test]
fn same_dir_normalizes_components() {
    assert!(same_dir(Path::new("/mnt/games/."), Path::new("/mnt/games")));
    assert!(!same_dir(Path::new("/mnt/games"), Path::new("/mnt/other")));
    #[cfg(windows)]
    assert!(same_dir(
        Path::new(r"c:\Games\Irori\"),
        Path::new(r"C:\Games\Irori")
    ));
}

#[test]
fn free_space_reads_without_creating_files() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = free_space(&dir.path().join("child")).unwrap();
    assert!(bytes > 0);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn bar_summaries_cover_every_verdict() {
    crate::i18n::register();
    let gib = 1024 * 1024 * 1024;
    let space = DiskSpace {
        free: 100 * gib,
        total: 500 * gib,
        writable: true,
    };
    let fits = bar_summary(
        DiskVerdict::Fits {
            left_after: 80 * gib,
        },
        Some(space),
        20 * gib,
    );
    assert!(fits.contains("20.0 GiB"), "{fits}");
    assert!(fits.contains("80.0 GiB"), "{fits}");

    let short = bar_summary(DiskVerdict::TooSmall { missing: 12 * gib }, Some(space), 0);
    assert!(short.contains("12.0 GiB"), "{short}");

    let ro = bar_summary(DiskVerdict::NotWritable, Some(space), 10 * gib);
    assert!(!ro.is_empty());

    let unknown_known_space = bar_summary(DiskVerdict::Unknown, Some(space), 0);
    assert!(
        unknown_known_space.contains(&format_bytes(space.free)),
        "{unknown_known_space}"
    );
    assert!(
        unknown_known_space.contains(&format_bytes(space.total)),
        "{unknown_known_space}"
    );

    let checking = bar_summary(DiskVerdict::Unknown, None, 0);
    assert!(!checking.is_empty());
}

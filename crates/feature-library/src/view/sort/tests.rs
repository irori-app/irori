use super::*;

#[test]
fn all_sorts_and_groups_cover_every_option() {
    assert_eq!(ALL_SORTS.len(), LibrarySort::ALL.len());
    for s in LibrarySort::ALL {
        assert!(ALL_SORTS.contains(&s), "missing sort {s:?}");
    }
    assert_eq!(ALL_GROUPS.len(), Grouping::ALL.len());
    for g in Grouping::ALL {
        assert!(ALL_GROUPS.contains(&g), "missing grouping {g:?}");
    }
    assert!(PANEL_GROUPS.contains(&Grouping::Installed));
    for (ix, g) in PANEL_GROUPS.iter().enumerate() {
        assert!(Grouping::ALL.contains(g), "unknown panel grouping {g:?}");
        assert!(
            !PANEL_GROUPS[..ix].contains(g),
            "duplicate panel grouping {g:?}"
        );
    }
}

#[test]
fn direction_mapping_matches_each_sort_orders_natural_direction() {
    for asc_natural in [LibrarySort::Title, LibrarySort::InstalledFirst] {
        assert!(sort_is_ascending(asc_natural, false));
        assert!(!sort_is_ascending(asc_natural, true));
        assert!(!descending_for_direction(asc_natural, true));
        assert!(descending_for_direction(asc_natural, false));
    }
    for desc_natural in [
        LibrarySort::LastPlayed,
        LibrarySort::Playtime,
        LibrarySort::InstallSize,
        LibrarySort::ReleaseDate,
        LibrarySort::DateAdded,
        LibrarySort::Score,
        LibrarySort::Rating,
        LibrarySort::TimesPlayed,
        LibrarySort::RecentActivity,
    ] {
        assert!(!sort_is_ascending(desc_natural, false));
        assert!(sort_is_ascending(desc_natural, true));
        assert!(descending_for_direction(desc_natural, true));
        assert!(!descending_for_direction(desc_natural, false));
    }
}

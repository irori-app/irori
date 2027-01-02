use super::*;
use crate::filter::tests::game;
use irori_services::StoreFilter;

#[test]
fn active_tab_matches_presets_and_collections_across_sort_and_group() {
    let smart = vec!["s-souls".to_string()];

    assert_eq!(
        active_tab_for(&ViewFilter::default(), None, &smart),
        Some(TabKey::All)
    );
    // Customizing sort/group/query inside All keeps All active.
    assert_eq!(
        active_tab_for(
            &ViewFilter {
                query: "hades".into(),
                sort: LibrarySort::Score,
                descending: true,
                group: Grouping::Status,
                ..Default::default()
            },
            Some(&TabKey::All),
            &smart
        ),
        Some(TabKey::All)
    );
    // Customizing sort/group inside RecentlyAdded keeps RecentlyAdded active.
    assert_eq!(
        active_tab_for(
            &ViewFilter {
                sort: LibrarySort::Playtime,
                group: Grouping::Genre,
                ..Default::default()
            },
            Some(&TabKey::RecentlyAdded),
            &smart
        ),
        Some(TabKey::RecentlyAdded)
    );
    // Cold start on default DateAdded resolves to RecentlyAdded.
    assert_eq!(
        active_tab_for(&PresetChip::RecentlyAdded.filter(), None, &smart),
        Some(TabKey::RecentlyAdded)
    );
    assert_eq!(
        active_tab_for(
            &ViewFilter {
                query: "hades".into(),
                install: InstallFilter::Installed,
                sort: LibrarySort::LastPlayed,
                ..Default::default()
            },
            Some(&TabKey::Installed),
            &smart
        ),
        Some(TabKey::Installed)
    );
    assert_eq!(
        active_tab_for(
            &ViewFilter {
                favourites_only: true,
                group: Grouping::Store,
                ..Default::default()
            },
            None,
            &smart
        ),
        Some(TabKey::Favorites)
    );
    assert_eq!(
        active_tab_for(
            &ViewFilter {
                sort: LibrarySort::Score,
                descending: true,
                ..collection_filter("s-souls")
            },
            Some(&TabKey::Collection("s-souls".into())),
            &smart
        ),
        Some(TabKey::Collection("s-souls".into()))
    );
    // Extra narrowing filters from the Filters popover leave no tab active.
    assert_eq!(
        active_tab_for(
            &ViewFilter {
                store: StoreFilter::Store(Runner::Gog),
                ..Default::default()
            },
            Some(&TabKey::All),
            &smart
        ),
        None
    );
    assert_eq!(
        active_tab_for(
            &ViewFilter {
                install: InstallFilter::Installed,
                favourites_only: true,
                ..Default::default()
            },
            Some(&TabKey::Installed),
            &smart
        ),
        None
    );
}

#[test]
fn chip_counts_match_grid_and_cache_by_revision() {
    let games = vec![
        game(Runner::Gog, "1", "Witcher", true),
        game(Runner::Legendary, "a", "Hades", true),
        game(Runner::Legendary, "b", "Celeste", false),
        game(Runner::Steam, "s", "Hidden Game", true),
    ];
    let snapshot = crate::filter::tests::snapshot(games);
    let mut user = UserData::default();
    user.favourites.insert("legendary:a".into());
    user.hidden.insert("steam:s".into());
    let user = Arc::new(user);
    let categories = Arc::new(CategoryIndex::default());
    let stores = vec![Runner::Gog, Runner::Legendary, Runner::Steam];
    let updates = HashSet::new();
    let missing = HashSet::new();

    let mut cache = ChipCountCache::default();
    let smart_ids = Vec::new();
    let inputs = ChipCountInputs {
        smart_ids: &smart_ids,
        stores: &stores,
        library: &snapshot,
        user: &user,
        categories: &categories,
        updates: &updates,
        missing: &missing,
    };
    let counts = cache.get(&inputs);
    assert_eq!(counts.preset(PresetChip::All), Some(3));
    assert_eq!(counts.preset(PresetChip::Installed), Some(2));
    assert_eq!(counts.preset(PresetChip::Favourites), Some(1));
    assert_eq!(counts.preset(PresetChip::RecentlyAdded), None);
    assert_eq!(cache.computes(), 1);

    // Same inputs hit cache.
    let _ = cache.get(&inputs);
    assert_eq!(cache.computes(), 1);

    // New library revision invalidates cache.
    let mut next = crate::filter::tests::snapshot(vec![game(Runner::Gog, "1", "Witcher", true)]);
    next.revision = 2;
    let next_inputs = ChipCountInputs {
        library: &next,
        ..inputs
    };
    let counts = cache.get(&next_inputs);
    assert_eq!(counts.preset(PresetChip::All), Some(1));
    assert_eq!(cache.computes(), 2);
}

#[test]
fn emulated_preset_defaults_to_system_grouping_and_matches_when_ungrouped() {
    let default_filter = PresetChip::Emulated.filter();
    assert_eq!(default_filter.group, Grouping::System);
    assert_eq!(
        active_tab_for(&default_filter, None, &[]),
        Some(TabKey::Emulated)
    );
    let ungrouped = ViewFilter {
        group: Grouping::None,
        ..default_filter
    };
    assert_eq!(
        active_tab_for(&ungrouped, Some(&TabKey::Emulated), &[]),
        Some(TabKey::Emulated)
    );
}

#[test]
fn active_filter_chips_omit_active_tab_criterion_and_remove_individually() {
    crate::i18n::register();
    let user = UserData::default();

    // Installed tab alone produces no redundant filter chip.
    let installed = PresetChip::Installed.filter();
    assert!(active_filter_chips(&installed, Some(&TabKey::Installed), &user).is_empty());

    // Adding a store criterion drops active_tab and surfaces both chips;
    // removing the store chip restores Installed cleanly.
    let mut combined = installed.clone();
    combined.store = StoreFilter::Store(Runner::Steam);
    let chips = active_filter_chips(&combined, None, &user);
    assert_eq!(chips.len(), 2);
    assert_eq!(chips[0].kind, FilterChipKind::Store);
    assert_eq!(chips[1].kind, FilterChipKind::Install);

    remove_filter_chip(&mut combined, FilterChipKind::Store);
    assert_eq!(combined, installed);
    assert!(active_filter_chips(&combined, Some(&TabKey::Installed), &user).is_empty());

    let mut ddraw = ViewFilter {
        cnc_ddraw_only: true,
        ..Default::default()
    };
    let ddraw_chips = active_filter_chips(&ddraw, None, &user);
    assert_eq!(ddraw_chips.len(), 1);
    assert_eq!(ddraw_chips[0].kind, FilterChipKind::CncDdraw);
    assert_eq!(ddraw_chips[0].kind.id(), "cnc-ddraw");
    remove_filter_chip(&mut ddraw, FilterChipKind::CncDdraw);
    assert!(!ddraw.cnc_ddraw_only);
    assert!(active_filter_chips(&ddraw, None, &user).is_empty());
}

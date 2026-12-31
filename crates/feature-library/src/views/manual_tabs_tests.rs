use super::*;
use crate::chips::{active_tab_for_collections, manual_collection_filter};

#[test]
fn manual_collections_appear_after_favorites_and_match_active_tab() {
    let mut views = SavedViews::default();
    let cols = vec![
        TabKey::Collection("smart-1".into()),
        TabKey::ManualCollection("Steam RPG".into()),
    ];
    let tabs = views.resolved_tabs_all(&cols);
    assert_eq!(
        tabs,
        vec![
            TabKey::All,
            TabKey::Installed,
            TabKey::Favorites,
            TabKey::Collection("smart-1".into()),
            TabKey::ManualCollection("Steam RPG".into()),
            TabKey::RecentlyAdded,
        ]
    );
    let filter = manual_collection_filter("Steam RPG");
    assert_eq!(
        active_tab_for_collections(&filter, None, &cols),
        Some(TabKey::ManualCollection("Steam RPG".into()))
    );
    assert!(views.set_tab_hidden_all(&TabKey::ManualCollection("Steam RPG".into()), true, &cols));
    assert!(
        !views
            .visible_tabs_all(&cols)
            .contains(&TabKey::ManualCollection("Steam RPG".into()))
    );
}

#[test]
fn emulated_tab_reorders_persists_and_stays_independent_of_recently_added() {
    let mut views = SavedViews::default();
    let cols = vec![TabKey::Collection("smart-1".into())];

    // Default placement inserts Emulated right before RecentlyAdded.
    assert_eq!(
        views.resolved_tabs_with_emulated(&cols, true),
        vec![
            TabKey::All,
            TabKey::Installed,
            TabKey::Favorites,
            TabKey::Collection("smart-1".into()),
            TabKey::Emulated,
            TabKey::RecentlyAdded,
        ]
    );
    // When no emulated games exist, Emulated is omitted.
    assert!(
        !views
            .resolved_tabs_with_emulated(&cols, false)
            .contains(&TabKey::Emulated)
    );

    // Drag Emulated to the very front (index 0).
    assert!(views.move_tab_with_emulated(&TabKey::Emulated, &TabKey::All, &cols, true));
    assert_eq!(
        views.resolved_tabs_with_emulated(&cols, true),
        vec![
            TabKey::Emulated,
            TabKey::All,
            TabKey::Installed,
            TabKey::Favorites,
            TabKey::Collection("smart-1".into()),
            TabKey::RecentlyAdded,
        ]
    );

    // Moving RecentlyAdded does not drag Emulated along with it.
    assert!(views.move_tab_with_emulated(&TabKey::RecentlyAdded, &TabKey::Installed, &cols, true));
    assert_eq!(
        views.resolved_tabs_with_emulated(&cols, true)[0],
        TabKey::Emulated
    );

    // Dragging another tab onto Emulated also persists cleanly.
    assert!(views.move_tab_with_emulated(&TabKey::Favorites, &TabKey::Emulated, &cols, true));
    assert_eq!(
        views.resolved_tabs_with_emulated(&cols, true)[..2],
        [TabKey::Favorites, TabKey::Emulated]
    );

    // JSON round-trip preserves Emulated's saved slot.
    let json = serde_json::to_string(&views).unwrap();
    let back: SavedViews = serde_json::from_str(&json).unwrap();
    assert_eq!(
        back.resolved_tabs_with_emulated(&cols, true),
        views.resolved_tabs_with_emulated(&cols, true)
    );

    // Reordering other tabs while emulated games are temporarily absent
    // preserves Emulated's saved slot once emulated games return.
    let mut temp_absent = back.clone();
    assert!(temp_absent.move_tab_with_emulated(&TabKey::All, &TabKey::Installed, &cols, false));
    assert_eq!(
        temp_absent.resolved_tabs_with_emulated(&cols, true)[1],
        TabKey::Emulated
    );

    // Minimum-one visible tab guard accounts for Emulated when present.
    let mut only_emulated = SavedViews::default();
    for tab in [
        TabKey::All,
        TabKey::Installed,
        TabKey::Favorites,
        TabKey::RecentlyAdded,
    ] {
        assert!(only_emulated.set_tab_hidden_with_emulated(&tab, true, &[], true));
    }
    assert_eq!(
        only_emulated.visible_tabs_with_emulated(&[], true),
        vec![TabKey::Emulated]
    );
    assert!(!only_emulated.set_tab_hidden_with_emulated(&TabKey::Emulated, true, &[], true));
}

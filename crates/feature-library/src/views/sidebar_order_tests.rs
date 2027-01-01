use super::*;

#[test]
fn default_order_preserves_presets_then_categories_and_omits_json_field() {
    let mut views = SavedViews::default();
    views.set_preset_pinned(&TabKey::Installed, true);
    views.set_preset_pinned(&TabKey::Favorites, true);
    let cats = vec![
        TabKey::ManualCollection("Co-op".into()),
        TabKey::Collection("smart-1".into()),
    ];

    assert_eq!(
        views.resolved_sidebar_pins(&cats),
        vec![
            TabKey::Installed,
            TabKey::Favorites,
            TabKey::ManualCollection("Co-op".into()),
            TabKey::Collection("smart-1".into()),
        ]
    );
    let raw = serde_json::to_value(&views).unwrap();
    assert!(raw.get("pinnedSidebarOrder").is_none());
}

#[test]
fn move_sidebar_pin_mixes_presets_and_collections_and_survives_rename_and_unpin() {
    let mut views = SavedViews::default();
    views.set_preset_pinned(&TabKey::Installed, true);
    views.set_preset_pinned(&TabKey::Favorites, true);
    let coop = TabKey::ManualCollection("Co-op".into());
    let smart = TabKey::Collection("smart-1".into());
    let cats = vec![coop.clone(), smart.clone()];

    // Move smart collection ahead of Installed preset.
    assert!(views.move_sidebar_pin(&smart, &TabKey::Installed, &cats));
    assert_eq!(
        views.resolved_sidebar_pins(&cats),
        vec![
            smart.clone(),
            TabKey::Installed,
            TabKey::Favorites,
            coop.clone()
        ]
    );

    // Move Installed preset after Co-op (to the end).
    assert!(views.move_sidebar_pin(&TabKey::Installed, &coop, &cats));
    assert_eq!(
        views.resolved_sidebar_pins(&cats),
        vec![
            smart.clone(),
            TabKey::Favorites,
            coop.clone(),
            TabKey::Installed
        ]
    );

    // Moving onto self or an unpinned entry is a no-op.
    assert!(!views.move_sidebar_pin(&smart, &smart, &cats));
    assert!(!views.move_sidebar_pin(&TabKey::All, &smart, &cats));

    // Renaming a manual collection keeps its slot.
    assert!(views.rename_manual_sidebar_pin("Co-op", "Couch Co-op"));
    let renamed_coop = TabKey::ManualCollection("Couch Co-op".into());
    let cats_after_rename = vec![renamed_coop.clone(), smart.clone()];
    assert_eq!(
        views.resolved_sidebar_pins(&cats_after_rename),
        vec![
            smart.clone(),
            TabKey::Favorites,
            renamed_coop.clone(),
            TabKey::Installed,
        ]
    );

    // Newly pinned preset appends to the end of custom order.
    assert!(views.set_preset_pinned(&TabKey::All, true));
    assert_eq!(
        views.resolved_sidebar_pins(&cats_after_rename),
        vec![
            smart.clone(),
            TabKey::Favorites,
            renamed_coop.clone(),
            TabKey::Installed,
            TabKey::All,
        ]
    );

    // Unpinning a preset removes it from custom order cleanly.
    assert!(views.set_preset_pinned(&TabKey::Favorites, false));
    assert_eq!(
        views.resolved_sidebar_pins(&cats_after_rename),
        vec![smart, renamed_coop, TabKey::Installed, TabKey::All,]
    );
}

use super::*;

#[test]
fn hidden_tab_keys_includes_hidden_emulated_tab() {
    let mut saved = views::SavedViews::default();
    assert!(hidden_tab_keys(&saved, &[]).is_empty());

    assert!(saved.set_tab_hidden_all(&TabKey::Emulated, true, &[]));
    assert_eq!(hidden_tab_keys(&saved, &[]), vec![TabKey::Emulated]);

    assert!(saved.set_tab_hidden_all(&TabKey::Emulated, false, &[]));
    assert!(hidden_tab_keys(&saved, &[]).is_empty());
}

#[test]
fn dragged_tab_sidebar_pin_resolves_presets_and_collections() {
    let dragged = |key: TabKey| DraggedTab {
        key,
        icon: IconName::Folder,
        tint: None,
        label: "Tab".into(),
    };
    assert_eq!(
        dragged(TabKey::All).sidebar_pin(),
        Some(crate::SidebarPin::All)
    );
    assert_eq!(
        dragged(TabKey::Installed).sidebar_pin(),
        Some(crate::SidebarPin::Installed)
    );
    assert_eq!(
        dragged(TabKey::Favorites).sidebar_pin(),
        Some(crate::SidebarPin::Favorites)
    );
    assert_eq!(
        dragged(TabKey::Emulated).sidebar_pin(),
        Some(crate::SidebarPin::Emulated)
    );
    assert_eq!(
        dragged(TabKey::RecentlyAdded).sidebar_pin(),
        Some(crate::SidebarPin::RecentlyAdded)
    );
    assert_eq!(
        dragged(TabKey::Collection("smart-1".into())).sidebar_pin(),
        Some(crate::SidebarPin::Category(CategoryRef::Smart(
            "smart-1".into()
        )))
    );
    assert_eq!(
        dragged(TabKey::ManualCollection("RPG".into())).sidebar_pin(),
        Some(crate::SidebarPin::Category(CategoryRef::Manual(
            "RPG".into()
        )))
    );
    assert_eq!(dragged(TabKey::View(1)).sidebar_pin(), None);
}

use super::{LibraryControl::*, *};
use crate::settings::UiPrefs;

#[test]
fn toolbar_defaults_and_malformed_layout_preserve_other_preferences() {
    let json = serde_json::to_value(UiPrefs::default()).unwrap();
    assert!(json.get("libraryToolbar").is_none());
    let prefs: UiPrefs = serde_json::from_str(
        r#"{"libraryQuickControls":false,"libraryToolbar":[{"key":"future"}]}"#,
    )
    .unwrap();
    assert!(prefs.library_toolbar.is_empty());
    assert!(!prefs.library_quick_controls);
}

#[test]
fn toolbar_keeps_independent_sizes_and_rows_after_reload() {
    let manual = Tab(TabKey::ManualCollection("RPG".into()));
    let smart = Tab(TabKey::Collection("RPG".into()));
    let mut slots: Vec<_> = [manual.clone(), smart.clone(), Search, Filters]
        .into_iter()
        .map(Placement::new)
        .collect();
    slots[0].resize(true, 4);
    slots[1].resize(false, 5);
    slots[3].row = 1;
    LibraryToolbar::move_to(&mut slots, 2, 3);
    let prefs = UiPrefs {
        library_toolbar: LibraryToolbar(slots.into()),
        ..Default::default()
    };
    let loaded: UiPrefs = serde_json::from_value(serde_json::to_value(prefs).unwrap()).unwrap();
    let layout = loaded.library_toolbar;
    assert_eq!(layout.get(&manual).unwrap().width_rem(), Some(11.));
    assert_eq!(layout.get(&smart).unwrap().height_rem(), Some(3.));
    assert_eq!(layout.get(&smart).unwrap().width_rem(), None);
    assert_eq!(layout.get(&Search).unwrap().row, 1);
    let result = layout.arrange(vec![(Search, 0), (Filters, 1), (smart, 2), (Refresh, 3)]);
    assert_eq!(
        result.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        [2, 3, 1, 0]
    );
}

#[test]
fn toolbar_bounds_untrusted_dimensions_and_skips_duplicate_controls() {
    let slot = Placement {
        hidden: false,
        caption: None,
        key: Search,
        row: 255,
        width: Some(0),
        height: Some(255),
    };
    let layout = LibraryToolbar(vec![slot.clone(), slot].into());
    let result = layout.arrange(vec![(Search, ())]);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].0.row, 2);
    assert_eq!(result[0].0.width_rem(), Some(1.5));
    assert_eq!(result[0].0.height_rem(), Some(5.));
}

#[test]
fn toolbar_dragging_new_tab_preserves_actions_and_target_row() {
    let mut target = Placement::new(Tab(TabKey::Installed));
    target.row = 2;
    let layout = LibraryToolbar(vec![Placement::new(Search), target].into());
    let moved = layout
        .move_tab(&TabKey::Favorites, &TabKey::Installed)
        .unwrap();
    assert_eq!(moved.0[0].key, Search);
    assert_eq!(moved.0[1].key, Tab(TabKey::Favorites));
    assert_eq!(moved.0[1].row, 2);
    assert_eq!(layout.0.len(), 2);
}

#[test]
fn toolbar_hidden_tabs_are_skipped_by_controller_and_extra_actions_opt_in() {
    let mut first = Placement::new(Tab(TabKey::Installed));
    first.hidden = true;
    let layout = LibraryToolbar(vec![first, Placement::new(Tab(TabKey::Favorites))].into());
    assert_eq!(
        layout.visible_tabs(vec![TabKey::All, TabKey::Installed, TabKey::Favorites]),
        [TabKey::Favorites, TabKey::All]
    );
    for key in [Clock, Settings, Downloads, Selection] {
        assert!(Placement::new(key).hidden);
    }
    let old: Placement = serde_json::from_str(r#"{"key":"search","row":1}"#).unwrap();
    assert!(!old.hidden);
    assert_eq!(old.caption, None);
}

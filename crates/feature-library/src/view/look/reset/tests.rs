use super::*;
#[test]
fn backdrop_reset_undo_preserves_game_page_and_distinct_blur_choice() {
    use irori_settings_schema::settings::LibraryBackgroundBlur;
    let mut ui = UiPrefs {
        library_background_blur: LibraryBackgroundBlur::Sharp,
        hero_banner_strength: 0,
        show_hero_logos: false,
        ..UiPrefs::default()
    };
    let original = ui.clone();
    copy_section(&mut ui, &Default::default(), LookTab::Backdrop);
    assert_eq!(ui.library_background_blur, LibraryBackgroundBlur::Standard);
    assert_eq!(ui.hero_banner_strength, 0);
    assert!(!ui.show_hero_logos);
    copy_section(&mut ui, &original, LookTab::Backdrop);
    assert_eq!(ui, original);
}

#[test]
fn cards_reset_preserves_density_and_sort() {
    let mut prefs = TabViewPrefs {
        descending: Some(true),
        tile_size: Some(11.),
        cover_shape: Some(Default::default()),
        emulated_physical_media: Some(true),
        ..Default::default()
    };
    copy_tab(&mut prefs, &TabViewPrefs::default(), LookTab::Cards);
    assert!(prefs.cover_shape.is_none());
    assert!(prefs.emulated_physical_media.is_none());
    assert_eq!(prefs.tile_size, Some(11.));
    assert_eq!(prefs.descending, Some(true));
    let mut ui = UiPrefs::default();
    ui.tile_size = 13.;
    ui.cover_playtime = !ui.cover_playtime;
    ui.emulated_physical_media = true;
    let original = ui.clone();
    copy_section(&mut ui, &Default::default(), LookTab::Cards);
    assert_eq!(ui.tile_size, 13.);
    assert_ne!(ui.cover_playtime, original.cover_playtime);
    assert!(!ui.emulated_physical_media);
    copy_section(&mut ui, &original, LookTab::Cards);
    assert_eq!(ui, original);
}

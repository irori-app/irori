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

#[test]
fn resetting_art_then_undoing_keeps_list_and_focus_independent() {
    let saved = TabViewPrefs {
        grid_icons: Some(true),
        grid_icon_style: Some(Default::default()),
        list_icons: Some(true),
        focus_sidebar_mode: Some(FocusSidebarMode::Icons),
        ..Default::default()
    };
    let mut tab = saved.clone();
    copy_tab(&mut tab, &Default::default(), LookTab::Cards);
    assert_eq!(tab.grid_icons, None);
    assert_eq!(tab.list_icons, Some(true));
    assert_eq!(tab.focus_sidebar_mode, Some(FocusSidebarMode::Icons));
    copy_tab(&mut tab, &saved, LookTab::Cards);
    assert_eq!(tab, saved);
    copy_tab(&mut tab, &Default::default(), LookTab::Layout);
    assert_eq!(tab.grid_icons, Some(true));
    assert!(tab.list_icons.is_none() && tab.focus_sidebar_mode.is_none());
}

#[gpui_kit::test]
fn icon_choices_survive_layout_and_tab_changes_without_overwriting_posters(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{AppContext as _, WindowOptions};
    use irori_settings_schema::{FocusCoverSize as Size, IconStyle, ListRowSize};

    let _backend = crate::ui_tests::start(cx);
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
                cx.new(|cx| LibraryView::new(w, cx))
            })
        })
        .unwrap();
    let style = IconStyle {
        size: Size::Small,
        hide_titles: true,
    };
    let collection = TabKey::Collection("rpg".into());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.active_tab = Some(collection.clone());
            v.set_layout(LibraryLayout::Grid, cx);
            v.set_cover_shape(CoverShape::Banner, cx);
            v.set_tile_size(13.5, cx);
            v.enable_grid_icons(cx);
            assert_eq!(v.icon_style(), Some(IconStyle::default()));
            v.set_icon_style(false, style, cx);
        })
    });
    let draw = |cx: &mut gpui_kit::TestAppContext| {
        cx.update_window(window, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    draw(cx);
    cx.update_window(window, |_, w, cx| {
        view.read(cx).grid_focus_handle().focus(w, cx)
    })
    .unwrap();
    draw(cx);
    cx.simulate_keystrokes(window, "down right");
    draw(cx);
    let selected = cx
        .read(|cx| view.read(cx).focused_game().cloned())
        .expect("keyboard selected a game");
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.set_layout(LibraryLayout::List, cx);
            assert!(!v.icons.list_icons);
            v.set_list_icons(true, cx);
            for row in [
                ListRowSize::Large,
                ListRowSize::Compact,
                ListRowSize::Medium,
            ] {
                v.set_list_row_size(row, cx);
                assert!(v.icons.list_icons);
                assert_eq!(v.list_row_size, row);
            }
            v.set_layout(LibraryLayout::Focus, cx);
            v.set_focus_cover_size(Size::Small, cx);
            v.set_focus_sidebar_mode(FocusSidebarMode::Icons, cx);
            assert_eq!(v.icon_style(), Some(IconStyle::default()));
            v.set_icon_style(
                true,
                IconStyle {
                    size: Size::Large,
                    ..Default::default()
                },
                cx,
            );
        })
    });
    draw(cx);
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            assert_eq!(v.focused_game(), Some(&selected));
            v.restore_tab_visuals(&TabKey::All, None, cx);
            assert!(!v.icons.list_icons && !v.icons.grid_icons);
            v.restore_tab_visuals(&collection, None, cx);
            assert_eq!(v.icon_style().unwrap().size, Size::Large);
            v.set_focus_sidebar_mode(FocusSidebarMode::List, cx);
            assert_eq!(v.icon_style(), None);
            v.set_focus_sidebar_mode(FocusSidebarMode::Covers, cx);
            assert_eq!(v.focus_cover_size, Size::Small);
            v.set_layout(LibraryLayout::Grid, cx);
            assert_eq!(v.icon_style(), Some(style));
            v.set_cover_shape(CoverShape::Banner, cx);
            assert_eq!(v.icon_style(), None);
            assert!(v.icons.list_icons);
            assert_eq!(v.cover_shape, CoverShape::Banner);
            assert!((v.tile_rem - 13.5).abs() < 0.001);
            v.enable_grid_icons(cx);
            assert_eq!(v.icon_style(), Some(style));
        })
    });
}

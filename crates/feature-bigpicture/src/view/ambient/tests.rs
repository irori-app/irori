use super::*;
use irori_ui_bigpicture::types::HomeFocus;

#[test]
fn fits_all_video_ratios_inside_card_bounds() {
    let (w16, h16) = fit_box(40.0, 20.0, 16.0 / 9.0);
    assert!((w16 / h16 - 16.0 / 9.0).abs() < 0.001);
    assert!(w16 <= 40.01 && h16 <= 20.01);

    let (w43, h43) = fit_box(40.0, 20.0, 4.0 / 3.0);
    assert!((w43 / h43 - 4.0 / 3.0).abs() < 0.001);
    assert!((h43 - 20.0).abs() < 0.001);

    let (w34, h34) = fit_box(40.0, 20.0, 3.0 / 4.0);
    assert!((w34 - 15.0).abs() < 0.001);
    assert!((h34 - 20.0).abs() < 0.001);

    let (wn, hn) = fit_box(16.0, 20.0, 16.0 / 9.0);
    assert!((wn - 16.0).abs() < 0.001);
    assert!((hn - 9.0).abs() < 0.001);
}

#[test]
fn right_anchors_backdrop_only_when_screen_is_wider_than_video() {
    // 16:9 video on 16:9 screen -> full-bleed (None).
    assert_eq!(backdrop_preview_width(1920.0, 1080.0, 16.0 / 9.0), None);
    // 16:9 video on 16:10 Steam Deck -> full-bleed (None).
    assert_eq!(backdrop_preview_width(1280.0, 800.0, 16.0 / 9.0), None);
    // 16:9 video on 21:9 ultrawide -> right-anchored 1920px wide.
    let uw = backdrop_preview_width(2560.0, 1080.0, 16.0 / 9.0).unwrap();
    assert!((uw - 1920.0).abs() < 1.0);
    // 4:3 retro video on 16:9 (Wall/Library) -> right-anchored 1440px wide.
    let retro = backdrop_preview_width(1920.0, 1080.0, 4.0 / 3.0).unwrap();
    assert!((retro - 1440.0).abs() < 1.0);
}

#[test]
fn theater_dim_applies_only_to_cinema_and_shelves_backdrop_video() {
    assert!(should_theater_dim(
        Tab::Home,
        HomeLayout::Cinema,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(should_theater_dim(
        Tab::Home,
        HomeLayout::Shelves,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Wall,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Compact,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Spotlight,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Library,
        HomeLayout::Cinema,
        HomeFocus::Games,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Cinema,
        HomeFocus::ShelfBar,
        false,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Cinema,
        HomeFocus::Games,
        true,
        true
    ));
    assert!(!should_theater_dim(
        Tab::Home,
        HomeLayout::Cinema,
        HomeFocus::Games,
        false,
        false
    ));
}

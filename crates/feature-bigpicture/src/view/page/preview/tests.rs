use super::*;
use irori_core::{ExtraInfo, GameInfo};

#[test]
fn preview_art_prefers_screenshot_then_hero_then_wide() {
    let mut g = GameInfo {
        art_wide: Some("https://example.test/wide.jpg".into()),
        ..Default::default()
    };
    assert_eq!(preview_art(&g), Some("https://example.test/wide.jpg"));
    g.art_background = Some("https://example.test/hero.jpg".into());
    assert_eq!(preview_art(&g), Some("https://example.test/hero.jpg"));
    g.extra = Some(ExtraInfo {
        screenshots: vec!["https://example.test/shot.jpg".into()],
        ..Default::default()
    });
    assert_eq!(preview_art(&g), Some("https://example.test/shot.jpg"));
}

#[test]
fn shorten_path_keeps_last_two_segments() {
    assert_eq!(
        shorten_path("/home/edward/.steam/steam/steamapps/common/Crisol"),
        ".../common/Crisol"
    );
    assert_eq!(
        shorten_path("C:\\Program Files\\Games\\Hades\\"),
        "...\\Games\\Hades"
    );
    assert_eq!(shorten_path("/games/Hades"), "/games/Hades");
    assert_eq!(shorten_path(""), "");
}

use irori_extras::libretro_thumbs::ThumbMatch;
use irori_extras::web_images::WebImage;

use super::web_fallback::{WebSlot, build_web_query, filter_web_images};
use super::{FetchSource, FetchedArt};

fn web_img(url: &str, width: u32, height: u32) -> WebImage {
    WebImage {
        image_url: url.into(),
        thumb_url: format!("{url}.thumb"),
        width,
        height,
    }
}

#[test]
fn web_query_appends_system_name_once_and_uses_slot_suffix() {
    assert_eq!(
        build_web_query("Pokemon Yellow", Some("Game Boy"), WebSlot::Cover),
        "\"Pokemon Yellow Game Boy\" game cover"
    );
    assert_eq!(
        build_web_query("Pokemon Yellow Game Boy", Some("Game Boy"), WebSlot::Cover),
        "\"Pokemon Yellow Game Boy\" game cover"
    );
    assert_eq!(
        build_web_query("Pokemon Yellow", Some("Game Boy"), WebSlot::Banner),
        "\"Pokemon Yellow Game Boy\" wallpaper"
    );
    assert_eq!(
        build_web_query("Pokemon Yellow", Some("Game Boy"), WebSlot::Icon),
        "\"Pokemon Yellow Game Boy\" game icon"
    );
    assert_eq!(build_web_query("   ", Some("Game Boy"), WebSlot::Cover), "");
}

#[test]
fn web_filter_rejects_tiny_and_bad_aspect_images_and_ranks_best_first() {
    let cover_candidates = vec![
        web_img("https://x/tiny.png", 100, 120),
        web_img("https://x/strip.png", 1200, 200),
        web_img("https://x/wide.png", 800, 450),
        web_img("https://x/box.png", 600, 900),
        web_img("https://x/unknown.png", 0, 0),
    ];
    let covers = filter_web_images(cover_candidates, WebSlot::Cover, 10);
    let urls: Vec<&str> = covers.iter().map(|i| i.image_url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://x/box.png",
            "https://x/wide.png",
            "https://x/unknown.png"
        ]
    );

    let banner_candidates = vec![
        web_img("https://x/small.png", 200, 100),
        web_img("https://x/portrait.png", 600, 900),
        web_img("https://x/square.png", 500, 500),
        web_img("https://x/hero.png", 1920, 620),
    ];
    let banners = filter_web_images(banner_candidates, WebSlot::Banner, 10);
    let urls: Vec<&str> = banners.iter().map(|i| i.image_url.as_str()).collect();
    assert_eq!(urls, ["https://x/hero.png", "https://x/square.png"]);

    let icon_candidates = vec![
        web_img("https://x/tiny_icon.png", 32, 32),
        web_img("https://x/too_wide.png", 600, 200),
        web_img("https://x/rect_icon.png", 256, 180),
        web_img("https://x/sq_icon.png", 512, 512),
    ];
    let icons = filter_web_images(icon_candidates, WebSlot::Icon, 10);
    let urls: Vec<&str> = icons.iter().map(|i| i.image_url.as_str()).collect();
    assert_eq!(urls, ["https://x/sq_icon.png", "https://x/rect_icon.png"]);
}

#[test]
fn available_sources_prioritize_emulation_sources_when_emulated() {
    assert_eq!(
        super::search::available_sources_for(true, false, false, false),
        [FetchSource::All, FetchSource::Libretro, FetchSource::Steam]
    );
    assert_eq!(
        super::search::available_sources_for(true, true, true, true),
        [
            FetchSource::All,
            FetchSource::Libretro,
            FetchSource::LaunchBox,
            FetchSource::SteamGridDb,
            FetchSource::Igdb,
            FetchSource::Steam,
        ]
    );
    assert_eq!(
        super::search::available_sources_for(false, true, true, false),
        [
            FetchSource::All,
            FetchSource::Steam,
            FetchSource::SteamGridDb
        ]
    );
}

#[test]
fn libretro_bundle_maps_boxart_snap_logo_and_fills_missing_from_sgdb() {
    let m = ThumbMatch {
        stem: "Pokemon - Yellow Version (USA, Europe)".into(),
        display_title: "Pokemon - Yellow Version".into(),
        region: Some("USA, Europe".into()),
        boxart_url: Some("https://raw.githubusercontent.com/box.png".into()),
        banner_url: Some("https://raw.githubusercontent.com/snap.png".into()),
        logo_url: Some("https://raw.githubusercontent.com/logo.png".into()),
    };
    let sgdb: [Option<FetchedArt>; 6] = [
        Some(FetchedArt {
            url: "https://sgdb/cover.png".into(),
            source: "SGDB",
        }),
        None,
        None,
        Some(FetchedArt {
            url: "https://sgdb/hero.png".into(),
            source: "SGDB",
        }),
        None,
        Some(FetchedArt {
            url: "https://sgdb/icon.png".into(),
            source: "SGDB",
        }),
    ];
    let bundle = super::search::build_libretro_bundle(
        Some(m),
        "Pokemon Yellow".into(),
        Some("GB · USA, Europe".into()),
        Some("gb".into()),
        sgdb,
    );
    assert_eq!(bundle.title, "Pokemon - Yellow Version");
    assert_eq!(bundle.rom_system.as_deref(), Some("gb"));
    assert_eq!(
        bundle.art[0].as_ref().map(|a| (a.url.as_str(), a.source)),
        Some(("https://raw.githubusercontent.com/box.png", "Libretro"))
    );
    assert_eq!(
        bundle.art[3].as_ref().map(|a| (a.url.as_str(), a.source)),
        Some(("https://raw.githubusercontent.com/snap.png", "Libretro"))
    );
    assert_eq!(
        bundle.art[4].as_ref().map(|a| (a.url.as_str(), a.source)),
        Some(("https://raw.githubusercontent.com/logo.png", "Libretro"))
    );
    // Missing icon slot is filled from SteamGridDB while keeping Libretro cover/banner.
    assert_eq!(
        bundle.art[5].as_ref().map(|a| (a.url.as_str(), a.source)),
        Some(("https://sgdb/icon.png", "SGDB"))
    );
}

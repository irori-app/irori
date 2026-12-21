use std::path::Path;

use irori_core::{GameInfo, GameOverrides, Runner};

use super::*;

fn store() -> GameInfo {
    GameInfo {
        runner: Some(Runner::Gog),
        title: "Hades".into(),
        art_cover: Some("https://cdn/cover.jpg".into()),
        art_logo: Some("https://cdn/logo.png".into()),
        ..Default::default()
    }
}

#[test]
fn choosing_art_keeps_the_other_overrides() {
    let before = GameOverrides {
        title: Some("Hades (2018)".into()),
        art_square: Some("/sq.png".into()),
        ..Default::default()
    };
    let g = store();
    let next = with_art(
        &before,
        Some(&g),
        ArtSlot::Background,
        Some(" /bg.png ".into()),
    );
    assert_eq!(next.art_background.as_deref(), Some("/bg.png"));
    assert_eq!(next.title.as_deref(), Some("Hades (2018)"));
    assert_eq!(next.art_square.as_deref(), Some("/sq.png"));
    assert_eq!(source(&next, Some(&g), ArtSlot::Background), Source::File);
    assert_eq!(source(&next, Some(&g), ArtSlot::Cover), Source::Store);
    assert_eq!(source(&next, None, ArtSlot::Cover), Source::None);
}

#[test]
fn the_stores_own_art_is_no_override() {
    let g = store();
    let o = with_art(
        &GameOverrides::default(),
        Some(&g),
        ArtSlot::Logo,
        Some("https://cdn/logo.png".into()),
    );
    assert!(o.is_empty());
    let o = with_art(
        &GameOverrides::default(),
        Some(&g),
        ArtSlot::Cover,
        Some("https://cdn2.steamgriddb.com/grid/x.png".into()),
    );
    assert_eq!(source(&o, Some(&g), ArtSlot::Cover), Source::Web);
    // Resetting removes it again.
    assert!(with_art(&o, Some(&g), ArtSlot::Cover, None).is_empty());
}

#[test]
fn local_path_matches_sideload_file_url_without_creating_override() {
    let local_path = if cfg!(windows) {
        r"C:\art folder\cover.png"
    } else {
        "/art folder/cover.png"
    };
    let file_url = url::Url::from_file_path(local_path)
        .expect("absolute path converts to file URL")
        .to_string();
    let sideload = GameInfo {
        runner: Some(Runner::Sideload),
        title: "Custom Game".into(),
        art_cover: Some(file_url),
        ..Default::default()
    };

    let o = with_art(
        &GameOverrides::default(),
        Some(&sideload),
        ArtSlot::Cover,
        Some(local_path.to_string()),
    );
    assert!(
        o.is_empty(),
        "picking the same local file as SideloadStore's file:// URL must not store a redundant override"
    );
    assert_eq!(source(&o, Some(&sideload), ArtSlot::Cover), Source::Store);
}

#[test]
fn cleared_sideload_cover_does_not_bleed_background_into_cover_slot() {
    // SideloadStore mirrors background_art into art_square when cover_art is
    // empty so library tiles still render an image. The Cover slot in Game
    // Settings must still report None rather than showing the background.
    let sideload = GameInfo {
        runner: Some(Runner::Sideload),
        title: "Custom Game".into(),
        art_cover: None,
        art_square: Some("https://cdn/bg.jpg".into()),
        art_background: Some("https://cdn/bg.jpg".into()),
        ..Default::default()
    };
    assert_eq!(store_art(&sideload, ArtSlot::Cover), None);
    assert_eq!(
        store_art(&sideload, ArtSlot::Background),
        Some("https://cdn/bg.jpg")
    );
    assert_eq!(
        source(&GameOverrides::default(), Some(&sideload), ArtSlot::Cover),
        Source::None
    );
    assert_eq!(
        source(
            &GameOverrides::default(),
            Some(&sideload),
            ArtSlot::Background
        ),
        Source::Store
    );

    // Non-sideload stores still fall back via cover_art() when only square art exists.
    let store_square_only = GameInfo {
        runner: Some(Runner::Gog),
        title: "Square Only".into(),
        art_cover: None,
        art_square: Some("https://cdn/square.jpg".into()),
        ..Default::default()
    };
    assert_eq!(
        store_art(&store_square_only, ArtSlot::Cover),
        Some("https://cdn/square.jpg")
    );
}

#[test]
fn only_images_are_accepted() {
    assert!(is_image(Path::new("/a/b/Cover.PNG")));
    assert!(is_image(Path::new("shot.webp")));
    assert!(!is_image(Path::new("game.exe")));
    assert!(!is_image(Path::new("icon.ico")));
    assert!(!is_image(Path::new("noext")));

    assert!(is_icon_file(Path::new("icon.png")));
    assert!(is_icon_file(Path::new("icon.ICO")));
    assert!(is_icon_file(Path::new("GTAIV.EXE")));
    assert!(!is_icon_file(Path::new("readme.txt")));
    assert!(is_exe(Path::new("GTAIV.exe")));
    assert!(!is_exe(Path::new("icon.ico")));
}

#[test]
fn icon_slot_reports_program_override_and_store_sources() {
    let g = GameInfo {
        runner: Some(Runner::Gog),
        title: "Hades".into(),
        art_icon: Some("https://cdn/store-icon.png".into()),
        ..Default::default()
    };
    let empty = GameOverrides::default();
    assert_eq!(
        source_with_exe(&empty, Some(&g), ArtSlot::Icon, true, true),
        Source::Program
    );
    assert_eq!(
        source_with_exe(&empty, Some(&g), ArtSlot::Icon, true, false),
        Source::Store
    );
    assert_eq!(
        source_with_exe(&empty, Some(&g), ArtSlot::Icon, false, true),
        Source::Store
    );

    let custom = with_art(
        &empty,
        Some(&g),
        ArtSlot::Icon,
        Some("https://cdn2.steamgriddb.com/icon/1.png".into()),
    );
    assert_eq!(
        source_with_exe(&custom, Some(&g), ArtSlot::Icon, true, true),
        Source::Web
    );
    assert!(with_art(&custom, Some(&g), ArtSlot::Icon, None).is_empty());
}

#[test]
fn screenshots_only_apply_to_cover_wide_and_background() {
    assert!(accepts_screenshot(ArtSlot::Cover));
    assert!(accepts_screenshot(ArtSlot::Wide));
    assert!(accepts_screenshot(ArtSlot::Background));
    assert!(!accepts_screenshot(ArtSlot::Logo));
    assert!(!accepts_screenshot(ArtSlot::Icon));
}

#[test]
fn local_runners_avoid_store_copy() {
    assert!(is_local_runner(Runner::Sideload));
    assert!(is_local_runner(Runner::Emulation));
    assert!(is_local_runner(Runner::Launchers));
    assert!(!is_local_runner(Runner::Gog));
    assert!(!is_local_runner(Runner::Steam));
    assert!(!is_local_runner(Runner::Legendary));
}

#[test]
fn clear_all_art_preserves_non_panel_overrides() {
    let before = GameOverrides {
        title: Some("Diablo IV".into()),
        art_cover: Some("https://cdn/cover.png".into()),
        art_square: Some("/keep-square.png".into()),
        art_wide: Some("https://cdn/wide.png".into()),
        art_background: Some("/bg.png".into()),
        art_logo: Some("https://cdn/logo.png".into()),
        art_icon: Some("/icon.png".into()),
        ..Default::default()
    };
    let cleared = clear_all_art(&before);
    assert_eq!(cleared.title.as_deref(), Some("Diablo IV"));
    assert_eq!(cleared.art_square.as_deref(), Some("/keep-square.png"));
    assert_eq!(cleared.art_cover, None);
    assert_eq!(cleared.art_wide, None);
    assert_eq!(cleared.art_background, None);
    assert_eq!(cleared.art_logo, None);
    assert_eq!(cleared.art_icon, None);
}

#[test]
fn custom_count_counts_only_file_and_web_overrides() {
    let g = store();
    let empty = GameOverrides::default();
    assert_eq!(custom_count(&empty, Some(&g), true, true), 0);

    let one = with_art(
        &empty,
        Some(&g),
        ArtSlot::Wide,
        Some("https://cdn2.steamgriddb.com/wide.png".into()),
    );
    assert_eq!(custom_count(&one, Some(&g), true, true), 1);

    let two = with_art(&one, Some(&g), ArtSlot::Background, Some("/bg.png".into()));
    assert_eq!(custom_count(&two, Some(&g), true, true), 2);
}

#[test]
fn auto_artwork_badge_and_cleared_tombstones_behave_cleanly() {
    use super::slots::source_with_auto;

    let g = store();
    let empty = GameOverrides::default();
    // Missing store slot with learned auto art shows Source::Auto.
    assert_eq!(
        source_with_auto(&empty, Some(&g), ArtSlot::Background, false, false, true),
        Source::Auto
    );
    // Clearing an auto slot writes a cleared_art tombstone and hides Source::Auto.
    let cleared = clear_auto_slot(&empty, ArtSlot::Background);
    assert!(cleared.is_art_cleared(irori_core::ArtSlotKind::Background));
    assert_eq!(
        source_with_auto(&cleared, Some(&g), ArtSlot::Background, false, false, true),
        Source::None
    );
    // Explicitly setting artwork removes the tombstone.
    let restored = with_art(
        &cleared,
        Some(&g),
        ArtSlot::Background,
        Some("https://cdn/custom-bg.jpg".into()),
    );
    assert!(!restored.is_art_cleared(irori_core::ArtSlotKind::Background));
    assert_eq!(
        source_with_auto(&restored, Some(&g), ArtSlot::Background, false, false, true),
        Source::Web
    );
    // Reset all removes all tombstones as well.
    let reset = clear_all_art(&cleared);
    assert!(reset.cleared_art.is_empty());
}

#[test]
fn physical_media_row_is_emulation_only_and_resets_cleanly() {
    assert!(show_physical_media_row(Runner::Emulation, true));
    assert!(!show_physical_media_row(Runner::Emulation, false));
    assert!(!show_physical_media_row(Runner::Steam, true));
    assert!(!show_physical_media_row(Runner::Sideload, true));

    assert!(is_physical_media_file(Path::new("cart.png")));
    assert!(is_physical_media_file(Path::new("disc.WEBP")));
    assert!(!is_physical_media_file(Path::new("scan.jpg")));

    let rom = GameInfo {
        runner: Some(Runner::Emulation),
        system: Some("snes".into()),
        art_media: vec!["https://images.launchbox-app.com/snes-cart.png".into()],
        ..Default::default()
    };
    let empty = GameOverrides::default();
    assert_eq!(
        effective_physical_media(&empty, Some(&rom)),
        ["https://images.launchbox-app.com/snes-cart.png"]
    );
    let custom = GameOverrides {
        art_media: Some("/custom/cart.png".into()),
        ..Default::default()
    };
    assert_eq!(
        effective_physical_media(&custom, Some(&rom)),
        ["/custom/cart.png"]
    );
    assert_eq!(custom_count(&custom, Some(&rom), false, false), 1);

    let hidden = GameOverrides {
        art_media: Some(String::new()),
        ..Default::default()
    };
    assert!(effective_physical_media(&hidden, Some(&rom)).is_empty());
    assert_eq!(custom_count(&hidden, Some(&rom), false, false), 1);

    let cleared = clear_all_art(&custom);
    assert_eq!(cleared.art_media, None);
    assert_eq!(custom_count(&cleared, Some(&rom), false, false), 0);

    // Console-aware labels resolve non-empty distinct strings for cartridge vs disc.
    assert_ne!(
        physical_media_label(Some("snes")),
        physical_media_label(Some("ps2"))
    );
    assert_ne!(
        physical_media_label(Some("ps2")),
        physical_media_label(None)
    );
}

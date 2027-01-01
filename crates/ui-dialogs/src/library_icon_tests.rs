use super::*;
use irori_core::Runner;

fn sample() -> GameInfo {
    GameInfo {
        art_icon: Some("manual".into()),
        custom_art_icon: true,
        program_icon: Some("program".into()),
        art_logo: Some("logo".into()),
        art_square: Some("square".into()),
        ..Default::default()
    }
}
#[test]
fn manual_store_program_logo_square_in_order() {
    let game = sample();
    let all = candidates(&game, Some("original"), None, true, || None).collect::<Vec<_>>();
    assert_eq!(
        all,
        [
            ("manual", ArtSlotKind::Icon),
            ("original", ArtSlotKind::Icon),
            ("program", ArtSlotKind::Icon),
            ("logo", ArtSlotKind::Logo),
            ("square", ArtSlotKind::Square)
        ]
    );
    assert!(!candidates(&game, None, None, false, || None).any(|(url, _)| url == "program"));
}
#[test]
fn explicit_removals_also_block_program_art() {
    let mut overrides = GameOverrides::default();
    overrides
        .cleared_art
        .extend([ArtSlotKind::Icon, ArtSlotKind::Logo]);
    let game = sample();
    assert_eq!(
        candidates(&game, Some("original"), Some(&overrides), true, || None).collect::<Vec<_>>(),
        [("square", ArtSlotKind::Square)]
    );
}
#[test]
fn store_headers_are_not_square_art() {
    let mut game = sample();
    game.art_icon = None;
    game.art_logo = Some(" ".into());
    game.art_background = game.art_square.clone();
    assert!(
        candidates(&game, None, None, false, || None)
            .next()
            .is_none()
    );
}
#[test]
fn offline_and_installation_do_not_gate_custom_icons() {
    for runner in [
        Runner::Sideload,
        Runner::Steam,
        Runner::Emulation,
        Runner::Gog,
        Runner::Legendary,
    ] {
        for installed in [true, false] {
            let game = GameInfo {
                runner: Some(runner.clone()),
                is_installed: installed,
                can_run_offline: true,
                ..sample()
            };
            assert_eq!(
                candidates(&game, None, None, false, || None).next(),
                Some(("manual", ArtSlotKind::Icon))
            );
        }
    }
}
#[test]
fn reject_unreadable_logos() {
    for aspect in [0., 0.2, 3., f32::NAN, f32::INFINITY] {
        assert!(!usable_logo(aspect));
    }
    assert!(usable_logo(0.9));
}
#[test]
fn fallback_is_short_and_never_blank() {
    assert_eq!(initials("  The Longest Journey  "), "TL");
    assert_eq!(initials("À noite"), "ÀN");
    assert_eq!(initials("中文"), "中");
    assert_eq!(initials(""), "?");
    assert!(
        candidates(&GameInfo::default(), None, None, false, || None)
            .next()
            .is_none()
    );
}

#[test]
fn only_known_opaque_images_get_an_inset_radius() {
    for url in [
        "file:///Steam/cache/id.jpg",
        "https://example.org/art.JPEG?v=2#art",
    ] {
        assert!(opaque_jpeg(url));
    }
    for url in [
        "symbol.png",
        "transparent.webp",
        "mark.svg",
        "icon.ico",
        "custom",
        "game.png?name=x.jpg",
        "dir.jpg/icon",
    ] {
        assert!(!opaque_jpeg(url));
    }
}

#[test]
fn floating_art_reserves_a_selection_inset_at_each_scale() {
    use gpui_kit::px;
    for scale in [1., 1.25, 2.] {
        for logical in [64., 80., 96.] {
            let side = rems(logical / 18.);
            let rem = px(18. * scale);
            let (size, radius) = icon_geometry(side, px(12.), rem);
            let width = size.0 * f32::from(rem);
            assert!((width - logical * 0.90 * scale).abs() < 0.001);
            assert!((logical * scale - width) * 0.5 > 2.);
            assert!(radius > Pixels::ZERO && radius < px(width * 0.2));
            assert_eq!(icon_geometry(side, Pixels::ZERO, rem), (size, Pixels::ZERO));
        }
    }
}

#[test]
fn grouped_copy_fallback_is_lazy_local_and_respects_removals() {
    let mut game = sample();
    game.custom_art_icon = false;
    game.art_icon = Some("file:///game.png".into());
    assert_eq!(local_copy_icon(&game), Some("file:///game.png"));
    assert_eq!(
        candidates(&game, None, None, false, || panic!("unnecessary lookup")).next(),
        Some(("file:///game.png", ArtSlotKind::Icon))
    );
    game.art_cover = game.art_icon.clone();
    assert_eq!(local_copy_icon(&game), None);
    assert_eq!(
        candidates(&game, None, None, false, || Some("linked")).next(),
        Some(("linked", ArtSlotKind::Icon))
    );
    let mut overrides = GameOverrides::default();
    overrides.cleared_art.insert(ArtSlotKind::Icon);
    assert_eq!(
        candidates(&game, None, Some(&overrides), true, || panic!("cleared")).next(),
        Some(("logo", ArtSlotKind::Logo))
    );
    game.custom_art_icon = true;
    assert_eq!(store_icon(&game), Some("file:///game.png"));
    assert_eq!(local_copy_icon(&game), None);
    game.custom_art_icon = false;
    game.art_icon = Some("https://example.org/i.jpg".into());
    assert_eq!(local_copy_icon(&game), None);
}

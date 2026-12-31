use super::*;

#[test]
fn overrides_skip_unchanged_fields() {
    let original = GameInfo {
        title: "Hades".into(),
        art_cover: Some("https://cdn/cover.jpg".into()),
        ..Default::default()
    };
    let o = overrides_for(
        &original,
        " Hades ",
        ["https://cdn/cover.jpg", "", "", "", "", ""],
        None,
    );
    assert!(o.is_empty());
    let o = overrides_for(
        &original,
        "Hades II",
        [" /home/me/cover.png ", "", "", "", "", ""],
        None,
    );
    assert_eq!(o.title.as_deref(), Some("Hades II"));
    assert_eq!(o.art_cover.as_deref(), Some("/home/me/cover.png"));
    assert_eq!(
        overrides_for(&original, "  ", ["", "", "", "", "", ""], None).title,
        None
    );
}

#[test]
fn overrides_cover_background_logo_and_preserve_modes() {
    let original = GameInfo {
        title: "Hades".into(),
        art_logo: Some("https://cdn/logo.png".into()),
        ..Default::default()
    };
    let art = [
        "",
        "",
        "/home/me/wide.jpg",
        "/home/me/hero.jpg",
        "https://cdn/logo.png",
        "https://cdn2.steamgriddb.com/icon/hades.png",
    ];
    let o = overrides_for(
        &original,
        "Hades",
        art,
        Some(vec![GameMode::Single, GameMode::Coop]),
    );
    assert_eq!(o.art_wide.as_deref(), Some("/home/me/wide.jpg"));
    assert_eq!(o.art_background.as_deref(), Some("/home/me/hero.jpg"));
    assert_eq!(o.art_logo, None);
    assert_eq!(
        o.art_icon.as_deref(),
        Some("https://cdn2.steamgriddb.com/icon/hades.png")
    );
    assert_eq!(o.game_modes, Some(vec![GameMode::Single, GameMode::Coop]));
}

#[test]
fn cleared_art_tombstones_survive_unrelated_edits_and_clear_on_fill() {
    let mut existing = BTreeSet::new();
    existing.insert(ArtSlotKind::Logo);
    existing.insert(ArtSlotKind::Icon);
    // Logo stays empty (tombstone preserved); Icon gets filled (tombstone removed).
    let kept = preserve_cleared_art(&existing, ["", "", "", "", "", "https://cdn/icon.png"]);
    assert!(kept.contains(&ArtSlotKind::Logo));
    assert!(!kept.contains(&ArtSlotKind::Icon));
}

#[gpui_kit::test]
fn media_drop_clears_main_track_when_audio_folder_changes(cx: &mut gpui_kit::TestAppContext) {
    let _backend = crate::ui_tests::start(cx);
    let root = std::env::temp_dir().join(format!("irori-edit-game-test-{}", std::process::id()));
    let path_a = root.join("ost_a");
    let path_b = root.join("ost_b");
    std::fs::create_dir_all(&path_a).expect("dir_a");
    std::fs::create_dir_all(&path_b).expect("dir_b");

    cx.update(|cx| {
        let mut video = None;
        let mut audio = Some(path_a.to_string_lossy().into_owned());
        let mut main_track = Some("01_theme.mp3".to_string());

        // Re-dropping the exact same folder preserves the chosen main track.
        assert!(super::super::media_picker::apply_media_drop(
            std::slice::from_ref(&path_a),
            &mut video,
            &mut audio,
            &mut main_track,
            cx,
        ));
        assert_eq!(main_track.as_deref(), Some("01_theme.mp3"));

        // Dropping a different folder clears the main track so stale filenames never persist.
        assert!(super::super::media_picker::apply_media_drop(
            std::slice::from_ref(&path_b),
            &mut video,
            &mut audio,
            &mut main_track,
            cx,
        ));
        assert_eq!(audio.as_deref(), Some(path_b.to_string_lossy().as_ref()));
        assert_eq!(main_track, None);
    });
    let _ = irori_core_io::fs_guard::remove_dir_all(&root);
}

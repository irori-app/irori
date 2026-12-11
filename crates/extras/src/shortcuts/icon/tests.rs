use super::*;

fn solid_png(rgb: [u8; 3], side: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(RgbaImage::from_pixel(
        side,
        side,
        image::Rgba([rgb[0], rgb[1], rgb[2], 255]),
    ))
    .write_to(&mut out, ImageFormat::Png)
    .unwrap();
    out.into_inner()
}

#[test]
fn a_programs_icon_becomes_a_square_png() {
    let png = solid_png([0, 0, 255], 48);
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("Game.EXE");
    std::fs::write(&exe, super::super::pe_icon::tests::program_with_icon(&png)).unwrap();
    let ico = super::super::pe_icon::icon_of(&exe).unwrap();
    let out = square_png(&ico, 64).unwrap();
    let img = image::load_from_memory(&out).unwrap();
    assert_eq!(img.dimensions(), (64, 64));
    assert_eq!(img.to_rgba8().get_pixel(32, 32)[2], 255);

    let game = GameInfo {
        install: Some(irori_core::InstalledInfo {
            install_path: dir.path().display().to_string(),
            executable: "Game.EXE".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(windows_program(&game), Some(exe));
    let native = GameInfo {
        install: Some(irori_core::InstalledInfo {
            executable: "game.sh".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(windows_program(&native), None);
}

#[test]
fn icon_files_for_macos_and_windows() {
    let src =
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(256, 256, image::Rgba([9, 9, 9, 255])));
    let png = encode_png(&src).unwrap();
    let mac = icns(&png).unwrap();
    assert_eq!(&mac[..4], b"icns");
    assert_eq!(
        u32::from_be_bytes(mac[4..8].try_into().unwrap()) as usize,
        mac.len()
    );
    assert_eq!(&mac[8..12], b"ic07");
    let first = u32::from_be_bytes(mac[12..16].try_into().unwrap()) as usize;
    assert_eq!(&mac[8 + first..12 + first], b"ic08");
    assert_eq!(
        image::load_from_memory(&mac[16..8 + first])
            .unwrap()
            .dimensions(),
        (128, 128)
    );

    let win = ico(&png).unwrap();
    let back = image::load_from_memory_with_format(&win, ImageFormat::Ico).unwrap();
    assert_eq!(back.dimensions(), (256, 256));
}

#[test]
fn converts_to_square_png() {
    let src =
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(40, 80, image::Rgba([255, 0, 0, 255])));
    let mut jpg = Cursor::new(Vec::new());
    src.to_rgb8().write_to(&mut jpg, ImageFormat::Jpeg).unwrap();
    let png = square_png(jpg.get_ref(), 64).unwrap();
    let out = image::load_from_memory_with_format(&png, ImageFormat::Png).unwrap();
    assert_eq!(out.dimensions(), (64, 64));
    assert_eq!(out.to_rgba8().get_pixel(0, 0)[3], 0);
    assert_eq!(out.to_rgba8().get_pixel(32, 32)[3], 255);
}

#[test]
fn icon_paths_resolve_under_explicit_paths_and_sanitize_app_name() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    let game = GameInfo {
        runner: Some(Runner::Steam),
        app_name: "1970580/bad:name".into(),
        ..Default::default()
    };
    assert_eq!(
        icon_path_in(&paths, &game),
        paths.data.join("icons/steam-1970580_bad_name.png")
    );
    assert_eq!(
        exe_icon_path_in(&paths, &game),
        paths.data.join("icons/steam-1970580_bad_name-exe.png")
    );
}

#[tokio::test]
async fn custom_icon_beats_exe_and_regenerates_when_source_changes() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    let exe = dir.path().join("Game.exe");
    let store_icon = dir.path().join("store.png");
    let custom_a = dir.path().join("custom_a.png");
    let custom_b = dir.path().join("custom_b.ico");

    std::fs::write(
        &exe,
        super::super::pe_icon::tests::program_with_icon(&solid_png([0, 0, 255], 48)),
    )
    .unwrap();
    std::fs::write(&store_icon, solid_png([255, 255, 0], 64)).unwrap();
    std::fs::write(&custom_a, solid_png([255, 0, 0], 64)).unwrap();
    std::fs::write(&custom_b, ico(&solid_png([0, 255, 0], 64)).unwrap()).unwrap();

    let mut game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "123".into(),
        art_icon: Some(store_icon.display().to_string()),
        custom_art_icon: false,
        install: Some(irori_core::InstalledInfo {
            install_path: dir.path().display().to_string(),
            executable: "Game.exe".into(),
            ..Default::default()
        }),
        ..Default::default()
    };

    // With from_exe=true and no custom override, the .exe icon (blue) wins.
    let resolved = ensure_icon_in(&paths, &game, true).await.unwrap().unwrap();
    assert_eq!(resolved, exe_icon_path_in(&paths, &game));
    let px = image::open(&resolved).unwrap().to_rgba8();
    assert_eq!(px.get_pixel(128, 128).0, [0, 0, 255, 255]);

    // With from_exe=false, store art_icon (yellow) wins.
    let resolved = ensure_icon_in(&paths, &game, false).await.unwrap().unwrap();
    assert_eq!(resolved, icon_path_in(&paths, &game));
    let px = image::open(&resolved).unwrap().to_rgba8();
    assert_eq!(px.get_pixel(128, 128).0, [255, 255, 0, 255]);

    // Custom icon A (red) beats from_exe=true and overwrites the cached PNG.
    game.art_icon = Some(custom_a.display().to_string());
    game.custom_art_icon = true;
    let resolved = ensure_icon_in(&paths, &game, true).await.unwrap().unwrap();
    assert_eq!(resolved, icon_path_in(&paths, &game));
    let px = image::open(&resolved).unwrap().to_rgba8();
    assert_eq!(px.get_pixel(128, 128).0, [255, 0, 0, 255]);

    // Changing custom icon to ICO B (green) invalidates the cache and regenerates.
    game.art_icon = Some(custom_b.display().to_string());
    let resolved = ensure_icon_in(&paths, &game, true).await.unwrap().unwrap();
    let px = image::open(&resolved).unwrap().to_rgba8();
    assert_eq!(px.get_pixel(128, 128).0, [0, 255, 0, 255]);
}

#[tokio::test]
async fn extract_custom_exe_icon_stores_persistent_png_under_custom_icons() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    let exe = dir.path().join("AltGame.exe");
    std::fs::write(
        &exe,
        super::super::pe_icon::tests::program_with_icon(&solid_png([12, 180, 90], 48)),
    )
    .unwrap();
    let extracted = extract_custom_exe_icon_in(&paths, &exe).await.unwrap();
    assert!(extracted.starts_with(custom_icons_dir_in(&paths)));
    assert!(extracted.is_file());
    let px = image::open(&extracted).unwrap().to_rgba8();
    assert_eq!(px.dimensions(), (ICON_SIZE, ICON_SIZE));
    assert_eq!(px.get_pixel(128, 128).0, [12, 180, 90, 255]);
}

#[test]
fn steam_hicolor_icon_prefers_largest_available_size() {
    let dir = tempfile::tempdir().unwrap();
    let small = dir
        .path()
        .join("icons/hicolor/32x32/apps/steam_icon_620.png");
    let big = dir
        .path()
        .join("icons/hicolor/256x256/apps/steam_icon_620.png");
    std::fs::create_dir_all(small.parent().unwrap()).unwrap();
    std::fs::write(&small, b"x").unwrap();
    assert_eq!(steam_hicolor_icon_in(dir.path(), "620"), Some(small));

    std::fs::create_dir_all(big.parent().unwrap()).unwrap();
    std::fs::write(&big, b"y").unwrap();
    assert_eq!(steam_hicolor_icon_in(dir.path(), "620"), Some(big));
    assert_eq!(steam_hicolor_icon_in(dir.path(), "999999"), None);
}

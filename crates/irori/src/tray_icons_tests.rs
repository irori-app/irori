use super::*;

/// Extract straight RGBA bytes from the platform's encoded `TrayIconBitmap`
/// so pixel-level assertions run uniformly on every OS.
fn decode_rgba(bitmap: &TrayIconBitmap) -> Vec<u8> {
    #[cfg(target_os = "linux")]
    {
        assert!(
            bitmap.png.starts_with(b"\x89PNG\r\n\x1a\n"),
            "expected PNG header"
        );
        let pixmap =
            resvg::tiny_skia::Pixmap::decode_png(&bitmap.png).expect("tray icon PNG decodes");
        assert_eq!(
            (pixmap.width(), pixmap.height()),
            (TRAY_MENU_ICON_SIZE, TRAY_MENU_ICON_SIZE)
        );
        let mut rgba = Vec::with_capacity(pixmap.data().len());
        for pixel in pixmap.pixels() {
            let c = pixel.demultiply();
            rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
        rgba
    }
    #[cfg(not(target_os = "linux"))]
    {
        bitmap.rgba.clone()
    }
}

#[test]
fn lucide_tray_icons_render_valid_platform_bitmaps_in_both_themes() {
    let expected_len = (TRAY_MENU_ICON_SIZE * TRAY_MENU_ICON_SIZE * 4) as usize;
    for dark in [true, false] {
        let set = TrayMenuIcons::for_theme(dark);
        for icon in [
            &set.library,
            &set.settings,
            &set.big_picture,
            &set.save_clip,
            &set.favorites,
            &set.exit,
            &set.game_fallback,
        ] {
            let rgba = decode_rgba(icon);
            assert_eq!(rgba.len(), expected_len);
            assert!(
                rgba.as_chunks::<4>().0.iter().any(|&[_, _, _, a]| a > 0),
                "icon must have visible pixels"
            );
        }
    }
}

#[test]
fn game_icon_center_crops_and_rounds_corners() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cover.png");
    let mut img = image::RgbaImage::new(60, 40);
    for pixel in img.pixels_mut() {
        *pixel = image::Rgba([220, 120, 40, 255]);
    }
    img.save(&path).unwrap();

    let bitmap = render_game_icon(&path).expect("game icon renders");
    let rgba = decode_rgba(&bitmap);
    assert_eq!(
        rgba.len(),
        (TRAY_MENU_ICON_SIZE * TRAY_MENU_ICON_SIZE * 4) as usize
    );
    // Top-left corner is masked out by the rounded-square SDF.
    assert_eq!(rgba[3], 0);
    // Center pixel stays opaque with the source color.
    let center =
        ((TRAY_MENU_ICON_SIZE / 2) * TRAY_MENU_ICON_SIZE + (TRAY_MENU_ICON_SIZE / 2)) as usize * 4;
    assert_eq!(&rgba[center..center + 4], &[220, 120, 40, 255]);
}

#[test]
fn extensionless_cached_art_file_decodes_via_format_sniffing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("8f9a0b1c2d3e4f5a");
    let mut img = image::RgbaImage::new(32, 32);
    for pixel in img.pixels_mut() {
        *pixel = image::Rgba([180, 30, 30, 255]);
    }
    img.save_with_format(&path, image::ImageFormat::Png)
        .unwrap();

    let bitmap = render_game_icon(&path).expect("extensionless cached art decodes");
    let rgba = decode_rgba(&bitmap);
    let center =
        ((TRAY_MENU_ICON_SIZE / 2) * TRAY_MENU_ICON_SIZE + (TRAY_MENU_ICON_SIZE / 2)) as usize * 4;
    assert_eq!(&rgba[center..center + 4], &[180, 30, 30, 255]);
}

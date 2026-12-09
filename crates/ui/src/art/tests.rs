use super::*;

#[test]
fn dominant_color_prefers_the_vivid_majority() {
    // Mostly dark grey with a large orange area and a small blue one.
    let img = image::RgbImage::from_fn(64, 64, |x, y| {
        if y < 24 {
            image::Rgb([230, 110, 40])
        } else if x < 8 && y > 56 {
            image::Rgb([30, 80, 220])
        } else {
            image::Rgb([40, 40, 40])
        }
    });
    let [r, g, b] = dominant_color(&img);
    assert!(r > 200 && (90..130).contains(&g) && b < 60, "{r} {g} {b}");
}

#[test]
fn dominant_color_of_grey_art_is_its_average() {
    let img = image::RgbImage::from_pixel(8, 8, image::Rgb([90, 90, 90]));
    assert_eq!(dominant_color(&img), [90, 90, 90]);
}

#[test]
fn ambient_round_trips_through_disk() {
    let dir = std::env::temp_dir().join(format!("irori-ambient-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("src.png");
    image::RgbImage::from_pixel(1000, 500, image::Rgb([200, 60, 30]))
        .save(&src)
        .unwrap();
    let (image, rgb) = (dir.join("a.jpg"), dir.join("a.rgb"));
    let made = write_ambient(&src, AmbientBlur::Standard, &image, &rgb).unwrap();
    assert_eq!(made.rgb, [200, 60, 30]);
    // JPEG may shift a flat colour by a step or two.
    for tone in [made.darkest, made.lightest] {
        assert!(
            tone.iter()
                .zip([200, 60, 30])
                .all(|(a, b)| a.abs_diff(b) < 8)
        );
    }
    assert_eq!(image::open(&image).unwrap().width(), AMBIENT_WIDTH);
    assert_eq!(read_ambient(&image, &rgb), Some(made));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ambient_blur_variants_use_distinct_sigmas_and_cache_suffixes() {
    assert_eq!(AmbientBlur::Standard.sigma(), 2.2);
    assert_eq!(AmbientBlur::Soft.sigma(), 4.0);
    assert_ne!(
        AmbientBlur::Standard.cache_suffix(),
        AmbientBlur::Soft.cache_suffix()
    );
}

#[test]
fn ambient_written_before_the_tonal_range_is_made_again() {
    let dir = std::env::temp_dir().join(format!("irori-ambient-old-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (image, rgb) = (dir.join("a.jpg"), dir.join("a.rgb"));
    std::fs::write(&image, b"jpeg").unwrap();
    std::fs::write(&rgb, "c83c1e").unwrap();
    assert_eq!(read_ambient(&image, &rgb), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tonal_range_finds_the_extremes() {
    let img = image::RgbImage::from_fn(4, 4, |x, y| match (x, y) {
        (0, 0) => image::Rgb([250, 250, 240]),
        (3, 3) => image::Rgb([5, 10, 0]),
        _ => image::Rgb([90, 120, 60]),
    });
    assert_eq!(tonal_range(&img), ([5, 10, 0], [250, 250, 240]));
}

#[test]
fn aspects_are_height_over_width() {
    assert_eq!(aspect_of(600, 900), Some(1.5));
    assert_eq!(aspect_of(920, 430), Some(430.0 / 920.0));
    assert_eq!(aspect_of(0, 900), None);
}

#[test]
fn buckets_round_up() {
    assert_eq!(bucket(1), 160);
    assert_eq!(bucket(161), 240);
    assert_eq!(bucket(5000), 1920);
}

#[test]
fn resizes_and_keeps_alpha() {
    let dir = std::env::temp_dir().join(format!("irori-art-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("src.png");
    image::RgbaImage::from_pixel(800, 400, image::Rgba([255, 0, 0, 128]))
        .save(&src)
        .unwrap();
    let out = dir.join("out.png");
    resize(&src, 200, true, &out).unwrap();
    let img = image::open(&out).unwrap();
    assert_eq!((img.width(), img.height()), (200, 100));
    assert!(img.color().has_alpha());
    let jpg = dir.join("out.jpg");
    resize(&src, 200, false, &jpg).unwrap();
    assert!(!image::open(&jpg).unwrap().color().has_alpha());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn resizes_gif_thumbnails() {
    let dir = std::env::temp_dir().join(format!("irori-art-gif-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("sample.gif");
    image::RgbaImage::from_pixel(320, 160, image::Rgba([20, 180, 90, 255]))
        .save_with_format(&src, image::ImageFormat::Gif)
        .unwrap();
    let out = dir.join("thumb.jpg");
    resize(&src, 160, false, &out).unwrap();
    let img = image::open(&out).unwrap();
    assert_eq!((img.width(), img.height()), (160, 80));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn passthrough_copies_matching_small_jpeg_and_rejects_oversized_or_other_formats() {
    let dir = std::env::temp_dir().join(format!("irori-art-pass-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let src_jpg = dir.join("header.jpg");
    image::RgbImage::from_pixel(460, 215, image::Rgb([40, 120, 210]))
        .save_with_format(&src_jpg, image::ImageFormat::Jpeg)
        .unwrap();

    // Already JPEG and 460 <= 480: copied verbatim without decode/re-encode.
    let out_480 = dir.join("out-480.jpg");
    assert!(try_passthrough(&src_jpg, 480, false, &out_480).unwrap());
    assert_eq!(
        std::fs::read(&src_jpg).unwrap(),
        std::fs::read(&out_480).unwrap()
    );

    // Wider than target bucket: must fall through to resize.
    let out_320 = dir.join("out-320.jpg");
    assert!(!try_passthrough(&src_jpg, 320, false, &out_320).unwrap());
    assert!(!out_320.exists());

    // Format mismatch (JPEG requested as keep_alpha PNG): must fall through.
    let out_png = dir.join("out-480.png");
    assert!(!try_passthrough(&src_jpg, 480, true, &out_png).unwrap());
    assert!(!out_png.exists());

    // PNG requested as JPEG (!keep_alpha): must fall through.
    let src_png = dir.join("logo.png");
    image::RgbaImage::from_pixel(200, 100, image::Rgba([255, 255, 255, 128]))
        .save_with_format(&src_png, image::ImageFormat::Png)
        .unwrap();
    let out_from_png = dir.join("from-png.jpg");
    assert!(!try_passthrough(&src_png, 480, false, &out_from_png).unwrap());
    // Same PNG with keep_alpha=true passes through cleanly.
    let out_keep_alpha = dir.join("keep-alpha.png");
    assert!(try_passthrough(&src_png, 480, true, &out_keep_alpha).unwrap());
    assert_eq!(
        std::fs::read(&src_png).unwrap(),
        std::fs::read(&out_keep_alpha).unwrap()
    );

    // Non-image / corrupt bytes fall through so resize reports a decode error.
    let bad = dir.join("error.html");
    std::fs::write(&bad, b"<html>502 Bad Gateway</html>").unwrap();
    let out_bad = dir.join("bad.jpg");
    assert!(!try_passthrough(&bad, 480, false, &out_bad).unwrap());

    std::fs::remove_dir_all(&dir).unwrap();
}

use irori_services::art_cache::ambient::{AMBIENT_WIDTH, read_ambient, tonal_range, write_ambient};
use irori_services::art_cache::encode::{max_thumb_height, resize, try_passthrough};
use irori_services::art_cache::paths::{ambient_paths, aspect_of, physical_thumb_path, thumb_path};
use irori_services::art_cache::pipeline::{
    LocalThumbSource, larger_cached_thumb, probe_local_thumb_source, produce_from_source,
};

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
    irori_core::fs_guard::remove_dir_all(&dir).unwrap();
}

#[test]
fn ambient_blur_variants_use_distinct_sigmas_and_cache_suffixes() {
    assert_eq!(AmbientBlur::Standard.sigma(), 1.1);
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
    irori_core::fs_guard::remove_dir_all(&dir).unwrap();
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
    assert_eq!(bucket(720), 720);
    assert_eq!(bucket(721), 960);
    assert_eq!(bucket(960), 960);
    assert_eq!(bucket(961), 1280);
    assert_eq!(bucket(1921), 2560);
    assert_eq!(bucket(2561), 3840);
    assert_eq!(bucket(5000), 3840);
}

#[test]
fn hero_passthrough_measurement() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("hero-3840x1240.jpg");
    // Synthesize a realistic 3840x1240 hero JPEG (~800-1200 KiB, typical Steam library_hero_2x).
    let img = image::RgbImage::from_fn(3840, 1240, |x, y| {
        let bx = (x / 16) as u8;
        let by = (y / 16) as u8;
        let fine = (((x / 3) ^ (y / 3)) & 0x1f) as u8;
        let r = bx.wrapping_mul(5).wrapping_add(fine);
        let g = by.wrapping_mul(7).wrapping_add(fine);
        let b = bx.wrapping_add(by).wrapping_mul(3).wrapping_add(fine);
        image::Rgb([r, g, b])
    });
    {
        let file = std::io::BufWriter::new(std::fs::File::create(&src).unwrap());
        image::codecs::jpeg::JpegEncoder::new_with_quality(file, 88)
            .encode_image(&img)
            .unwrap();
    }
    let src_bytes = std::fs::metadata(&src).unwrap().len();
    let req_width = bucket(3345);
    let out = tmp.path().join(format!("hero-{req_width}.jpg"));
    let rt = tokio::runtime::Runtime::new().unwrap();
    let start = Instant::now();
    rt.block_on(produce_from_source(
        src.clone(),
        req_width,
        false,
        out.clone(),
    ))
    .unwrap();
    let elapsed = start.elapsed();
    let (out_w, out_h) = image::image_dimensions(&out).unwrap();
    let out_bytes = std::fs::metadata(&out).unwrap().len();
    #[cfg(unix)]
    let same_inode = {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(&src).unwrap().ino() == std::fs::metadata(&out).unwrap().ino()
    };
    #[cfg(not(unix))]
    let same_inode = false;
    println!(
        "BENCH_HERO src_bytes={src_bytes} req_bucket={req_width} out_dims={out_w}x{out_h} out_bytes={out_bytes} same_inode={same_inode} wall_ms={:.2}",
        elapsed.as_secs_f64() * 1000.0
    );
    assert_eq!(req_width, 3840);
    assert_eq!((out_w, out_h), (3840, 1240));
    assert_eq!(out_bytes, src_bytes);
    #[cfg(unix)]
    assert!(
        same_inode,
        "expected zero-copy hard_link passthrough on same filesystem"
    );
}

#[test]
fn resize_caps_extreme_tall_aspect_while_preserving_covers() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();

    // Standard 2:3 portrait cover (600x900) keeps full 2:3 ratio at width 480 -> 480x720.
    let cover_src = dir.join("cover.jpg");
    image::RgbImage::from_pixel(600, 900, image::Rgb([80, 120, 160]))
        .save_with_format(&cover_src, image::ImageFormat::Jpeg)
        .unwrap();
    let cover_out = dir.join("cover-480.jpg");
    resize(&cover_src, 480, false, &cover_out).unwrap();
    let cover_img = image::open(&cover_out).unwrap();
    assert_eq!((cover_img.width(), cover_img.height()), (480, 720));

    // Extreme vertical image (400x2000, 5:1) is rejected by passthrough and clamped to height <= 960.
    let tall_src = dir.join("tall.jpg");
    image::RgbImage::from_pixel(400, 2000, image::Rgb([160, 80, 120]))
        .save_with_format(&tall_src, image::ImageFormat::Jpeg)
        .unwrap();
    let tall_pass = dir.join("tall-pass.jpg");
    assert!(!try_passthrough(&tall_src, 480, false, &tall_pass).unwrap());
    let tall_out = dir.join("tall-480.jpg");
    resize(&tall_src, 480, false, &tall_out).unwrap();
    let tall_img = image::open(&tall_out).unwrap();
    assert_eq!(tall_img.height(), max_thumb_height(480));
    assert_eq!(tall_img.width(), 192);
}

#[gpui_kit::test]
fn drop_image_asset_evicts_both_asset_table_and_sprite_atlas(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{
        Image, ImageFormat, IntoElement, ParentElement as _, Render, Styled as _, div, img,
    };

    struct Holder(Arc<Image>);
    impl Render for Holder {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            div().size_full().child(img(self.0.clone()).size_full())
        }
    }

    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#ffffff"/></svg>"##;
    let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.to_vec()));
    let image_for_view = image.clone();
    let (_view, vcx) = cx.add_window_view(|_, _| Holder(image_for_view));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    let rendered = vcx.update(|window, cx| {
        let rendered = image
            .clone()
            .get_render_image(window, cx)
            .expect("SVG image should decode and upload");
        assert!(window.has_image_atlas_entry(&rendered));
        assert!(image.is_asset_cached(cx));
        drop_image_asset(image.clone(), Some(window), cx);
        assert!(!image.is_asset_cached(cx));
        assert!(!window.has_image_atlas_entry(&rendered));
        rendered
    });
    assert_eq!(rendered.frame_count(), 1);
}

#[gpui_kit::test]
fn lru_image_cache_honors_small_capacity_and_deferred_does_not_leak_global_asset(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        ImageSource, IntoElement, ParentElement as _, Render, Styled as _, deferred, div, img,
    };

    let tmp = tempfile::tempdir().unwrap();
    let mut paths: Vec<Arc<Path>> = Vec::new();
    for i in 0..5u8 {
        let p = tmp.path().join(format!("img-{i}.png"));
        image::RgbaImage::from_pixel(16, 16, image::Rgba([i * 40, 100, 180, 255]))
            .save_with_format(&p, image::ImageFormat::Png)
            .unwrap();
        paths.push(p.into());
    }

    struct DeferredView {
        cache: Entity<LruImageCache>,
        paths: Vec<Arc<Path>>,
    }
    impl Render for DeferredView {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let mut root = div().size_full().image_cache(self.cache.clone());
            for path in &self.paths {
                root = root.child(
                    deferred(
                        div()
                            .image_cache(self.cache.clone())
                            .child(img(path.clone()).size(gpui_kit::px(16.))),
                    )
                    .with_priority(1),
                );
            }
            root
        }
    }

    let first_batch = paths[..4].to_vec();
    let (view, vcx) = cx.add_window_view(|_, cx| DeferredView {
        cache: LruImageCache::new(4, cx),
        paths: first_batch,
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    // Shift the window of mounted deferred images to trigger LRU eviction at capacity 4.
    let second_batch = paths[1..5].to_vec();
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.paths = second_batch;
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    vcx.update(|window, cx| {
        let cache = view.read(cx).cache.clone();
        assert_eq!(
            cache.read(cx).len(),
            4,
            "cache should honor capacity 4 after eviction"
        );
        for path in &paths {
            let src = ImageSource::from(path.clone());
            assert!(
                !src.is_asset_cached(cx),
                "deferred img with explicit image_cache must not leak into App::loading_assets"
            );
        }
        cache.update(cx, |c, cx| c.clear(Some(window), cx));
        assert!(cache.read(cx).is_empty());
    });
}

#[gpui_kit::test]
fn byte_budget_evicts_lru_before_item_capacity(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{Entity, IntoElement, ParentElement as _, Render, Styled as _, div, img};

    let dir = tempfile::tempdir().unwrap();
    // Each 256x256 PNG decodes to 256 * 256 * 4 = 262_144 bytes (256 KiB).
    let mut paths: Vec<Arc<Path>> = Vec::new();
    for i in 0..4u8 {
        let p = dir.path().join(format!("big-{i}.png"));
        image::RgbaImage::from_pixel(256, 256, image::Rgba([i * 50, 120, 200, 255]))
            .save(&p)
            .unwrap();
        paths.push(Arc::from(p));
    }

    struct BudgetView {
        cache: Entity<LruImageCache>,
        paths: Vec<Arc<Path>>,
    }
    impl Render for BudgetView {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let mut root = div().size_full().image_cache(self.cache.clone());
            for path in &self.paths {
                root = root.child(img(path.clone()).size(gpui_kit::px(32.)));
            }
            root
        }
    }

    // Item cap is generous (16), but byte budget is 512 KiB (fits at most 2 of the 4 images).
    let budget = 2 * 256 * 256 * 4;
    let (view, vcx) = cx.add_window_view(|_, cx| BudgetView {
        cache: LruImageCache::with_budget(16, budget, cx),
        paths: paths[..2].to_vec(),
    });
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
    }
    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        assert_eq!(cache.read(cx).len(), 2);
        assert_eq!(cache.read(cx).total_bytes(), budget);
    });

    // Load 2 more 256 KiB images; byte budget must evict the older pair so total_bytes <= budget.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.paths = paths[2..4].to_vec();
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
    }
    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        assert!(
            cache.read(cx).total_bytes() <= budget,
            "expected total_bytes ({}) <= budget ({})",
            cache.read(cx).total_bytes(),
            budget
        );
        assert_eq!(cache.read(cx).len(), 2);
    });
}

#[gpui_kit::test]
fn clear_bumps_generation_and_discards_inflight_decodes(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{Entity, IntoElement, ParentElement as _, Render, Styled as _, div, img};

    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("inflight.png");
    image::RgbaImage::from_pixel(128, 128, image::Rgba([90, 180, 240, 255]))
        .save(&p)
        .unwrap();
    let path: Arc<Path> = Arc::from(p);

    struct ClearView {
        cache: Entity<LruImageCache>,
        show: Option<Arc<Path>>,
    }
    impl Render for ClearView {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let mut root = div().size_full().image_cache(self.cache.clone());
            if let Some(p) = &self.show {
                root = root.child(img(p.clone()).size(gpui_kit::px(32.)));
            }
            root
        }
    }

    let (view, vcx) = cx.add_window_view(|_, cx| ClearView {
        cache: LruImageCache::with_budget(8, 2 * 1024 * 1024, cx),
        show: Some(path),
    });

    // Draw once to kick off the async decode without parking background tasks yet.
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
        let cache = view.read(cx).cache.clone();
        assert_eq!(cache.read(cx).len(), 1);
        let gen_before = cache.read(cx).generation();
        // Unmount image and clear cache while decode is still in flight.
        view.update(cx, |v, cx| {
            v.show = None;
            cx.notify();
        });
        cache.update(cx, |c, cx| c.clear(Some(window), cx));
        assert_eq!(cache.read(cx).generation(), gen_before.wrapping_add(1));
        assert!(cache.read(cx).is_empty());
        assert_eq!(cache.read(cx).total_bytes(), 0);
    });

    // Let background workers finish any in-flight decode; cache must remain empty.
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
        let cache = view.read(cx).cache.clone();
        assert!(
            cache.read(cx).is_empty(),
            "stale in-flight decode must not repopulate cache after clear()"
        );
        assert_eq!(cache.read(cx).total_bytes(), 0);
    });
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
    irori_core::fs_guard::remove_dir_all(&dir).unwrap();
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
    irori_core::fs_guard::remove_dir_all(&dir).unwrap();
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

    irori_core::fs_guard::remove_dir_all(&dir).unwrap();
}

#[test]
fn larger_cached_thumb_downscales_without_touching_orig() {
    let dir = std::env::temp_dir().join(format!("irori-art-downscale-{}", std::process::id()));
    let _ = irori_core::fs_guard::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let key = "deadbeef";
    let thumb_1280 = dir.join(format!("{key}-1280.jpg"));
    let thumb_1920 = dir.join(format!("{key}-1920.jpg"));
    image::RgbImage::from_pixel(1280, 720, image::Rgb([30, 90, 180]))
        .save_with_format(&thumb_1280, image::ImageFormat::Jpeg)
        .unwrap();
    image::RgbImage::from_pixel(1920, 1080, image::Rgb([200, 50, 50]))
        .save_with_format(&thumb_1920, image::ImageFormat::Jpeg)
        .unwrap();

    // Picks the smallest larger bucket (`1280.jpg`, not `1920.jpg`) without needing `orig/`.
    let picked = larger_cached_thumb(&dir, key, 960, false).expect("should find 1280.jpg");
    assert_eq!(picked, thumb_1280);

    // Alpha requests never reuse opaque `.jpg` thumbnails.
    assert_eq!(larger_cached_thumb(&dir, key, 960, true), None);

    // At the top bucket (1920), no larger bucket exists.
    assert_eq!(larger_cached_thumb(&dir, key, 1920, false), None);

    // Downscaling from the cached `1280.jpg` produces a valid `960x540` thumbnail.
    let out_960 = dir.join(format!("{key}-960.jpg"));
    resize(&picked, 960, false, &out_960).unwrap();
    let decoded = image::open(&out_960).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (960, 540));

    irori_core::fs_guard::remove_dir_all(&dir).unwrap();
}

#[gpui_kit::test]
fn byte_budget_evicts_immediately_on_async_decode_completion_without_second_paint(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Entity, IntoElement, ParentElement as _, Render, Styled as _, div, img};

    let dir = tempfile::tempdir().unwrap();
    let mut paths: Vec<Arc<Path>> = Vec::new();
    for i in 0..4u8 {
        let p = dir.path().join(format!("async-{i}.png"));
        image::RgbaImage::from_pixel(256, 256, image::Rgba([i * 40, 100, 180, 255]))
            .save(&p)
            .unwrap();
        paths.push(Arc::from(p));
    }

    struct View {
        cache: Entity<LruImageCache>,
        paths: Vec<Arc<Path>>,
    }
    impl Render for View {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let mut root = div().size_full().image_cache(self.cache.clone());
            for path in &self.paths {
                root = root.child(img(path.clone()).size(gpui_kit::px(32.)));
            }
            root
        }
    }

    let budget = 2 * 256 * 256 * 4;
    let (view, vcx) = cx.add_window_view(|_, cx| View {
        cache: LruImageCache::with_budget(16, budget, cx),
        paths: paths[..2].to_vec(),
    });
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        assert_eq!(cache.read(cx).len(), 2);
        assert_eq!(cache.read(cx).total_bytes(), budget);
    });

    // Switch to 2 new images and perform only a single draw; byte eviction must
    // fire automatically when their async decodes resolve with no extra draw.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.paths = paths[2..4].to_vec();
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        assert_eq!(cache.read(cx).len(), 2);
        assert_eq!(cache.read(cx).total_bytes(), budget);
    });
}

#[gpui_kit::test]
fn superseded_width_bucket_is_evicted_on_newer_width_decode(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{Entity, IntoElement, ParentElement as _, Render, Styled as _, div, img};

    let dir = tempfile::tempdir().unwrap();
    let p240 = dir.path().join("deadbeef0123-240.jpg");
    let p320 = dir.path().join("deadbeef0123-320.jpg");
    image::RgbImage::from_pixel(240, 360, image::Rgb([50, 100, 150]))
        .save_with_format(&p240, image::ImageFormat::Jpeg)
        .unwrap();
    image::RgbImage::from_pixel(320, 480, image::Rgb([80, 140, 200]))
        .save_with_format(&p320, image::ImageFormat::Jpeg)
        .unwrap();
    let p240: Arc<Path> = Arc::from(p240);
    let p320: Arc<Path> = Arc::from(p320);

    struct View {
        cache: Entity<LruImageCache>,
        path: Arc<Path>,
    }
    impl Render for View {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            div()
                .size_full()
                .image_cache(self.cache.clone())
                .child(img(self.path.clone()).size(gpui_kit::px(64.)))
        }
    }

    let (view, vcx) = cx.add_window_view(|_, cx| View {
        cache: LruImageCache::with_budget(16, DEFAULT_IMAGE_BUDGET_BYTES, cx),
        path: p240.clone(),
    });
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        assert_eq!(cache.read(cx).len(), 1);
        assert_eq!(cache.read(cx).total_bytes(), 240 * 360 * 4);
    });

    // Switch to the wider bucket (simulating a Wayland scale change). Even with
    // plenty of byte/item headroom, the superseded 240px entry must be evicted.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.path = p320.clone();
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        assert_eq!(
            cache.read(cx).len(),
            1,
            "superseded 240px bucket must be evicted once 320px finishes decoding"
        );
        assert_eq!(cache.read(cx).total_bytes(), 320 * 480 * 4);
    });
}

#[gpui_kit::test]
fn burst_drain_hook_fires_once_on_one_to_zero_edge_and_zero_when_idle(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_TRACKER: cache::BurstTracker = cache::BurstTracker::new();
    static HOOK_CALLS: AtomicUsize = AtomicUsize::new(0);
    fn count_hook(_: &mut gpui_kit::App) {
        HOOK_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    HOOK_CALLS.store(0, Ordering::SeqCst);
    TEST_TRACKER.set_hook(count_hook);

    // Idle state must never fire the hook.
    cx.run_until_parked();
    assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 0);
    assert_eq!(TEST_TRACKER.in_flight(), 0);

    cx.update(|cx| {
        let g1 = TEST_TRACKER.enter();
        let g2 = TEST_TRACKER.enter();
        assert_eq!(TEST_TRACKER.in_flight(), 2);
        g1.finish(cx);
        assert_eq!(
            HOOK_CALLS.load(Ordering::SeqCst),
            0,
            "hook must not fire while another job is still in flight"
        );
        g2.finish(cx);
        assert_eq!(
            HOOK_CALLS.load(Ordering::SeqCst),
            1,
            "hook must fire once on the 1 -> 0 burst-drain edge"
        );
        assert_eq!(TEST_TRACKER.in_flight(), 0);

        // Dropping a cancelled guard decrements cleanly without leaking.
        let cancelled = TEST_TRACKER.enter();
        drop(cancelled);
        assert_eq!(TEST_TRACKER.in_flight(), 0);
        assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 1);
    });

    cx.run_until_parked();
    assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 1);
}

#[gpui_kit::test]
fn active_frame_exceeding_capacity_does_not_thrash_and_evicts_once_off_frame(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Entity, IntoElement, ParentElement as _, Render, Styled as _, div, img};

    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<Arc<Path>> = (0..8u8)
        .map(|i| {
            let p = dir.path().join(format!("page-{i}.png"));
            image::RgbaImage::from_pixel(64, 64, image::Rgba([i * 30, 120, 200, 255]))
                .save(&p)
                .unwrap();
            Arc::from(p)
        })
        .collect();

    struct GridView {
        cache: Entity<LruImageCache>,
        paths: Vec<Arc<Path>>,
    }
    impl Render for GridView {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let mut root = div().size_full().image_cache(self.cache.clone());
            for path in &self.paths {
                root = root.child(img(path.clone()).size(gpui_kit::px(32.)));
            }
            root
        }
    }

    // Mount 8 images against capacity 4 (reproducing Deals/Recomp/Lightbox):
    // every image in the active frame must complete decoding without evicting
    // earlier siblings mid-frame.
    let (view, vcx) = cx.add_window_view(|_, cx| GridView {
        cache: LruImageCache::with_budget(4, DEFAULT_IMAGE_BUDGET_BYTES, cx),
        paths: paths.clone(),
    });
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        assert_eq!(cache.read(cx).len(), 8);
        assert_eq!(cache.read(cx).total_bytes(), 8 * 64 * 64 * 4);
    });

    // Once the view narrows to 2 already-cached images, the 6 off-frame entries
    // must be evicted back down to capacity 4 after the frame finishes.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.paths = paths[..2].to_vec();
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        assert_eq!(cache.read(cx).len(), 4);
        assert_eq!(cache.read(cx).total_bytes(), 4 * 64 * 64 * 4);
    });
}

#[gpui_kit::test]
fn prepended_misses_in_new_frame_never_evict_still_visible_siblings(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        Entity, IntoElement, ParentElement as _, Render, Resource, Styled as _, div, img,
    };

    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<Arc<Path>> = (0..5u8)
        .map(|i| {
            let p = dir.path().join(format!("scroll-{i}.png"));
            image::RgbaImage::from_pixel(256, 256, image::Rgba([i * 45, 90, 170, 255]))
                .save(&p)
                .unwrap();
            Arc::from(p)
        })
        .collect();

    struct ScrollView {
        cache: Entity<LruImageCache>,
        paths: Vec<Arc<Path>>,
    }
    impl Render for ScrollView {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let mut root = div().size_full().image_cache(self.cache.clone());
            for path in &self.paths {
                root = root.child(img(path.clone()).size(gpui_kit::px(32.)));
            }
            root
        }
    }

    // Tight budget (2 images) while 3 images are visible (reproducing scrolling
    // up in Library Grid): prepending a new top row must NOT evict the still-
    // visible lower rows before they paint in the same frame.
    let budget = 2 * 256 * 256 * 4;
    let (view, vcx) = cx.add_window_view(|_, cx| ScrollView {
        cache: LruImageCache::with_budget(3, budget, cx),
        paths: paths[2..5].to_vec(),
    });
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    // Scroll up: prepend `paths[0]` and `paths[1]` ahead of still-visible `paths[2]`.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.paths = vec![paths[0].clone(), paths[1].clone(), paths[2].clone()];
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
        // `paths[2]` must remain immediately ready (never evicted mid-frame and forced to flash).
        let cache = view.read(cx).cache.clone();
        assert!(
            cache.read(cx).is_ready(&Resource::Path(paths[2].clone())),
            "still-visible sibling must stay ready without flashing when new rows prepend"
        );
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        assert_eq!(cache.read(cx).len(), 3);
    });
}

#[gpui_kit::test]
fn off_frame_loading_entries_are_cancelled_while_ready_entries_stay_warm(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        Entity, IntoElement, ParentElement as _, Render, Resource, Styled as _, div, img,
    };

    let dir = tempfile::tempdir().unwrap();
    let mk = |name: &str, rgb: [u8; 4]| -> Arc<Path> {
        let p = dir.path().join(name);
        image::RgbaImage::from_pixel(64, 64, image::Rgba(rgb))
            .save(&p)
            .unwrap();
        Arc::from(p)
    };
    let ready_img = mk("ready.png", [20, 140, 220, 255]);
    let scrolled_past = mk("scrolled-past.png", [220, 60, 40, 255]);
    let landed = mk("landed.png", [40, 200, 90, 255]);

    struct FastScrollView {
        cache: Entity<LruImageCache>,
        paths: Vec<Arc<Path>>,
    }
    impl Render for FastScrollView {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let mut root = div().size_full().image_cache(self.cache.clone());
            for path in &self.paths {
                root = root.child(img(path.clone()).size(gpui_kit::px(32.)));
            }
            root
        }
    }

    let (view, vcx) = cx.add_window_view(|_, cx| FastScrollView {
        cache: LruImageCache::with_budget(16, DEFAULT_IMAGE_BUDGET_BYTES, cx),
        paths: vec![ready_img.clone()],
    });
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    // Paint `scrolled_past` so it enters `Loading`, then immediately paint the
    // next frame with `landed` before background decoding completes.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.paths = vec![scrolled_past.clone()];
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.paths = vec![landed.clone()];
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        let c = cache.read(cx);
        assert!(
            c.is_ready(&Resource::Path(ready_img.clone())),
            "previously decoded off-frame Ready image must stay warm within budget"
        );
        assert!(
            c.is_ready(&Resource::Path(landed.clone())),
            "currently visible landed image must finish decoding"
        );
        assert!(
            !c.is_ready(&Resource::Path(scrolled_past.clone())),
            "off-frame Loading image must be cancelled at paint-pass end"
        );
    });
}

#[test]
fn probe_local_thumb_source_prefers_bigger_thumb_then_orig_then_download() {
    let dir = tempfile::tempdir().expect("tempdir");
    let thumbs = dir.path().join("thumbs");
    std::fs::create_dir_all(&thumbs).unwrap();
    let orig = dir.path().join("orig/abc123456789012345678901");
    let key = "abc123456789012345678901";

    assert!(matches!(
        probe_local_thumb_source(Some(&thumbs), &orig, key, 320, false),
        LocalThumbSource::NeedsDownload
    ));

    std::fs::create_dir_all(orig.parent().unwrap()).unwrap();
    std::fs::write(&orig, b"orig").unwrap();
    assert!(matches!(
        probe_local_thumb_source(Some(&thumbs), &orig, key, 320, false),
        LocalThumbSource::Orig(ref p) if p == &orig
    ));

    let bigger = thumbs.join(format!("{key}-720.jpg"));
    std::fs::write(&bigger, b"bigger").unwrap();
    assert!(matches!(
        probe_local_thumb_source(Some(&thumbs), &orig, key, 320, false),
        LocalThumbSource::BiggerThumb(ref p) if p == &bigger
    ));
}

#[gpui_kit::test]
fn lru_image_cache_coalesces_burst_decode_notifications(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{IntoElement, ParentElement as _, Render, Resource, Styled as _, div, img};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = tempfile::tempdir().expect("tempdir");
    let paths: Vec<Arc<Path>> = (0..12)
        .map(|i| {
            let p = dir.path().join(format!("tile-{i}.png"));
            image::RgbaImage::from_pixel(32, 32, image::Rgba([i as u8 * 20, 120, 200, 255]))
                .save(&p)
                .unwrap();
            Arc::from(p.as_path())
        })
        .collect();

    struct BurstView {
        cache: Entity<LruImageCache>,
        paths: Vec<Arc<Path>>,
        notifies: Arc<AtomicUsize>,
    }
    impl Render for BurstView {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let mut root = div().size_full().image_cache(self.cache.clone());
            for p in &self.paths {
                root = root.child(img(p.clone()).size(gpui_kit::px(32.)));
            }
            root
        }
    }

    let notifies = Arc::new(AtomicUsize::new(0));
    let n_clone = Arc::clone(&notifies);
    let paths_clone = paths.clone();
    let (view, vcx) = cx.add_window_view(move |_, cx| {
        let entity = cx.entity();
        cx.observe(&entity, move |_, _, _| {
            n_clone.fetch_add(1, Ordering::Relaxed);
        })
        .detach();
        BurstView {
            cache: LruImageCache::with_budget(24, DEFAULT_IMAGE_BUDGET_BYTES, cx),
            paths: paths_clone,
            notifies: Arc::clone(&notifies),
        }
    });

    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let count = view.read_with(vcx, |v, _| v.notifies.load(Ordering::Relaxed));
    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        let c = cache.read(cx);
        for p in &paths {
            assert!(
                c.is_ready(&Resource::Path(p.clone())),
                "every burst image must finish decoding: {}",
                p.display()
            );
        }
    });
    assert!(
        count >= 1 && count < paths.len(),
        "expected coalesced view notifications (< {}), got {count}",
        paths.len()
    );
}

#[test]
fn produce_and_produce_cover_pass_through_valid_local_svg_and_reject_invalid() {
    let tmp = tempfile::tempdir().unwrap();
    let valid_svg = tmp.path().join("org.flatpak.Builder.svg");
    std::fs::write(
        &valid_svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32"/></svg>"#,
    )
    .unwrap();
    let invalid_svg = tmp.path().join("broken.svg");
    std::fs::write(&invalid_svg, b"definitely not svg").unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let sched = ArtScheduler::new(2);
        let valid_url = valid_svg.to_string_lossy().to_string();
        let s1 = sched.clone();
        let produced = pipeline::resolve_thumb(&valid_url, 160, true, move || async move {
            acquire_download(&s1, 1).await
        })
        .await
        .expect("valid local svg should pass through");
        assert_eq!(produced.path, valid_svg);
        assert!(produced.from_disk);

        let s2 = sched.clone();
        let covered = pipeline::resolve_cover(&valid_url, 160, 160, true, move || async move {
            acquire_download(&s2, 2).await
        })
        .await
        .expect("valid local svg should pass through cover pipeline");
        assert_eq!(covered.path, valid_svg);
        assert_eq!(covered.aspect, Some(1.0));

        let invalid_url = invalid_svg.to_string_lossy().to_string();
        let s3 = sched.clone();
        assert!(
            pipeline::resolve_thumb(&invalid_url, 160, true, move || async move {
                acquire_download(&s3, 3).await
            })
            .await
            .is_err()
        );
        assert!(
            pipeline::resolve_cover(&invalid_url, 160, 160, true, move || async move {
                acquire_download(&sched, 4).await
            })
            .await
            .is_err()
        );
    });
}

#[gpui_kit::test]
fn art_store_get_physical_and_ambient_resolve_disk_cache_asynchronously(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::sync::Once;
    use std::time::{Duration, Instant};

    cx.executor().allow_parking();
    static INIT_PATHS: Once = Once::new();
    INIT_PATHS.call_once(|| {
        let dir = tempfile::tempdir().expect("tempdir").keep();
        irori_core::Paths::init(irori_core::Paths::under(&dir));
    });
    let backend = irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::init(backend.clone(), cx);
    });

    // 1. Pre-existing disk thumbnail: first ArtStore::get returns Loading (zero UI I/O),
    // then resolves Ready with is_fresh == false (no arrival fade).
    let thumb_url = "https://example.invalid/preexisting-async-thumb.jpg";
    let thumb = thumb_path(thumb_url, bucket(240), false);
    std::fs::create_dir_all(thumb.parent().unwrap()).unwrap();
    image::RgbImage::from_pixel(240, 360, image::Rgb([30, 90, 160]))
        .save_with_format(&thumb, image::ImageFormat::Jpeg)
        .unwrap();

    let first_thumb =
        cx.update(|cx| art_store(cx).update(cx, |s, cx| s.get(thumb_url, 240, false, cx)));
    assert_eq!(first_thumb, Art::Loading);

    let deadline = Instant::now() + Duration::from_secs(10);
    let ready_thumb = loop {
        match cx.update(|cx| art_store(cx).update(cx, |s, cx| s.get(thumb_url, 240, false, cx))) {
            Art::Ready(p) => break p,
            Art::Loading => {
                assert!(Instant::now() < deadline, "async thumb timed out");
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(10));
            }
            Art::Missing => panic!("expected cached thumb Ready"),
        }
    };
    assert_eq!(ready_thumb, thumb.into());
    assert!(
        !cx.update(|cx| art_store(cx).update(cx, |s, _| s.is_fresh(thumb_url, 240, false))),
        "disk-cached thumb must not fade in"
    );

    // 2. Pre-existing physical cutout: first get_physical returns Loading, then resolves Ready.
    let phys_url = "https://example.invalid/preexisting-async-physical.png";
    let phys = physical_thumb_path(phys_url, bucket(240));
    std::fs::create_dir_all(phys.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(120, 120, image::Rgba([200, 60, 40, 255]))
        .save_with_format(&phys, image::ImageFormat::Png)
        .unwrap();

    let candidates = vec![phys_url.to_string()];
    let first_phys =
        cx.update(|cx| art_store(cx).update(cx, |s, cx| s.get_physical(&candidates, 240, cx)));
    assert_eq!(first_phys, Art::Loading);

    let deadline = Instant::now() + Duration::from_secs(10);
    let ready_phys = loop {
        match cx.update(|cx| art_store(cx).update(cx, |s, cx| s.get_physical(&candidates, 240, cx)))
        {
            Art::Ready(p) => break p,
            Art::Loading => {
                assert!(Instant::now() < deadline, "async physical timed out");
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(10));
            }
            Art::Missing => panic!("expected cached physical Ready"),
        }
    };
    assert_eq!(ready_phys, phys.into());

    // 3. Pre-existing ambient backdrop: first ambient_with_blur returns None, then resolves Some.
    let amb_url = "https://example.invalid/preexisting-async-ambient.jpg";
    let (amb_img, amb_rgb) = ambient_paths(amb_url, AmbientBlur::Soft);
    let src_dir = tempfile::tempdir().unwrap();
    let src_img = src_dir.path().join("amb-src.png");
    image::RgbImage::from_pixel(320, 180, image::Rgb([190, 80, 40]))
        .save(&src_img)
        .unwrap();
    let expected_amb = write_ambient(&src_img, AmbientBlur::Soft, &amb_img, &amb_rgb).unwrap();

    let first_amb = cx.update(|cx| ambient_with_blur(amb_url, AmbientBlur::Soft, cx));
    assert!(
        first_amb.is_none(),
        "ambient must probe disk asynchronously"
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    let ready_amb = loop {
        if let Some(a) = cx.update(|cx| ambient_with_blur(amb_url, AmbientBlur::Soft, cx)) {
            break a;
        }
        assert!(Instant::now() < deadline, "async ambient timed out");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(ready_amb, expected_amb);
}

#[test]
fn logo_cache_disk_miss_does_not_respawn_until_fetch_allowed_and_upgrades_inflight_probe() {
    use super::logo::LogoCache;

    let mut cache = LogoCache::default();
    let url = "https://example.invalid/logo.png";

    // 1. Initial disk-only probe spawns once.
    let key = cache
        .begin_request(url, 512, false)
        .expect_err("initial probe should spawn");
    // Repeated calls while in flight wait without respawning.
    assert_eq!(cache.begin_request(url, 512, false), Ok(Art::Loading));
    // Disk miss with no upgrade records probed_miss and returns false (no notify).
    cache.pending.remove(&key);
    assert!(!cache.finish_miss(&key));
    // Subsequent disk-only calls stay idle (no infinite respawn loop).
    assert_eq!(cache.begin_request(url, 512, false), Ok(Art::Loading));

    // 2. Once focus settles (allow_fetch = true), probed_miss is cleared and fetch spawns.
    let key_fetch = cache
        .begin_request(url, 512, true)
        .expect_err("fetch should spawn after focus settle");
    cache.pending.remove(&key_fetch);

    // 3. If allow_fetch = true arrives while a disk-only probe is still in flight,
    // finishing that probe with a miss triggers an immediate upgrade fetch.
    let url2 = "https://example.invalid/logo2.png";
    let key2 = cache
        .begin_request(url2, 512, false)
        .expect_err("initial probe2 should spawn");
    assert_eq!(cache.begin_request(url2, 512, true), Ok(Art::Loading));
    cache.pending.remove(&key2);
    assert!(cache.finish_miss(&key2));
    assert!(cache.begin_request(url2, 512, true).is_err());
}

#[test]
fn url_key_borrowed_lookup_matches_owned_keys_across_maps_and_sets() {
    let mut ready: HashMap<ArtKey, u32> = HashMap::new();
    let owned = ArtKey::new(
        SharedString::from("https://cdn.example/a.jpg"),
        (480, false),
    );
    ready.insert(owned.clone(), 42);

    let hit = UrlKeyRef("https://cdn.example/a.jpg", (480u32, false));
    let miss_width = UrlKeyRef("https://cdn.example/a.jpg", (720u32, false));
    let miss_alpha = UrlKeyRef("https://cdn.example/a.jpg", (480u32, true));
    assert_eq!(ready.get(&hit as &dyn UrlKeyLookup<_>), Some(&42));
    assert_eq!(ready.get(&miss_width as &dyn UrlKeyLookup<_>), None);
    assert_eq!(ready.get(&miss_alpha as &dyn UrlKeyLookup<_>), None);

    let mut failed: FailureTracker<ArtKey> = FailureTracker::default();
    let now = Instant::now();
    failed.record(owned, true, now);
    assert!(failed.is_blocked(&hit as &dyn UrlKeyLookup<_>, now));
    assert!(!failed.is_blocked(&miss_width as &dyn UrlKeyLookup<_>, now));
}

#[gpui_kit::test]
fn lru_image_cache_intrusive_touch_orders_eviction_by_recency(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{
        Entity, IntoElement, ParentElement as _, Render, Resource, Styled as _, div, img,
    };

    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<Arc<Path>> = (0..4u8)
        .map(|i| {
            let p = dir.path().join(format!("lru-{i}.png"));
            image::RgbaImage::from_pixel(32, 32, image::Rgba([i * 50, 90, 170, 255]))
                .save(&p)
                .unwrap();
            Arc::from(p)
        })
        .collect();

    struct View {
        cache: Entity<LruImageCache>,
        paths: Vec<Arc<Path>>,
    }
    impl Render for View {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let mut root = div().size_full().image_cache(self.cache.clone());
            for path in &self.paths {
                root = root.child(img(path.clone()).size(gpui_kit::px(32.)));
            }
            root
        }
    }

    // Load [0, 1, 2] into capacity 3.
    let (view, vcx) = cx.add_window_view(|_, cx| View {
        cache: LruImageCache::with_budget(3, DEFAULT_IMAGE_BUDGET_BYTES, cx),
        paths: paths[..3].to_vec(),
    });
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    // Touch [0] so order becomes [1 (oldest), 2, 0 (newest)].
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.paths = vec![paths[0].clone()];
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    // Now paint [3]: off-frame oldest [1] must be evicted while [0] and [2] stay warm.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.paths = vec![paths[3].clone()];
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let cache = view.read(cx).cache.clone();
        let c = cache.read(cx);
        assert_eq!(c.len(), 3);
        assert!(
            c.is_ready(&Resource::Path(paths[0].clone())),
            "touched 0 stays"
        );
        assert!(
            !c.is_ready(&Resource::Path(paths[1].clone())),
            "oldest 1 evicted"
        );
        assert!(c.is_ready(&Resource::Path(paths[2].clone())), "2 stays");
        assert!(c.is_ready(&Resource::Path(paths[3].clone())), "3 loaded");
    });
}

#[gpui_kit::test]
fn lru_image_cache_prefetch_decodes_before_first_load(cx: &mut gpui_kit::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let img_path: Arc<Path> = dir.path().join("prefetch-hero.png").into();
    image::RgbaImage::from_pixel(64, 36, image::Rgba([40, 140, 220, 255]))
        .save_with_format(&img_path, image::ImageFormat::Png)
        .unwrap();
    let resource = gpui_kit::Resource::Path(img_path);

    let cache = cx.update(|cx| LruImageCache::new(4, cx));
    cx.update(|cx| {
        cache.update(cx, |c, cx| c.prefetch(resource.clone(), cx));
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if cx.read(|cx| cache.read(cx).is_ready(&resource)) {
            break;
        }
        assert!(Instant::now() < deadline, "prefetch decode timed out");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }

    // Calling prefetch again on an already-ready entry is a no-op.
    let len_before = cx.read(|cx| cache.read(cx).len());
    cx.update(|cx| {
        cache.update(cx, |c, cx| c.prefetch(resource.clone(), cx));
    });
    assert_eq!(cx.read(|cx| cache.read(cx).len()), len_before);
}

#[test]
fn thumb_asset_group_hashes_same_asset_buckets_without_heap_strings() {
    use gpui_kit::Resource;

    let g240 = cache::thumb_asset_group(&Resource::Path(
        Path::new("/cache/thumbs/0123456789abcdef01234567-240.jpg").into(),
    ));
    let g480 = cache::thumb_asset_group(&Resource::Path(
        Path::new("/cache/thumbs/0123456789abcdef01234567-480.jpg").into(),
    ));
    let other_ext = cache::thumb_asset_group(&Resource::Path(
        Path::new("/cache/thumbs/0123456789abcdef01234567-480.png").into(),
    ));
    let other_digest = cache::thumb_asset_group(&Resource::Path(
        Path::new("/cache/thumbs/fedcba9876543210fedcba98-480.jpg").into(),
    ));
    let non_bucket = cache::thumb_asset_group(&Resource::Path(
        Path::new("/cache/thumbs/0123456789abcdef01234567-999.jpg").into(),
    ));
    assert!(g240.is_some());
    assert_eq!(g240, g480);
    assert_ne!(g240, other_ext);
    assert_ne!(g240, other_digest);
    assert_eq!(non_bucket, None);
}

#[gpui_kit::test]
fn art_store_aspect_uses_ready_thumb_and_hydrated_digest_and_shrinks_transient_burst(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::sync::Once;

    cx.executor().allow_parking();
    static INIT_PATHS: Once = Once::new();
    INIT_PATHS.call_once(|| {
        let dir = tempfile::tempdir().expect("tempdir").keep();
        irori_core::Paths::init(irori_core::Paths::under(&dir));
    });
    let dir = tempfile::tempdir().unwrap();
    let img_path = dir.path().join("aspect-after-ready.jpg");
    image::RgbImage::from_pixel(200, 300, image::Rgb([50, 120, 190]))
        .save_with_format(&img_path, image::ImageFormat::Jpeg)
        .unwrap();
    let url = img_path.to_string_lossy().into_owned();

    let backend = irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::init(backend.clone(), cx);
    });

    // Hydrated aspect digest must answer `aspect()` immediately with no disk read.
    let hydrated_url = "https://example.invalid/hydrated-aspect.jpg";
    cx.update(|cx| {
        art_store(cx).update(cx, |s, cx| {
            let mut loaded = HashMap::new();
            loaded.insert(digest(hydrated_url), 1.5);
            s.hydrate_aspects(loaded);
            assert_eq!(s.aspect(hydrated_url, cx), Some(1.5));
        });
    });

    // Populate `ready` via `get()` first, then ask for `aspect()` afterwards.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if matches!(
            cx.update(|cx| art_store(cx).update(cx, |s, cx| s.get(&url, 240, false, cx))),
            Art::Ready(_)
        ) {
            break;
        }
        assert!(Instant::now() < deadline, "get() timed out");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }

    let deadline = Instant::now() + Duration::from_secs(10);
    let aspect_val = loop {
        if let Some(a) = cx.update(|cx| aspect(&url, cx)) {
            break a;
        }
        assert!(Instant::now() < deadline, "aspect() after ready timed out");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!((aspect_val - 1.5).abs() < 0.05, "got {aspect_val}");

    // Verify burst-grown transient maps shrink when empty.
    cx.update(|cx| {
        art_store(cx).update(cx, |s, _| {
            for i in 0..64u32 {
                s.pending.insert(
                    ArtKey::new(
                        SharedString::from(format!("https://example.invalid/{i}.jpg")),
                        (240, false),
                    ),
                    Pending::default(),
                );
            }
            assert!(s.pending.capacity() > TRANSIENT_SHRINK_CAP);
            s.pending.clear();
            s.shrink_transient();
            assert_eq!(s.pending.capacity(), 0);
        });
    });
}

#[gpui_kit::test]
fn hidden_trim_keeps_focus_and_discards_late_work_without_lowering_visible_budget(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Resource, WindowVisibility};
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<Arc<Path>> = (0..3)
        .map(|n| {
            let path = dir.path().join(format!("{n}.png"));
            image::RgbaImage::from_pixel(64, 32, image::Rgba([90, 80, 60, 255]))
                .save(&path)
                .unwrap();
            path.into()
        })
        .collect();
    let handle = cx.add_window(|_, _| gpui_kit::EmptyView);
    let cache = cx.update(|cx| {
        install(cx);
        let cache = LruImageCache::new(8, cx);
        art_store(cx).update(cx, |s, _| {
            s.ready.insert(
                ArtKey::new("focus".into(), (BUCKETS[0], false)),
                paths[0].clone(),
            );
        });
        cache.update(cx, |c, cx| {
            c.prefetch(Resource::Path(paths[0].clone()), cx);
            c.prefetch(Resource::Path(paths[1].clone()), cx);
        });
        cache
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let bytes = 64 * 32 * 4;
    while cx.read(|cx| cache.read(cx).total_bytes()) != bytes * 2 {
        assert!(Instant::now() < deadline);
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    handle
        .update(cx, |_, window, cx| {
            cache.update(cx, |c, cx| c.trim_hidden(&[], 0, window, cx));
            assert_eq!(
                cache.read(cx).total_bytes(),
                bytes * 2,
                "a visible window is protected"
            );
        })
        .unwrap();
    cx.simulate_window_visibility_change(handle.into(), WindowVisibility::Hidden);
    handle
        .update(cx, |_, window, cx| {
            cache.update(cx, |c, cx| {
                let before = c.generation();
                let budget = c.max_bytes();
                c.prefetch(Resource::Path(paths[2].clone()), cx);
                c.trim_hidden(&["focus"], bytes, window, cx);
                assert_eq!(c.generation(), before.wrapping_add(1));
                assert_eq!(c.max_bytes(), budget);
                assert!(c.is_ready(&Resource::Path(paths[0].clone())));
                assert_eq!(c.len(), 1);
            });
        })
        .unwrap();
    cx.run_until_parked();
    handle
        .update(cx, |_, window, cx| {
            assert_eq!(cache.read(cx).total_bytes(), bytes);
            cache.update(cx, |c, cx| c.trim_hidden(&["focus"], bytes - 1, window, cx));
            assert!(
                cache.read(cx).is_empty(),
                "never exceed the hidden byte cap"
            );
        })
        .unwrap();
}

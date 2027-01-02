use std::borrow::Cow;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use irori_core::Paths;
use irori_services::Backend;
use irori_services::art_cache::paths::{download_url, thumb_path};

use super::*;
use crate::art::art_store;
use crate::art::scheduler::ArtScheduler;

static TEST_PATHS_ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();

fn ensure_test_paths() -> &'static Path {
    TEST_PATHS_ROOT
        .get_or_init(|| {
            let dir = tempfile::tempdir().expect("create art cover test tempdir");
            Paths::init(Paths::under(dir.path()));
            dir
        })
        .path()
}

#[test]
fn download_url_rewrites_legacy_steam_cloudflare_redirect() {
    let legacy = "https://shared.cloudflare.steamstatic.com/store_item_assets/steam/apps/65790/abc/library_hero_2x.jpg?t=1";
    assert_eq!(
        download_url(legacy),
        "https://shared.steamstatic.com/store_item_assets/steam/apps/65790/abc/library_hero_2x.jpg?t=1"
    );
    let direct = "https://shared.steamstatic.com/store_item_assets/steam/apps/65790/abc/library_hero_2x.jpg?t=1";
    assert!(matches!(download_url(direct), Cow::Borrowed(u) if u == direct));
    let other = "https://cdn.example.com/art.jpg";
    assert!(matches!(download_url(other), Cow::Borrowed(u) if u == other));
}

#[test]
fn cover_required_width_scales_wide_art_for_container_height() {
    let hero_aspect = 1240.0 / 3840.0;
    let narrow = cover_required_width(236, 162, hero_aspect);
    assert_eq!(narrow, 502);
    assert_eq!(bucket(narrow), 720);

    let wide = cover_required_width(356, 171, hero_aspect);
    assert_eq!(wide, 530);
    assert_eq!(bucket(wide), 720);

    assert_eq!(cover_required_width(236, 162, 9.0 / 16.0), 288);
    assert_eq!(bucket(cover_required_width(236, 162, 9.0 / 16.0)), 320);

    assert_eq!(bucket(cover_required_width(144, 216, 9.0 / 16.0)), 480);
    assert_eq!(bucket(cover_required_width(144, 216, hero_aspect)), 720);

    assert_eq!(bucket(cover_required_width(198, 297, 9.0 / 16.0)), 720);
    assert_eq!(cover_required_width(198, 297, 1.5), 198);
    assert_eq!(bucket(cover_required_width(198, 297, 1.5)), 240);

    assert_eq!(bucket(cover_required_width(234, 109, hero_aspect)), 480);

    assert_eq!(cover_required_width(240, 160, 0.0), 240);
    assert_eq!(cover_required_width(240, 160, -1.0), 240);
    assert_eq!(cover_required_width(240, 160, f32::NAN), 240);
    assert_eq!(cover_required_width(240, 160, f32::INFINITY), 240);
    assert_eq!(cover_required_width(240, 0, hero_aspect), 240);
    assert_eq!(cover_required_width(240, 160, 0.0001), 3840);
}

#[test]
fn produce_cover_picks_height_sufficient_bucket_for_wide_hero() {
    let root = ensure_test_paths();
    let src = root.join("wide-hero-test.jpg");
    image::RgbImage::from_pixel(1920, 620, image::Rgb([40, 90, 160]))
        .save_with_format(&src, image::ImageFormat::Jpeg)
        .expect("write synthetic hero");
    let url = src.to_string_lossy().to_string();
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let scheduler = ArtScheduler::new(2);

    let j1 = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 1);
    let s1 = scheduler.clone();
    let narrow = rt
        .block_on(pipeline::resolve_cover(
            &url,
            236,
            162,
            false,
            move || async move { acquire_download(&s1, j1).await },
        ))
        .expect("produce narrow hero cover");
    assert_eq!(narrow.width, 720);
    assert!(!narrow.from_disk);
    let (w, h) = image::image_dimensions(&narrow.path).expect("read thumb dimensions");
    assert_eq!(w, 720);
    assert!(h >= 162, "expected thumb height >= 162, got {h}");

    let j2 = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 1);
    let s2 = scheduler.clone();
    let wide = rt
        .block_on(pipeline::resolve_cover(
            &url,
            356,
            171,
            false,
            move || async move { acquire_download(&s2, j2).await },
        ))
        .expect("reuse wide hero cover");
    assert_eq!(wide.width, 720);
    assert!(wide.from_disk);
    assert_eq!(wide.path, narrow.path);

    let j3 = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 1);
    let fav = rt
        .block_on(pipeline::resolve_cover(
            &url,
            144,
            216,
            false,
            move || async move { acquire_download(&scheduler, j3).await },
        ))
        .expect("reuse hero cover for favourites portrait");
    assert_eq!(fav.width, 720);
    assert!(fav.from_disk);
    assert!(h >= 216, "expected thumb height >= 216, got {h}");
}

#[gpui_kit::test]
fn get_cover_resolves_cached_disk_thumb_asynchronously_without_fade_when_aspect_hydrated(
    cx: &mut gpui_kit::TestAppContext,
) {
    ensure_test_paths();
    cx.executor().allow_parking();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend starts");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::init(backend.clone(), cx);
    });

    let url = "https://example.invalid/hydrated-wide-hero.jpg";
    let thumb = thumb_path(url, 720, false);
    std::fs::create_dir_all(thumb.parent().expect("thumb parent")).expect("mkdir");
    image::RgbImage::from_pixel(720, 232, image::Rgb([30, 60, 90]))
        .save_with_format(&thumb, image::ImageFormat::Jpeg)
        .expect("write cached thumb");

    let mut hydrated = HashMap::new();
    hydrated.insert(digest(url), 1240.0 / 3840.0);
    let first = cx.update(|cx| {
        art_store(cx).update(cx, |s, cx| {
            s.hydrate_aspects(hydrated);
            s.get_cover(url, 236, 162, false, cx)
        })
    });
    assert_eq!(
        first,
        Art::Loading,
        "first call must probe disk asynchronously without UI-thread I/O"
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    let ready = loop {
        let state =
            cx.update(|cx| art_store(cx).update(cx, |s, cx| s.get_cover(url, 236, 162, false, cx)));
        match state {
            Art::Ready(path) => break path,
            Art::Loading => {
                assert!(Instant::now() < deadline, "hydrated get_cover timed out");
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(10));
            }
            Art::Missing => panic!("expected cached thumb to resolve, got Missing"),
        }
    };
    assert_eq!(ready, thumb.into());
    let fresh =
        cx.update(|cx| art_store(cx).update(cx, |s, _| s.is_fresh_cover(url, 236, 162, false)));
    assert!(
        !fresh,
        "disk cache hit must not mark the cover fresh (no arrival fade)"
    );
    cx.update(|cx| {
        art_store(cx).update(cx, |store, _| {
            store.arrived.insert(ready.clone(), Instant::now());
            assert!(store.is_fresh_cover(url, 236, 162, false));
            store.finish_arrival(&ready);
            assert!(!store.is_fresh_cover(url, 236, 162, false));
        })
    });
    let aspect = cx.update(|cx| cached_aspect(url, cx));
    assert!(aspect.is_some_and(|a| (a - 1240.0 / 3840.0).abs() < 1e-4));
    assert_eq!(cx.update(|cx| cached_aspect("", cx)), None);
}

#[gpui_kit::test]
fn art_store_get_cover_resolves_and_resets_failures(cx: &mut gpui_kit::TestAppContext) {
    let root = ensure_test_paths();
    cx.executor().allow_parking();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend starts");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::init(backend.clone(), cx);
    });

    let src = root.join("store-hero-cover.jpg");
    image::RgbImage::from_pixel(1920, 620, image::Rgb([120, 80, 40]))
        .save_with_format(&src, image::ImageFormat::Jpeg)
        .expect("write synthetic hero");
    let url = src.to_string_lossy().to_string();

    let deadline = Instant::now() + Duration::from_secs(10);
    let ready_path = loop {
        let state = cx
            .update(|cx| art_store(cx).update(cx, |s, cx| s.get_cover(&url, 236, 162, false, cx)));
        match state {
            Art::Ready(path) => break path,
            Art::Loading => {
                assert!(Instant::now() < deadline, "get_cover timed out");
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(10));
            }
            Art::Missing => panic!("expected hero cover to resolve, got Missing"),
        }
    };
    let file_name = ready_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    assert!(
        file_name.ends_with("-720.jpg"),
        "expected -720.jpg bucket for 3.1:1 hero in 236x162 card, got {file_name}"
    );

    let wide_state =
        cx.update(|cx| art_store(cx).update(cx, |s, cx| s.get_cover(&url, 356, 171, false, cx)));
    assert_eq!(wide_state, Art::Ready(ready_path));

    let missing = root.join("does-not-exist-cover.jpg");
    let missing_url = missing.to_string_lossy().to_string();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let state = cx.update(|cx| {
            art_store(cx).update(cx, |s, cx| s.get_cover(&missing_url, 236, 162, false, cx))
        });
        match state {
            Art::Missing => break,
            Art::Loading => {
                assert!(Instant::now() < deadline, "missing get_cover timed out");
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(10));
            }
            Art::Ready(p) => panic!("unexpected Ready for missing file: {}", p.display()),
        }
    }

    cx.update(|cx| {
        art_store(cx).update(cx, |s, cx| {
            assert!(!s.cover_failed.is_empty());
            s.retry_failed(cx);
            assert!(s.cover_failed.is_empty());
            s.clear_volatile();
            assert!(s.ready.is_empty());
            assert!(s.aspects.is_empty());
        });
    });
}

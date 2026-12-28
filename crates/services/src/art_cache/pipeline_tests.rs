//! Offline unit tests for `art_cache` async disk/decode pipelines, `.ico`
//! support, `from_disk` caching flags, ambient cache hits, and notification fit.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::ambient::{
    AmbientBlur, dominant_color, read_ambient, resolve_ambient, tonal_range, write_ambient,
};
use super::encode::resize;
use super::notify::fit_for_notification;
use super::paths::{ambient_paths, bucket, forget_files, physical_thumb_path, thumb_path};
use super::pipeline::{resolve_physical, resolve_thumb};

async fn no_download_expected() -> anyhow::Result<()> {
    anyhow::bail!("unexpected network download in offline test")
}

#[tokio::test]
async fn resolve_thumb_marks_fresh_vs_cached_from_disk_and_decodes_ico() {
    crate::tests::isolate_paths();
    let dir = tempfile::tempdir().expect("temp dir");
    let ico_path = dir.path().join("game-icon.ico");
    let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([40, 140, 220, 255]));
    img.save_with_format(&ico_path, image::ImageFormat::Ico)
        .expect("write ico");

    let url = ico_path.to_string_lossy().into_owned();
    let width = bucket(160);
    let first = resolve_thumb(&url, width, true, no_download_expected)
        .await
        .expect("first resolve decodes .ico");
    assert!(
        !first.from_disk,
        "freshly decoded thumb must have from_disk = false"
    );
    assert!(first.path.is_file());

    let second = resolve_thumb(&url, width, true, no_download_expected)
        .await
        .expect("second resolve hits disk cache");
    assert!(second.from_disk, "cached thumb must have from_disk = true");
    assert_eq!(second.path, first.path);

    // Forgetting deletes cached thumbnail files cleanly.
    forget_files(std::slice::from_ref(&url));
    assert!(!thumb_path(&url, width, true).exists());
}

#[tokio::test]
async fn resolve_ambient_uses_disk_cache_before_decode() {
    crate::tests::isolate_paths();
    let dir = tempfile::tempdir().expect("temp dir");
    let src = dir.path().join("hero-ambient.jpg");
    image::RgbImage::from_pixel(640, 360, image::Rgb([210, 70, 35]))
        .save_with_format(&src, image::ImageFormat::Jpeg)
        .expect("write jpeg");

    let url = src.to_string_lossy().into_owned();
    let first = resolve_ambient(&url, AmbientBlur::Standard, no_download_expected)
        .await
        .expect("produce ambient");
    assert!(first.backdrop.is_file());

    // Remove the source file: a second call must succeed from the disk ambient cache alone.
    std::fs::remove_file(&src).expect("remove source");
    let calls = AtomicUsize::new(0);
    let second = resolve_ambient(&url, AmbientBlur::Standard, || {
        calls.fetch_add(1, Ordering::SeqCst);
        async { anyhow::Result::<()>::Err(anyhow::anyhow!("should not download")) }
    })
    .await
    .expect("read cached ambient");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(second, first);

    let (img_p, rgb_p) = ambient_paths(&url, AmbientBlur::Standard);
    assert_eq!(read_ambient(&img_p, &rgb_p), Some(first));
}

#[tokio::test]
async fn resolve_physical_returns_from_disk_true_on_cache_hit() {
    crate::tests::isolate_paths();
    let dir = tempfile::tempdir().expect("temp dir");
    let src = dir.path().join("cartridge.png");
    let mut img = image::RgbaImage::from_pixel(200, 200, image::Rgba([0, 0, 0, 0]));
    for y in 40..160 {
        for x in 40..160 {
            img.put_pixel(x, y, image::Rgba([180, 50, 50, 255]));
        }
    }
    img.save_with_format(&src, image::ImageFormat::Png)
        .expect("write png");

    let url = src.to_string_lossy().into_owned();
    let width = bucket(240);
    let first = resolve_physical(&url, width, no_download_expected)
        .await
        .expect("produce physical cutout");
    assert!(!first.from_disk);
    assert_eq!(first.path, physical_thumb_path(&url, width));

    std::fs::remove_file(&src).expect("remove source");
    let second = resolve_physical(&url, width, no_download_expected)
        .await
        .expect("cached physical cutout");
    assert!(second.from_disk);
    assert_eq!(second.path, first.path);
}

#[test]
fn notification_art_is_fitted_once_in_a_square() {
    let dir = tempfile::tempdir().expect("temp dir");
    let thumb = dir.path().join("0123456789abcdef01234567-160.jpg");
    image::RgbImage::from_pixel(160, 240, image::Rgb([200, 80, 40]))
        .save(&thumb)
        .expect("write thumb");

    let fitted = fit_for_notification(&thumb, 96).expect("fitted");
    assert_eq!(
        fitted.file_name().and_then(|n| n.to_str()),
        Some("0123456789abcdef01234567-160-notify96.png")
    );
    let img = image::open(&fitted).expect("decode").to_rgba8();
    assert_eq!(img.dimensions(), (96, 96));
    assert_eq!(img.get_pixel(0, 48)[3], 0);
    assert_eq!(img.get_pixel(48, 48)[3], 255);
    assert_eq!(img.get_pixel(17, 48)[3], 255);
    assert_eq!(img.get_pixel(15, 48)[3], 0);

    std::fs::remove_file(&thumb).expect("remove thumb");
    assert_eq!(fit_for_notification(&thumb, 96).ok(), Some(fitted));
}

#[test]
fn dominant_color_and_tonal_range_and_write_ambient_work_offline() {
    let img = image::RgbImage::from_fn(8, 8, |x, y| match (x, y) {
        (0, 0) => image::Rgb([250, 250, 240]),
        (7, 7) => image::Rgb([5, 10, 0]),
        _ => image::Rgb([220, 90, 40]),
    });
    let dom = dominant_color(&img);
    assert!(dom[0] > dom[1] && dom[0] > dom[2]);
    let (dark, light) = tonal_range(&img);
    assert_eq!(dark, [5, 10, 0]);
    assert_eq!(light, [250, 250, 240]);

    let dir = tempfile::tempdir().expect("temp dir");
    let src = dir.path().join("src.png");
    let out_img = dir.path().join("amb.jpg");
    let out_rgb = dir.path().join("amb.rgb");
    img.save(&src).expect("save src");
    let amb = write_ambient(&src, AmbientBlur::Soft, &out_img, &out_rgb).expect("write ambient");
    assert_eq!(read_ambient(&out_img, &out_rgb), Some(amb));

    let resized = dir.path().join("r.jpg");
    resize(&src, 160, false, &resized).expect("resize");
    assert!(resized.is_file());
}

#[test]
fn original_downloads_share_only_the_same_source() {
    let lock = super::pipeline::inflight_lock("same");
    let guard = lock.try_lock().unwrap();
    assert!(super::pipeline::inflight_lock("same").try_lock().is_err());
    assert!(
        super::pipeline::inflight_lock("different")
            .try_lock()
            .is_ok()
    );
    drop(guard);
    assert!(super::pipeline::inflight_lock("same").try_lock().is_ok());
}

#[test]
fn ambient_sharp_preserves_high_res_detail_without_blur() {
    let dir = tempfile::tempdir().expect("temp dir");
    let src = dir.path().join("sharp_src.png");
    let sharp_img = dir.path().join("sharp.jpg");
    let sharp_rgb = dir.path().join("sharp.rgb");
    let std_img = dir.path().join("std.jpg");
    let std_rgb = dir.path().join("std.rgb");

    let img = image::RgbImage::from_fn(1200, 675, |x, _| {
        if x < 600 {
            image::Rgb([20, 30, 40])
        } else {
            image::Rgb([230, 235, 240])
        }
    });
    img.save(&src).expect("save src");

    assert_eq!(AmbientBlur::Sharp.sigma(), 0.0);
    assert_eq!(AmbientBlur::Sharp.cache_suffix(), "ambient11-sharp");
    assert_ne!(
        AmbientBlur::Sharp.cache_suffix(),
        AmbientBlur::Standard.cache_suffix()
    );

    let sharp = write_ambient(&src, AmbientBlur::Sharp, &sharp_img, &sharp_rgb).expect("sharp");
    let std = write_ambient(&src, AmbientBlur::Standard, &std_img, &std_rgb).expect("standard");
    assert_eq!(read_ambient(&sharp_img, &sharp_rgb), Some(sharp.clone()));
    assert!(sharp.lightest[0] > 200 && sharp.darkest[0] < 40);

    let sharp_dims = image::image_dimensions(&sharp_img).expect("sharp dims");
    let std_dims = image::image_dimensions(&std_img).expect("std dims");
    assert_eq!(sharp_dims.0, 1200);
    assert_eq!(std_dims.0, super::ambient::AMBIENT_WIDTH);
    assert_ne!(sharp.backdrop, std.backdrop);
}

#[tokio::test]
async fn resolve_ambient_reuses_cached_thumb_for_blurred_presets_without_downloading_orig() {
    crate::tests::isolate_paths();
    let url = "https://example.invalid/ambient-reuse-cached-thumb.jpg";
    forget_files(&[url.to_string()]);

    // Seed only a cached 720 px RGB8 JPEG thumbnail (no `orig/` file on disk).
    let cached_720 = thumb_path(url, 720, false);
    std::fs::create_dir_all(cached_720.parent().expect("thumbs dir")).expect("mkdir");
    image::RgbImage::from_pixel(720, 405, image::Rgb([195, 75, 45]))
        .save_with_format(&cached_720, image::ImageFormat::Jpeg)
        .expect("write cached 720 thumb");

    let std_amb = resolve_ambient(url, AmbientBlur::Standard, no_download_expected)
        .await
        .expect("Standard ambient must reuse cached 720 thumb without downloading orig");
    assert!(std_amb.backdrop.is_file());
    assert_eq!(
        image::image_dimensions(&std_amb.backdrop)
            .expect("std dims")
            .0,
        super::ambient::AMBIENT_WIDTH
    );

    let soft_amb = resolve_ambient(url, AmbientBlur::Soft, no_download_expected)
        .await
        .expect("Soft ambient must reuse cached 720 thumb without downloading orig");
    assert!(soft_amb.backdrop.is_file());

    // Sharp (1280 px unblurred) must still fall back to original (fails offline here).
    assert!(
        resolve_ambient(url, AmbientBlur::Sharp, no_download_expected)
            .await
            .is_err()
    );
    forget_files(&[url.to_string()]);
}

#[tokio::test]
async fn fetch_art_bytes_rejects_oversized_response() {
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let (r, mut w) = stream.split();
            let mut reader = BufReader::new(r);
            let mut req_line = String::new();
            let _ = reader.read_line(&mut req_line).await;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).await.unwrap_or(0) == 0 || h == "\r\n" || h == "\n" {
                    break;
                }
            }
            let body = vec![0xABu8; 64];
            if req_line.contains("/chunked") {
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n",
                    body.len()
                );
                let _ = w.write_all(resp.as_bytes()).await;
                let _ = w.write_all(&body).await;
                let _ = w.write_all(b"\r\n0\r\n\r\n").await;
            } else {
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = w.write_all(resp.as_bytes()).await;
                let _ = w.write_all(&body).await;
            }
            let _ = w.flush().await;
        }
    });

    let err_cl = super::pipeline::fetch_art_bytes(&format!("http://{addr}/cl"), 16)
        .await
        .expect_err("Content-Length > cap must be rejected");
    assert!(format!("{err_cl:#}").contains("exceeds 16 B"));

    let err_chunked = super::pipeline::fetch_art_bytes(&format!("http://{addr}/chunked"), 16)
        .await
        .expect_err("streamed body > cap must be rejected");
    assert!(format!("{err_chunked:#}").contains("exceeds 16 B"));
    server.await.expect("server join");
}

#[test]
fn jpeg_quality_preserves_original_constants_and_skips_redundant_ambient_resize() {
    let dir = tempfile::tempdir().expect("temp dir");
    let textured = image::RgbImage::from_fn(640, 480, |x, y| {
        let r = ((x.wrapping_mul(7) ^ y.wrapping_mul(13)) & 0xFF) as u8;
        let g = ((x.wrapping_mul(3).wrapping_add(y.wrapping_mul(5))) & 0xFF) as u8;
        let b = ((x.wrapping_mul(11).wrapping_add(y.wrapping_mul(17))) & 0xFF) as u8;
        image::Rgb([r, g, b])
    });
    let src = dir.path().join("textured.png");
    textured.save(&src).expect("save textured png");

    // Thumbnail at 320px matches quality 90 encoding of the resized buffer.
    let thumb_out = dir.path().join("thumb-320.jpg");
    resize(&src, 320, false, &thumb_out).expect("resize thumb");
    let expected_resized = image::DynamicImage::ImageRgb8(textured)
        .resize(320, 640, image::imageops::FilterType::Triangle)
        .into_rgb8();
    let mut expected_q90 = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut expected_q90, 90)
        .encode_image(&expected_resized)
        .expect("encode q90");
    let thumb_bytes = std::fs::read(&thumb_out).expect("read thumb");
    assert_eq!(
        thumb_bytes, expected_q90,
        "resized thumb must preserve Q=90 JPEG encoding"
    );

    // Pre-sized 480x270 input hits the zero-resize path in `write_ambient` with Q=80/Q=88.
    let fit_src = dir.path().join("fit-480.png");
    let fit_img = image::RgbImage::from_fn(480, 270, |x, y| {
        let r = ((x.wrapping_mul(5) ^ y.wrapping_mul(11)) & 0xFF) as u8;
        let g = ((x.wrapping_mul(9).wrapping_add(y.wrapping_mul(3))) & 0xFF) as u8;
        let b = ((x.wrapping_mul(13).wrapping_add(y.wrapping_mul(7))) & 0xFF) as u8;
        image::Rgb([r, g, b])
    });
    fit_img.save(&fit_src).expect("save fit png");

    let std_img = dir.path().join("amb-std.jpg");
    let std_rgb = dir.path().join("amb-std.rgb");
    let soft_img = dir.path().join("amb-soft.jpg");
    let soft_rgb = dir.path().join("amb-soft.rgb");
    let sharp_img = dir.path().join("amb-sharp.jpg");
    let sharp_rgb = dir.path().join("amb-sharp.rgb");

    let amb_std = write_ambient(&fit_src, AmbientBlur::Standard, &std_img, &std_rgb).expect("std");
    let amb_soft = write_ambient(&fit_src, AmbientBlur::Soft, &soft_img, &soft_rgb).expect("soft");
    let amb_sharp =
        write_ambient(&fit_src, AmbientBlur::Sharp, &sharp_img, &sharp_rgb).expect("sharp");
    assert_eq!(image::image_dimensions(&std_img).expect("dims"), (480, 270));
    assert_eq!(
        image::image_dimensions(&soft_img).expect("dims"),
        (480, 270)
    );
    assert_eq!(
        image::image_dimensions(&sharp_img).expect("dims"),
        (480, 270)
    );
    assert_eq!(read_ambient(&std_img, &std_rgb), Some(amb_std));
    assert_eq!(read_ambient(&soft_img, &soft_rgb), Some(amb_soft));
    assert_eq!(read_ambient(&sharp_img, &sharp_rgb), Some(amb_sharp));

    // Blurred presets preserve Q=80; Sharp preserves Q=88.
    let blurred_std = image::imageops::fast_blur(&fit_img, AmbientBlur::Standard.sigma());
    let mut expected_amb_q80 = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut expected_amb_q80, 80)
        .encode_image(&blurred_std)
        .expect("encode ambient q80");
    assert_eq!(
        std::fs::read(&std_img).expect("read std"),
        expected_amb_q80,
        "Standard ambient must preserve Q=80 JPEG encoding"
    );
    let mut expected_sharp_q88 = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut expected_sharp_q88, 88)
        .encode_image(&fit_img)
        .expect("encode sharp q88");
    assert_eq!(
        std::fs::read(&sharp_img).expect("read sharp"),
        expected_sharp_q88,
        "Sharp ambient must preserve Q=88 JPEG encoding"
    );
    assert_eq!(AmbientBlur::Standard.jpeg_quality(), 80);
    assert_eq!(AmbientBlur::Soft.jpeg_quality(), 80);
    assert_eq!(AmbientBlur::Sharp.jpeg_quality(), 88);
}

#[tokio::test]
async fn resolve_thumb_passthroughs_smaller_bigger_thumb_without_reencode() {
    crate::tests::isolate_paths();
    let url = "https://example.invalid/passthrough-bigger-thumb.jpg";
    forget_files(&[url.to_string()]);

    // Seed a 300x200 JPEG at the 480px bucket (as if previously passthrough-linked from orig).
    let bigger = thumb_path(url, 480, false);
    std::fs::create_dir_all(bigger.parent().expect("thumbs dir")).expect("mkdir");
    let img = image::RgbImage::from_fn(300, 200, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8])
    });
    img.save_with_format(&bigger, image::ImageFormat::Jpeg)
        .expect("write bigger thumb");
    let orig_bytes = std::fs::read(&bigger).expect("read bigger bytes");

    let resolved = resolve_thumb(url, 320, false, no_download_expected)
        .await
        .expect("resolve 320 from 300px 480.jpg");
    assert!(!resolved.from_disk);
    assert_eq!(resolved.path, thumb_path(url, 320, false));
    assert_eq!(
        std::fs::read(&resolved.path).expect("read resolved"),
        orig_bytes,
        "300px source in 480.jpg must passthrough to 320.jpg without re-encoding"
    );
    forget_files(&[url.to_string()]);
}

#[tokio::test]
async fn launch_while_waiting_for_download_defers_without_opening_a_connection() {
    use super::pipeline::{PREFETCH, resolve_cover};
    use irori_core::{
        GameId, Runner,
        activity::{Deferred, Origin, Publisher},
    };
    crate::tests::isolate_paths();
    let (publisher, activity) = Publisher::new(false);
    let budget = activity.speculate().unwrap();
    let acquire = || async {
        Ok(publisher
            .begin(&GameId::new(Runner::Steam, "9"), Origin::Launch, None)
            .unwrap())
    };
    let error = PREFETCH
        .scope(
            budget,
            resolve_cover("https://local.invalid/unused.jpg", 160, 240, false, acquire),
        )
        .await
        .unwrap_err();
    assert!(error.is::<Deferred>(), "{error:?}");
    assert!(!activity.busy());
}

#[tokio::test]
async fn stale_probe_can_be_promoted_and_reused_without_poisoning_the_cache() {
    use super::pipeline::PREFETCH;
    use irori_core::{
        GameId, Runner,
        activity::{Deferred, Origin, Publisher},
    };
    crate::tests::isolate_paths();
    let (publisher, activity) = Publisher::new(false);
    let budget = activity.speculate().unwrap();
    let _session = publisher
        .begin(&GameId::new(Runner::Steam, "9"), Origin::Launch, None)
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("test.png");
    image::RgbImage::new(320, 160).save(&src).unwrap();
    let url = src.to_string_lossy();
    let fetch = || resolve_thumb(&url, 160, false, no_download_expected);
    assert!(
        PREFETCH
            .scope(budget.clone(), fetch())
            .await
            .unwrap_err()
            .is::<Deferred>()
    );
    assert!(!thumb_path(&url, 160, false).exists());
    budget.promote();
    assert!(!PREFETCH.scope(budget, fetch()).await.unwrap().from_disk);
    assert!(fetch().await.unwrap().from_disk);
}

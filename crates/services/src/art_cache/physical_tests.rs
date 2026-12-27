use super::*;
use image::{ImageEncoder as _, Rgba};

fn encode_png(rgba: &RgbaImage) -> Vec<u8> {
    let mut buf = Vec::new();
    image::codecs::png::PngEncoder::new(&mut buf)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    buf
}

fn encode_jpeg(rgb: &image::RgbImage) -> Vec<u8> {
    let mut buf = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 85)
        .encode_image(rgb)
        .unwrap();
    buf
}

#[test]
fn rejects_opaque_png_blank_png_and_jpeg() {
    let opaque = RgbaImage::from_pixel(32, 32, Rgba([255, 255, 255, 255]));
    let err = validate_and_trim_cutout(&encode_png(&opaque), 128, 128).unwrap_err();
    assert!(format!("{err:#}").contains("opaque"), "{err:#}");

    let blank = RgbaImage::from_pixel(32, 32, Rgba([0, 0, 0, 0]));
    let err = validate_and_trim_cutout(&encode_png(&blank), 128, 128).unwrap_err();
    assert!(format!("{err:#}").contains("no visible"), "{err:#}");

    let jpg = image::RgbImage::from_pixel(32, 32, image::Rgb([100, 120, 140]));
    let err = validate_and_trim_cutout(&encode_jpeg(&jpg), 128, 128).unwrap_err();
    assert!(format!("{err:#}").contains("PNG or WebP"), "{err:#}");
}

#[test]
fn trims_transparent_margins_and_preserves_aspect_when_resizing() {
    let mut canvas = RgbaImage::from_pixel(200, 200, Rgba([0, 0, 0, 0]));
    for y in 75..125 {
        for x in 50..150 {
            canvas.put_pixel(x, y, Rgba([210, 40, 40, 255]));
        }
    }
    let png = encode_png(&canvas);
    let trimmed = validate_and_trim_cutout(&png, 256, 256).unwrap();
    assert_eq!(trimmed.dimensions(), (100, 50));

    let scaled = validate_and_trim_cutout(&png, 50, 50).unwrap();
    assert_eq!(scaled.dimensions(), (50, 25));
}

#[tokio::test]
async fn manual_validator_checks_local_files_and_rejects_http_urls() {
    let tmp = tempfile::tempdir().unwrap();
    let good = tmp.path().join("cart.png");
    let mut canvas = RgbaImage::from_pixel(40, 40, Rgba([0, 0, 0, 0]));
    for y in 8..32 {
        for x in 8..32 {
            canvas.put_pixel(x, y, Rgba([80, 160, 240, 255]));
        }
    }
    std::fs::write(&good, encode_png(&canvas)).unwrap();
    validate_manual_physical_source(good.to_str().unwrap())
        .await
        .unwrap();

    let bad = tmp.path().join("opaque.png");
    let opaque = RgbaImage::from_pixel(40, 40, Rgba([200, 200, 200, 255]));
    std::fs::write(&bad, encode_png(&opaque)).unwrap();
    assert!(
        validate_manual_physical_source(bad.to_str().unwrap())
            .await
            .is_err()
    );

    assert!(
        validate_manual_physical_source("http://example.org/cart.png")
            .await
            .is_err()
    );
}

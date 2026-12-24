//! Localized helpers, cached hue-saturation wheel texture, and re-exports for
//! [`irori_ui_kit::components::color_wheel`].

use std::sync::{Arc, OnceLock};

use gpui_kit::{RenderImage, SharedString};

use crate::i18n::t;

pub use irori_ui_kit::components::color_wheel::{
    ColorSwatchTrigger, ColorWheel, ColorWheelLabels, ColorWheelPick, ColorWheelReset,
    ColorWheelSwatch, ColorWheelTarget, WHEEL_TEX_SIZE, hex6_to_hsv, hs_to_wheel_offset,
    hsla_to_hex6, hsv_to_hex6, hsv_to_rgb, rgb_to_hsv, wcag_contrast_ratio, wheel_point_to_hs,
};

/// Build and cache the `256x256` BGRA Hue/Saturation wheel texture once per process.
pub fn wheel_image() -> Arc<RenderImage> {
    static WHEEL: OnceLock<Arc<RenderImage>> = OnceLock::new();
    Arc::clone(WHEEL.get_or_init(build_wheel_image))
}

fn build_wheel_image() -> Arc<RenderImage> {
    let mut buffer = image::RgbaImage::new(WHEEL_TEX_SIZE, WHEEL_TEX_SIZE);
    let half = WHEEL_TEX_SIZE as f32 * 0.5;
    let radius = half - 1.0;
    for (x, y, pixel) in buffer.enumerate_pixels_mut() {
        let dx = (x as f32 + 0.5) - half;
        let dy = (y as f32 + 0.5) - half;
        let (hue, sat) = wheel_point_to_hs(dx, dy, radius);
        let (r, g, b) = hsv_to_rgb(hue, sat, 1.0);
        *pixel = image::Rgba([b, g, r, 255]);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

/// Standard localized labels from the `ui.color_wheel.*` catalog.
pub fn standard_color_wheel_labels(title: SharedString, reset: SharedString) -> ColorWheelLabels {
    ColorWheelLabels {
        title,
        brightness: t("ui.color_wheel.brightness"),
        quick_swatches: t("ui.color_wheel.quick_swatches"),
        reset,
        hex_input: t("ui.color_wheel.hex_input"),
        low_contrast_template: t("ui.color_wheel.low_contrast_short"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_image_has_expected_dimensions() {
        let img = build_wheel_image();
        assert_eq!(img.frame_count(), 1);
        let size = img.size(0);
        assert_eq!(size.width.0, WHEEL_TEX_SIZE as i32);
        assert_eq!(size.height.0, WHEEL_TEX_SIZE as i32);
    }
}

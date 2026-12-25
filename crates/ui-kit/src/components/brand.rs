//! Irori's mark and wordmark, as the dock, taskbar, sidebar and tray show them.

use std::sync::{Arc, Mutex};

use gpui_kit::component::Icon;
use gpui_kit::{
    App, Hsla, Image, ImageFormat, IntoElement, Rems, RenderOnce, Rgba, Styled as _, Window, img,
};

/// Bundled monochrome ProtonDB atom SVG mark (`currentColor`).
pub const PROTONDB_SVG: &[u8] = include_bytes!("../../../../assets/brand/protondb.svg");
/// Bundled Irori app mark SVG (`icons/brand/mark.svg`).
pub const MARK_SVG: &str = include_str!("../../../../assets/brand/irori-mark.svg");
/// Bundled Irori wordmark SVG (`icons/brand/wordmark.svg`).
pub const WORDMARK_SVG: &str = include_str!("../../../../assets/brand/irori-wordmark.svg");

/// Monochrome ProtonDB atom [`Icon`] inheriting `currentColor`.
pub fn protondb_icon() -> Icon {
    Icon::empty().path("icons/brand/protondb.svg")
}

const WORDMARK_ASPECT: f32 = 488.0 / 221.0;

fn mark_svg() -> String {
    MARK_SVG.replacen("<svg ", r#"<svg width="128" height="128" "#, 1)
}

fn wordmark_svg(hex: &str) -> String {
    WORDMARK_SVG
        .replacen("<svg ", r#"<svg width="176" height="80" "#, 1)
        .replace("currentColor", hex)
}

fn hsla_to_rgb(color: Hsla) -> (u8, u8, u8) {
    let rgba: Rgba = color.into();
    let to_u8 = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    (to_u8(rgba.r), to_u8(rgba.g), to_u8(rgba.b))
}

static MARK_CACHE: Mutex<Option<Arc<Image>>> = Mutex::new(None);
static WORDMARK_CACHE: Mutex<Option<(u32, Arc<Image>)>> = Mutex::new(None);

fn mark_image(cx: &App) -> Arc<Image> {
    let mut cache = MARK_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(img) = cache.as_ref() {
        return img.clone();
    }
    let bytes = cx
        .asset_source()
        .load("icons/brand/mark.svg")
        .ok()
        .flatten()
        .map(|raw| match std::str::from_utf8(raw.as_ref()) {
            Ok(svg) if !svg.contains("width=") => svg
                .replacen("<svg ", r#"<svg width="128" height="128" "#, 1)
                .into_bytes(),
            _ => raw.into_owned(),
        })
        .unwrap_or_else(|| mark_svg().into_bytes());
    let image = Arc::new(Image::from_bytes(ImageFormat::Svg, bytes));
    *cache = Some(image.clone());
    image
}

fn wordmark_image(color: Hsla, window: &mut Window, cx: &mut App) -> Arc<Image> {
    let (r, g, b) = hsla_to_rgb(color);
    let key = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    let (image, replaced) = {
        let mut cache = WORDMARK_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((cached_key, img)) = cache.as_ref()
            && *cached_key == key
        {
            return img.clone();
        }
        let hex = format!("#{r:02x}{g:02x}{b:02x}");
        let bytes = cx
            .asset_source()
            .load("icons/brand/wordmark.svg")
            .ok()
            .flatten()
            .map(|raw| match std::str::from_utf8(raw.as_ref()) {
                Ok(svg) => svg
                    .replacen("<svg ", r#"<svg width="176" height="80" "#, 1)
                    .replace("currentColor", &hex)
                    .into_bytes(),
                Err(_) => raw.into_owned(),
            })
            .unwrap_or_else(|| wordmark_svg(&hex).into_bytes());
        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, bytes));
        let replaced = cache.replace((key, image.clone())).map(|(_, old)| old);
        (image, replaced)
    };
    if let Some(old) = replaced {
        if let Some(rendered) = old.clone().get_render_image(window, cx) {
            cx.drop_image(rendered, Some(window));
        }
        old.remove_asset(cx);
    }
    image
}

/// Remove any cached brand mark and tinted wordmark from GPUI's global asset table.
pub fn clear_wordmark_cache(cx: &mut App) {
    let old = WORDMARK_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
        .map(|(_, img)| img);
    if let Some(img) = old {
        img.remove_asset(cx);
    }
    let old_mark = MARK_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    if let Some(mark) = old_mark {
        mark.remove_asset(cx);
    }
}

/// The app icon: the RPG bonfire and sword mark.
#[derive(IntoElement)]
pub struct BrandMark {
    size: Rems,
}

impl BrandMark {
    pub fn new(size: Rems) -> Self {
        Self { size }
    }
}

impl RenderOnce for BrandMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        img(mark_image(cx)).size(self.size).flex_shrink_0()
    }
}

/// The `irori` wordmark tinted to the current chrome text colour.
#[derive(IntoElement)]
pub struct BrandWordmark {
    height: Rems,
    color: Hsla,
}

impl BrandWordmark {
    pub fn new(height: Rems, color: Hsla) -> Self {
        Self { height, color }
    }
}

impl RenderOnce for BrandWordmark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        img(wordmark_image(self.color, window, cx))
            .h(self.height)
            .w(self.height * WORDMARK_ASPECT)
            .flex_shrink_0()
    }
}

#[cfg(test)]
#[path = "brand_tests.rs"]
mod tests;

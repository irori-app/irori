//! Irori's mark and wordmark, as the dock, taskbar, sidebar and tray show them.

use std::sync::{Arc, Mutex};

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, StyledExt as _, h_flex};
use gpui_kit::{
    App, ClickEvent, ElementId, Hsla, Image, ImageFormat, InteractiveElement as _, IntoElement,
    ParentElement as _, Rems, RenderOnce, Rgba, SharedString, Styled as _, Window, div, img, rems,
};

use super::pill::CAPSULE_RADIUS;
use crate::surface::hairline_strong;

/// Bundled monochrome ProtonDB atom SVG mark (`currentColor`).
pub const PROTONDB_SVG: &[u8] = include_bytes!("../../../../assets/brand/protondb.svg");
/// Bundled 4-color Google `G` brand mark SVG (`icons/brand/google.svg`).
pub const GOOGLE_SVG: &[u8] = include_bytes!("../../../../assets/brand/google.svg");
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
static GOOGLE_CACHE: Mutex<Option<Arc<Image>>> = Mutex::new(None);

fn google_image(cx: &App) -> Arc<Image> {
    let mut cache = GOOGLE_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(img) = cache.as_ref() {
        return img.clone();
    }
    let bytes = cx
        .asset_source()
        .load("icons/brand/google.svg")
        .ok()
        .flatten()
        .map(|raw| raw.into_owned())
        .unwrap_or_else(|| GOOGLE_SVG.to_vec());
    let image = Arc::new(Image::from_bytes(ImageFormat::Svg, bytes));
    *cache = Some(image.clone());
    image
}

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
    let old_google = GOOGLE_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    if let Some(google) = old_google {
        google.remove_asset(cx);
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

/// The 4-color Google `G` brand glyph (`assets/brand/google.svg`).
#[derive(IntoElement)]
pub struct GoogleMark {
    size: Rems,
}

impl GoogleMark {
    pub fn new(size: Rems) -> Self {
        Self { size }
    }
}

impl RenderOnce for GoogleMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        img(google_image(cx)).size(self.size).flex_shrink_0()
    }
}

/// High-contrast `Continue with Google` capsule CTA shared by Settings and Onboarding.
pub fn google_sign_in_button(
    id: impl Into<ElementId>,
    debug_id: &'static str,
    label: SharedString,
    disabled: bool,
    loading: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Button {
    let t = cx.theme();
    let variant = if t.mode.is_dark() {
        ButtonCustomVariant::new(cx)
            .color(t.secondary_hover)
            .foreground(t.foreground)
            .hover(t.secondary_active)
            .active(t.secondary)
    } else {
        ButtonCustomVariant::new(cx)
            .color(t.background)
            .foreground(t.foreground)
            .hover(t.secondary_hover)
            .active(t.secondary_active)
    };
    Button::new(id)
        .debug_selector(move || debug_id.into())
        .custom(variant)
        .rounded(CAPSULE_RADIUS)
        .border_1()
        .border_color(hairline_strong(cx))
        .min_h(rems(2.25))
        .px_4()
        .disabled(disabled || loading)
        .loading(loading)
        .on_click(on_click)
        .child(
            h_flex()
                .items_center()
                .justify_center()
                .gap_2()
                .child(GoogleMark::new(rems(1.05)))
                .child(div().text_sm().font_semibold().child(label)),
        )
}

#[cfg(test)]
#[path = "brand_tests.rs"]
mod tests;

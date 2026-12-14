//! Cached full-color project logos for Linux Frame Generation methods
//! (LSFG-VK, MAKO, AFMF, and NVIDIA Smooth Motion).
//!
//! Each SVG carries explicit `width` and `height` so GPUI rasterizes crisp
//! icons without GPU downscale aliasing.

use std::sync::{Arc, OnceLock};

use gpui_kit::{App, Image, ImageFormat, IntoElement, Styled as _, Window, img};

/// LSFG-VK golden pixel-art rubber duck logo.
const SVG_LSFG: &[u8] =
    br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 32 32">
  <rect x="1" y="1" width="30" height="30" rx="7" fill="#18181B"/>
  <path d="M11 8h7v2h2v3h-2v2h4v2h2v5h-2v2H9v-2H7v-5h2v-2h3v-2h-2v-3h1V8z" fill="#FACC15"/>
  <rect x="13" y="9" width="4" height="2" fill="#FEF08A"/>
  <rect x="9" y="17" width="4" height="4" fill="#EAB308"/>
  <rect x="11" y="21" width="11" height="2" fill="#CA8A04"/>
  <rect x="20" y="11" width="5" height="3" rx="1" fill="#F97316"/>
  <rect x="22" y="12" width="3" height="2" fill="#EA580C"/>
  <rect x="16" y="10" width="2" height="2" fill="#09090B"/>
  <rect x="16" y="10" width="1" height="1" fill="#FFFFFF"/>
</svg>"##;

/// MAKO Renderer blue/cyan sleek shark emblem.
const SVG_MAKO: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 32 32">
  <rect x="1" y="1" width="30" height="30" rx="7" fill="#0B1324"/>
  <path d="M4 20c3-4 7-7 12-8l3-6c1.5 2.4 2 4.8 1.6 6.8 3.2.8 5.9 2.3 7.4 4.2-2.2 2.2-5.4 3.8-9.2 4.3L16 25l-1.3-3.1c-3.8-.1-7.4-.7-10.7-1.9z" fill="#0EA5E9"/>
  <path d="M16 12l3-6c1.1 1.8 1.7 3.7 1.7 5.5-1.5-.3-3.1-.1-4.7.5z" fill="#38BDF8"/>
  <path d="M7 19.6c3.8.5 8.1.3 12.2-.8 2.6-.7 5-1.8 6.8-3.1-1.9 2.1-4.9 3.7-8.6 4.4-3.7.7-7.4.4-10.4-.5z" fill="#E0F2FE"/>
  <circle cx="22.8" cy="15.8" r="1.1" fill="#09090B"/>
  <circle cx="23.1" cy="15.5" r="0.35" fill="#FFFFFF"/>
</svg>"##;

/// AFMF (afmf-linux) crimson double-chevron emblem matching Goverlay.
const SVG_AFMF: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 32 32">
  <rect x="1" y="1" width="30" height="30" rx="7" fill="#1F0B10"/>
  <rect x="2" y="2" width="28" height="28" rx="6" fill="none" stroke="#EF4444" stroke-width="1.6"/>
  <path d="M8.5 9.5L15 16l-6.5 6.5" fill="none" stroke="#EF4444" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M16.5 9.5L23 16l-6.5 6.5" fill="none" stroke="#FFFFFF" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;

/// NVIDIA Smooth Motion iconic green eye/spiral emblem.
const SVG_NVIDIA: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 32 32">
  <rect x="1" y="1" width="30" height="30" rx="7" fill="#76B900"/>
  <path d="M5.5 16c2.6-4.4 6.7-7 11.4-7 4.4 0 8 2.2 9.8 5.6-1.9 3.9-5.8 6.4-10.4 6.4-3.6 0-6.8-1.6-8.7-4.2 1.8-2.3 4.6-3.7 7.8-3.7 2.8 0 5.1 1.3 6.3 3.2-1.1 1.7-3.1 2.7-5.5 2.7-2.2 0-4-1.1-4.8-2.6 1-.9 2.4-1.4 3.9-1.4 1.4 0 2.5.6 3.1 1.5" fill="none" stroke="#FFFFFF" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="15.5" cy="16" r="1.4" fill="#FFFFFF"/>
</svg>"##;

fn cached(slot: &'static OnceLock<Arc<Image>>, svg: &'static [u8]) -> Arc<Image> {
    slot.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Svg, svg.to_vec())))
        .clone()
}

static LSFG_IMG: OnceLock<Arc<Image>> = OnceLock::new();
static MAKO_IMG: OnceLock<Arc<Image>> = OnceLock::new();
static AFMF_IMG: OnceLock<Arc<Image>> = OnceLock::new();
static NVIDIA_IMG: OnceLock<Arc<Image>> = OnceLock::new();

pub(super) fn lsfg_logo() -> Arc<Image> {
    cached(&LSFG_IMG, SVG_LSFG)
}

pub(super) fn mako_logo() -> Arc<Image> {
    cached(&MAKO_IMG, SVG_MAKO)
}

pub(super) fn afmf_logo() -> Arc<Image> {
    cached(&AFMF_IMG, SVG_AFMF)
}

pub(super) fn nvidia_logo() -> Arc<Image> {
    cached(&NVIDIA_IMG, SVG_NVIDIA)
}

/// Drop decoded frame-generation SVG logos from GPUI's global asset cache and
/// window sprite atlas when leaving Settings so small static assets do not pin
/// a polychrome GPU atlas page while inactive.
pub(crate) fn drop_cached_logos(window: &mut Window, cx: &mut App) {
    for slot in [&LSFG_IMG, &MAKO_IMG, &AFMF_IMG, &NVIDIA_IMG] {
        if let Some(image) = slot.get() {
            irori_ui::art::drop_image_asset(Arc::clone(image), Some(window), cx);
        }
    }
}

pub(super) fn logo_img_sized(image: Arc<Image>, size: gpui_kit::Rems) -> impl IntoElement {
    img(image).size(size).flex_shrink_0()
}

//! GPU-composited game logo with optional transparent cartridge or disc art
//! tucked behind the logo's right edge (~20% overlap) and optional adaptive
//! contrast scrim/halo backing.

use crate::art::{LogoTone, LruImageCache};
use gpui_kit::{AnyElement, Entity, Img};
use irori_ui_kit::components::logo_backdrop::compose_game_logo;
pub use irori_ui_kit::components::logo_backdrop::{
    LogoBackdrop, LogoBoundsFn, LogoMediaHooks, MediaTransformFn, logo_backdrop_shell,
};

/// Choose an adaptive [`LogoBackdrop`] from the logo's measured [`LogoTone`]
/// and the active theme polarity so dark logos stay readable on dark banners
/// and light logos stay readable on light themes without boxing high-contrast logos.
pub fn logo_backdrop_for(tone: Option<LogoTone>, is_dark: bool) -> LogoBackdrop {
    match (tone, is_dark) {
        (Some(LogoTone::Dark), true) => LogoBackdrop::LightHalo,
        (Some(LogoTone::Light), false) => LogoBackdrop::DarkScrim,
        _ => LogoBackdrop::None,
    }
}

/// Render `logo` alone when `media` is `None`, or composite `media` slightly
/// behind the right edge of `logo` on the GPU using `flex_row_reverse` draw order.
pub fn logo_with_media(
    logo: Img,
    media: Option<Img>,
    logo_h: f32,
    max_w: f32,
    centered: bool,
    image_cache: Option<&Entity<LruImageCache>>,
) -> AnyElement {
    logo_with_media_custom(
        logo,
        media,
        logo_h,
        max_w,
        centered,
        image_cache,
        LogoMediaHooks::default(),
    )
}

/// Variant of [`logo_with_media`] accepting optional foreground-logo bounds
/// reporting, media element transformation, and contrast scrim/halo backing.
pub fn logo_with_media_custom(
    logo: Img,
    media: Option<Img>,
    logo_h: f32,
    max_w: f32,
    centered: bool,
    image_cache: Option<&Entity<LruImageCache>>,
    hooks: LogoMediaHooks,
) -> AnyElement {
    let apply_cache = |i: Img| match image_cache {
        Some(cache) => i.image_cache(cache),
        None => i,
    };
    compose_game_logo(
        apply_cache(logo),
        media.map(apply_cache),
        logo_h,
        max_w,
        centered,
        hooks,
    )
}

#[cfg(test)]
mod tests;

//! Elevated tonal surfaces and art-backdrop-backed glass panels shared across
//! Irori's desktop and overlay screens.
//!
//! Pure surface primitives live in [`irori_ui_kit::surface`] and are
//! re-exported here; backdrop path/cache globals and [`glass_panel`] stay in
//! `irori-ui` because they depend on [`crate::art::LruImageCache`].

use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, Entity, Global, ObjectFit, ParentElement as _, Pixels, Styled as _, StyledImage as _,
    div, img, px,
};

pub use irori_ui_kit::surface::*;

use crate::art::LruImageCache;
use crate::theme::reduce_transparency;

/// Night only reads previously resolved colour. In particular, moving the
/// pointer over a shelf must never start an ambient decode.
pub fn night_light(game: &irori_core::GameInfo, cx: &App) -> gpui_kit::Hsla {
    game.hero_art()
        .and_then(|url| crate::art::ambient_cached(url, cx))
        .or_else(|| {
            game.cover_art()
                .and_then(|url| crate::art::ambient_cached(url, cx))
        })
        .map(|a| crate::style::art_tint(a.rgb, cx))
        .unwrap_or_else(|| Jacket::night(&game.title, cx).top)
}

/// Active ambient blurred backdrop file for the current page, published by
/// [`crate::components::ArtBackdrop`] so floating glass panels can echo the
/// page's artwork without re-blurring on the UI thread.
#[derive(Default)]
struct ActiveBackdrop(Option<Arc<Path>>);

impl Global for ActiveBackdrop {}

/// Bounded LRU cache backing [`glass_panel`] backdrops so popovers, menus, and
/// dialogs rendered outside `AppShell` never fall through to `App::loading_assets`.
struct GlassBackdropCache(Entity<LruImageCache>);

impl Global for GlassBackdropCache {}

/// Install the bounded image cache shared by [`glass_panel`] and
/// [`crate::components::ArtBackdrop`].
pub(crate) fn install(cx: &mut App) {
    let cache = LruImageCache::new(4, cx);
    cx.set_global(GlassBackdropCache(cache));
}

/// Shared bounded cache for pre-blurred ambient backdrops so page backdrops
/// and floating glass surfaces never decode duplicate copies.
pub fn backdrop_cache(cx: &App) -> Option<Entity<LruImageCache>> {
    cx.try_global::<GlassBackdropCache>().map(|c| c.0.clone())
}

/// Drop the cached glass backdrop images (e.g. when hiding to the tray).
pub fn clear_backdrop_cache(cx: &mut App) {
    set_backdrop_path(None, cx);
    if let Some(cache) = cx.try_global::<GlassBackdropCache>().map(|c| c.0.clone()) {
        cache.update(cx, |c, cx| c.clear(None, cx));
    }
}

/// Drop the cached glass backdrop images and evict their textures from `window`.
pub fn clear_backdrop_cache_in(window: &mut gpui_kit::Window, cx: &mut App) {
    set_backdrop_path(None, cx);
    if let Some(cache) = cx.try_global::<GlassBackdropCache>().map(|c| c.0.clone()) {
        cache.update(cx, |c, cx| c.clear(Some(window), cx));
    }
}

/// Publish the current page's pre-blurred ambient backdrop path for floating
/// glass panels. Passing `None` clears it.
pub fn set_backdrop_path(path: Option<Arc<Path>>, cx: &mut App) {
    if let Some(current) = cx.try_global::<ActiveBackdrop>()
        && current.0.as_deref() == path.as_deref()
    {
        return;
    }
    cx.set_global(ActiveBackdrop(path));
}

/// The current page's pre-blurred ambient backdrop path, if any.
pub fn backdrop_path(cx: &App) -> Option<Arc<Path>> {
    if reduce_transparency(cx) {
        return None;
    }
    cx.try_global::<ActiveBackdrop>().and_then(|b| b.0.clone())
}

/// Floating elevated glass panel (drawers, palettes, popovers, and sheets) with
/// subtle pre-blurred ambient backdrop tint, soft elevation shadow, and a 1 px
/// specular rim highlight along its top edge.
pub fn glass_panel(radius: Pixels, cx: &App) -> Div {
    let theme = cx.theme();
    // Opaque Night popovers do not sample a second copy of the wallpaper.
    if is_night(cx) {
        return div()
            .relative()
            .overflow_hidden()
            .rounded(radius)
            .bg(theme.popover)
            .border_1()
            .border_color(hairline_strong(cx))
            .shadow(elevation_shadow(cx));
    }
    let solid = reduce_transparency(cx);
    let art = (!solid).then(|| backdrop_path(cx)).flatten();
    let fill_alpha = if solid || art.is_none() {
        0.96
    } else if theme.mode.is_dark() {
        0.86
    } else {
        0.90
    };
    let art_opacity = if theme.mode.is_dark() { 0.22 } else { 0.10 };
    let border = hairline_strong(cx);
    let spec = specular_color(cx);
    let fill = theme.popover.opacity(fill_alpha);

    let backdrop_cache = cx.try_global::<GlassBackdropCache>().map(|c| c.0.clone());

    div()
        .relative()
        .overflow_hidden()
        .rounded(radius)
        .border_1()
        .border_color(border)
        .bg(fill)
        .shadow(elevation_shadow(cx))
        .when_some(art, |el, path| {
            let mut image = img(path)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(radius)
                .object_fit(ObjectFit::Cover)
                .opacity(art_opacity);
            if let Some(cache) = backdrop_cache {
                image = image.image_cache(&cache);
            }
            el.child(image).child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(radius)
                    .bg(fill),
            )
        })
        .child(
            div()
                .absolute()
                .top_0()
                .left(radius)
                .right(radius)
                .h(px(1.))
                .bg(spec),
        )
}

/// Floating glass container tailored for context menus and dropdowns.
pub fn glass_menu_surface(cx: &App) -> Div {
    glass_panel(cx.theme().radius_lg, cx).p_1p5()
}

#[cfg(test)]
mod tests;

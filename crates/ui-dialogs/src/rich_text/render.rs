//! GPUI rendering bridge for sanitized Markdown and inline Markdown images.
//!
//! Pure HTML/BBCode/Markdown preparation lives in [`irori_rich_text`]; this
//! module connects prepared Markdown to GPUI's `TextView::markdown` and a
//! bounded local `ArtStore`-backed [`LruImageCache`].

use std::sync::Arc;

use gpui_kit::base::TextView;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, Global, ImageCache as _, ImageSource, IntoElement,
    Resource, SharedString, SharedUri, Window,
};
use irori_core::GameId;
use irori_rich_text::{is_blocked_image_ext, prepare_markdown_cached};

use irori_ui::art::{Art, LruImageCache, try_art_store};

/// Physical width bucket requested from `ArtStore` for inline Markdown images.
const MARKDOWN_IMAGE_PX: u32 = 960;
/// Bounded LRU capacity for decoded images rendered inside `TextView::markdown`.
const MARKDOWN_IMAGE_CACHE_CAPACITY: usize = 12;

struct MarkdownImageCache(Entity<LruImageCache>);

impl Global for MarkdownImageCache {}

pub(super) fn install_markdown_image_cache(cx: &mut App) {
    let cache = LruImageCache::new(MARKDOWN_IMAGE_CACHE_CAPACITY, cx);
    cx.set_global(MarkdownImageCache(cache));
}

pub(super) fn clear_markdown_image_cache(window: Option<&mut Window>, cx: &mut App) {
    if let Some(cache) = cx.try_global::<MarkdownImageCache>().map(|c| c.0.clone()) {
        cache.update(cx, |c, cx| c.clear(window, cx));
    }
}

/// Resolve a Markdown image URI through resized local `ArtStore` thumbnails
/// and our bounded `MarkdownImageCache`, never delegating remote URLs to GPUI's
/// `HttpClient` or `App::loading_assets`.
fn resolve_markdown_image_source(uri: &SharedUri) -> ImageSource {
    let Some(url) = irori_ui::web_url(uri.as_ref()).filter(|u| !is_blocked_image_ext(u)) else {
        return ImageSource::Custom(Arc::new(|_, _| None));
    };
    ImageSource::Custom(Arc::new(move |window, cx| {
        let store = try_art_store(cx)?;
        let cache = match cx.try_global::<MarkdownImageCache>().map(|c| c.0.clone()) {
            Some(cache) => cache,
            None => {
                install_markdown_image_cache(cx);
                cx.global::<MarkdownImageCache>().0.clone()
            }
        };
        let Art::Ready(path) = store.update(cx, |s, cx| s.get(&url, MARKDOWN_IMAGE_PX, false, cx))
        else {
            return None;
        };
        let resource = Resource::Path(path);
        cache.update(cx, |c, cx| c.load(&resource, window, cx))
    }))
}

/// Render store description or changelog text scoped to `game_id`.
pub fn rich_text(kind: &str, game_id: &GameId, text: &str) -> AnyElement {
    rich_text_keyed(format!("{kind}:{}", game_id.key()), text)
}

/// Render Markdown or HTML text scoped to an arbitrary stable `ElementId` key.
pub fn rich_text_keyed(key: impl Into<SharedString>, text: &str) -> AnyElement {
    let id = ElementId::Name(key.into());
    let markdown: SharedString = prepare_markdown_cached(text).into();
    TextView::markdown(id, markdown)
        .image_source(resolve_markdown_image_source)
        .into_any_element()
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;

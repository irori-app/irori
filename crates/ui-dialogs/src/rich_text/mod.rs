//! Shared rich-text rendering: HTML and Steam BBCode converted into sanitized
//! Markdown, native inline image blocks, and playable video cards for GPUI.
//!
//! Pure parsing and sanitization live in [`irori_rich_text`] and are
//! re-exported here alongside the GPUI rendering bridge.

mod news_video;
mod news_view;
mod render;

pub use irori_rich_text::{
    MAX_INLINE_IMAGES, NewsBlock, NewsHeading, PreparedHtmlNews, PreparedNews, detect,
    estimate_read_minutes, extract_headings, looks_like_html, plain_excerpt, prepare_html_news,
    prepare_html_news_cached, prepare_markdown, prepare_steam_news, prepare_steam_news_cached,
    skip_code_span_or_fence,
};
pub use news_video::{NewsVideoHost, NewsVideoPlayer, NewsVideoSource};
pub use news_view::{HeadingAnchorScroll, render_news_blocks, render_news_blocks_with_anchors};
pub use render::{rich_text, rich_text_keyed};

/// Snap inward before GPUI positions a window-sized layer. Rounding up by even
/// a fraction of a device pixel moves an anchored layer by the client inset.
fn media_bounds(window: &gpui_kit::Window) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let mut frame = irori_ui::style::visible_bounds(window);
    let scale = window.scale_factor();
    frame.size.width = (frame.size.width * scale).floor() / scale;
    frame.size.height = (frame.size.height * scale).floor() / scale;
    frame
}

/// Render BBCode (such as Nexus Mods descriptions) into native GPUI blocks
/// (sanitized Markdown, inline `art_image` images, and YouTube cards).
pub fn rich_text_bbcode(
    key: impl Into<gpui_kit::SharedString>,
    text: &str,
    image_cache: Option<&gpui_kit::Entity<irori_ui::art::LruImageCache>>,
    cx: &mut gpui_kit::App,
) -> gpui_kit::AnyElement {
    use gpui_kit::IntoElement as _;

    let key = key.into();
    let prepared = prepare_steam_news_cached(text);
    if prepared.blocks.is_empty() {
        return gpui_kit::div().into_any_element();
    }
    render_news_blocks(
        key.as_ref(),
        &prepared.blocks,
        gpui_kit::rems(20.0),
        image_cache,
        None,
        cx,
    )
}

/// Install the bounded image cache backing inline Markdown images.
pub(crate) fn install(cx: &mut gpui_kit::App) {
    render::install_markdown_image_cache(cx);
}

/// Clear UI-thread caches of prepared Markdown and news block trees.
pub fn clear_caches() {
    irori_rich_text::clear_caches();
}

/// Clear the bounded Markdown image cache (e.g. when hiding to the tray).
pub fn clear_image_caches(cx: &mut gpui_kit::App) {
    render::clear_markdown_image_cache(None, cx);
}

/// Clear the bounded Markdown image cache and evict its textures from `window`.
pub fn clear_image_caches_in(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    render::clear_markdown_image_cache(Some(window), cx);
}

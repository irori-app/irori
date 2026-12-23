//! Shared rich-text rendering: HTML and Steam BBCode converted into sanitized
//! Markdown, native inline image blocks, and playable video cards for GPUI.

mod bbcode;
mod headings;
mod html;
mod news_video;
mod news_view;

pub use bbcode::{
    MAX_INLINE_IMAGES, NewsBlock, PreparedNews, plain_excerpt, prepare_steam_news,
    prepare_steam_news_cached,
};
pub use detect::{looks_like_html, skip_code_span_or_fence};
pub use headings::{NewsHeading, estimate_read_minutes, extract_headings};
pub use html::{
    prepare_html_news, prepare_html_news_cached, prepare_markdown, rich_text, rich_text_keyed,
};
pub use irori_ui_kit::rich_text_detect as detect;
pub use news_video::{NewsVideoHost, NewsVideoPlayer, NewsVideoSource};
pub use news_view::{HeadingAnchorScroll, render_news_blocks, render_news_blocks_with_anchors};

/// Render BBCode (such as Nexus Mods descriptions) into native GPUI blocks
/// (sanitized Markdown, inline `art_image` images, and YouTube cards).
pub fn rich_text_bbcode(
    key: impl Into<gpui_kit::SharedString>,
    text: &str,
    image_cache: Option<&gpui_kit::Entity<crate::art::LruImageCache>>,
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
    html::install_markdown_image_cache(cx);
}

/// Clear UI-thread caches of prepared Markdown and news block trees.
pub fn clear_caches() {
    bbcode::clear_bbcode_cache();
    html::clear_html_caches();
}

/// Clear the bounded Markdown image cache (e.g. when hiding to the tray).
pub fn clear_image_caches(cx: &mut gpui_kit::App) {
    html::clear_markdown_image_cache(None, cx);
}

/// Clear the bounded Markdown image cache and evict its textures from `window`.
pub fn clear_image_caches_in(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    html::clear_markdown_image_cache(Some(window), cx);
}

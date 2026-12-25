//! Pure, GPUI-free rich-text preparation for store descriptions, changelogs,
//! and game announcements.
//!
//! Converts untrusted HTML, Steam/Nexus BBCode, and Markdown into sanitized
//! Markdown, ordered [`NewsBlock`] items, section headings, and reading-time
//! estimates without pulling GPUI or any async/network runtime into the build
//! graph (allowing `fuzz/fuzz_targets/rich_text_html.rs` to build standalone).

#![forbid(unsafe_code)]

pub mod bbcode;
pub mod detect;
pub mod headings;
pub mod html;
pub mod web_url;

pub use bbcode::{
    MAX_INLINE_IMAGES, NewsBlock, PreparedNews, plain_excerpt, prepare_steam_news,
    prepare_steam_news_cached,
};
pub use detect::{looks_like_html, skip_code_span_or_fence};
pub use headings::{NewsHeading, estimate_read_minutes, extract_headings};
pub use html::{
    PreparedHtmlNews, is_blocked_image_ext, prepare_html_news, prepare_html_news_cached,
    prepare_markdown, prepare_markdown_cached, web_links_only,
};
pub use web_url::{web_url, web_url_display};

/// Clear thread-local caches of prepared Markdown and news block trees.
pub fn clear_caches() {
    bbcode::clear_bbcode_cache();
    html::clear_html_caches();
}

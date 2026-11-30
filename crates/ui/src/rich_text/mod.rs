//! Shared rich-text rendering: HTML and Steam BBCode converted into sanitized
//! Markdown, native inline image blocks, and playable video cards for GPUI.

mod bbcode;
mod detect;
mod html;
mod news_video;
mod news_view;

pub use bbcode::{
    MAX_INLINE_IMAGES, NewsBlock, PreparedNews, plain_excerpt, prepare_steam_news,
    prepare_steam_news_cached,
};
pub use detect::{looks_like_html, skip_code_span_or_fence};
pub use html::{
    prepare_html_news, prepare_html_news_cached, prepare_markdown, rich_text, rich_text_keyed,
};
pub use news_video::{NewsVideoHost, NewsVideoPlayer, NewsVideoSource};
pub use news_view::render_news_blocks;

//! HTML and Markdown preparation for store descriptions, changelogs, and news.

mod converter;
mod helpers;
mod open_tag;
mod runner;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;

use once_cell::sync::Lazy;
use regex::Regex;

use crate::bbcode::NewsBlock;
use crate::detect::{looks_like_html, skip_code_span_or_fence};

pub(crate) use helpers::format_markdown_url;
pub use helpers::is_blocked_image_ext;
use helpers::{has_odd_trailing_backslashes, strip_blocked_markdown_images};
use runner::html_to_blocks;
pub(crate) use runner::html_to_markdown;

/// Small thread-local cache for prepared Markdown strings so re-renders of the
/// same description or changelog avoid repeating regex and HTML conversion.
const PREPARED_CACHE_CAPACITY: usize = 8;

/// Cached result of parsing an HTML news article for native rendering.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreparedHtmlNews {
    pub blocks: Vec<NewsBlock>,
    pub headings: Vec<crate::headings::NewsHeading>,
    pub read_minutes: u32,
}

type PreparedHtmlBlocksKey = (String, Option<String>);

thread_local! {
    static PREPARED_CACHE: RefCell<VecDeque<(String, Arc<str>)>> =
        RefCell::new(VecDeque::with_capacity(PREPARED_CACHE_CAPACITY));
    static PREPARED_HTML_BLOCKS_CACHE: RefCell<VecDeque<(PreparedHtmlBlocksKey, Arc<PreparedHtmlNews>)>> =
        RefCell::new(VecDeque::with_capacity(PREPARED_CACHE_CAPACITY));
}

pub(crate) fn clear_html_caches() {
    PREPARED_CACHE.with(|cache| cache.borrow_mut().clear());
    PREPARED_HTML_BLOCKS_CACHE.with(|cache| cache.borrow_mut().clear());
}

/// Cached variant of [`prepare_markdown`] backed by an 8-entry thread-local LRU.
pub fn prepare_markdown_cached(text: &str) -> Arc<str> {
    PREPARED_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(pos) = cache
            .iter()
            .position(|(src, _)| src.len() == text.len() && src == text)
            && let Some(entry) = cache.remove(pos)
        {
            let md = Arc::clone(&entry.1);
            cache.push_front(entry);
            return md;
        }
        let md: Arc<str> = Arc::from(prepare_markdown(text));
        if cache.len() >= PREPARED_CACHE_CAPACITY {
            cache.pop_back();
        }
        cache.push_front((text.to_owned(), Arc::clone(&md)));
        md
    })
}

/// Sanitize links and convert HTML store text into Markdown so every rendered
/// block carries a unique source span in `TextView::markdown`.
pub fn prepare_markdown(text: &str) -> String {
    let safe = web_links_only(text);
    let md = if looks_like_html(&safe) {
        let converted = html_to_markdown(&safe);
        web_links_only(&converted)
    } else {
        sanitize_markdown_raw_html(&safe).into_owned()
    };
    strip_blocked_markdown_images(&md).into_owned()
}

/// Cached variant of [`prepare_html_news`] for GPUI render paths so redraws
/// while inline images or videos load do not re-parse article HTML, headings,
/// or reading-time estimates every frame.
pub fn prepare_html_news_cached(text: &str, hero_image_url: Option<&str>) -> Arc<PreparedHtmlNews> {
    PREPARED_HTML_BLOCKS_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(pos) = cache.iter().position(|((src, hero), _)| {
            src.len() == text.len() && src == text && hero.as_deref() == hero_image_url
        }) && let Some(entry) = cache.remove(pos)
        {
            let prepared = Arc::clone(&entry.1);
            cache.push_front(entry);
            return prepared;
        }
        let blocks = prepare_html_news(text, hero_image_url);
        let headings = crate::headings::extract_headings(&blocks);
        let read_minutes = crate::headings::estimate_read_minutes(text);
        let prepared = Arc::new(PreparedHtmlNews {
            blocks,
            headings,
            read_minutes,
        });
        if cache.len() >= PREPARED_CACHE_CAPACITY {
            cache.pop_back();
        }
        cache.push_front((
            (text.to_owned(), hero_image_url.map(str::to_owned)),
            Arc::clone(&prepared),
        ));
        prepared
    })
}

/// Convert sanitized HTML (or plain text) news articles into ordered native
/// GPUI [`NewsBlock`] items (sanitized Markdown, inline images, YouTube cards,
/// and direct HTML5 videos) without running Steam BBCode rules.
pub fn prepare_html_news(text: &str, hero_image_url: Option<&str>) -> Vec<NewsBlock> {
    let safe = web_links_only(text);
    if !looks_like_html(&safe) {
        let md = sanitize_markdown_raw_html(&safe);
        let trimmed = md.trim();
        return if trimmed.is_empty() {
            Vec::new()
        } else {
            crate::headings::split_heading_blocks(vec![NewsBlock::Markdown(trimmed.to_owned())])
        };
    }
    crate::headings::split_heading_blocks(html_to_blocks(&safe, hero_image_url))
}

/// Neutralize raw HTML tags in Markdown documents (outside code spans, fences,
/// and `<http://...>` / `<https://...>` autolinks) so `gpui-base`'s Markdown
/// parser never falls back to `html::parse` with `span: None`.
fn sanitize_markdown_raw_html(text: &str) -> Cow<'_, str> {
    if !text.contains('<') {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        if bytes[i] == b'`' {
            if let Some(after) = skip_code_span_or_fence(bytes, i) {
                out.push_str(text.get(i..after).unwrap_or_default());
                i = after;
                continue;
            }
            let start = i;
            while i < len && bytes[i] == b'`' {
                i += 1;
            }
            out.push_str(text.get(start..i).unwrap_or_default());
            continue;
        }

        if bytes[i] == b'<' {
            let rest = text.get(i..).unwrap_or_default();
            // Strip HTML comments.
            if rest.starts_with("<!--") {
                i = match rest.find("-->") {
                    Some(end) => i + end + 3,
                    None => len,
                };
                continue;
            }
            // Keep <http://...> / <https://...> autolinks untouched.
            if let Some(end) = rest.find('>') {
                let inner = rest.get(1..end).unwrap_or_default();
                if !inner.contains([' ', '\t', '\n', '\r', '<']) && crate::web_url(inner).is_some()
                {
                    out.push_str(rest.get(..=end).unwrap_or_default());
                    i += end + 1;
                    continue;
                }
                // Convert inline <br> / <br/> and <hr> / <hr/> in Markdown.
                let trimmed = inner.trim();
                let tag_only = trimmed.strip_suffix('/').unwrap_or(trimmed).trim_end();
                if tag_only.eq_ignore_ascii_case("br") {
                    let trimmed_len = out.trim_end_matches([' ', '\t']).len();
                    out.truncate(trimmed_len);
                    if out.ends_with("  \n") {
                        out.truncate(out.len() - 3);
                        out.push_str("\n\n");
                    } else if !out.ends_with('\n') {
                        out.push_str("  \n");
                    } else if !out.ends_with("\n\n") {
                        out.push('\n');
                    }
                    i += end + 1;
                    continue;
                }
                if tag_only.eq_ignore_ascii_case("hr") {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    if !out.is_empty() && !out.ends_with("\n\n") {
                        out.push('\n');
                    }
                    out.push_str("---\n\n");
                    i += end + 1;
                    continue;
                }
            }
            // Escape any remaining tag-like '<' that could invoke html::parse.
            if bytes
                .get(i + 1)
                .is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'/' | b'!' | b'?'))
                && !has_odd_trailing_backslashes(&out)
            {
                out.push('\\');
            }
            out.push('<');
            i += 1;
            continue;
        }

        let Some(ch) = text.get(i..).and_then(|s| s.chars().next()) else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }

    Cow::Owned(out)
}

/// `text` with every link that is not a web address emptied. Store text comes
/// from publishers, and the text view opens links with the system, which runs
/// whatever handles `file:`, a network share or a custom scheme.
pub fn web_links_only(text: &str) -> String {
    static LINK: Lazy<Regex> = lazy_regex::lazy_regex!(
        r#"(?ix)
            (?P<before>
                \]\(\s*<?              # [text](address)
              | href\s*=\s*["']?       # <a href="address">
              | (?m:^\s*\[[^\]]+\]:\s*) # [reference]: address
              | <                     # <scheme:address>
            )
            (?P<url>[a-z\\/][^\s"'<>)]*)"#
    );
    LINK.replace_all(text, |c: &regex::Captures| {
        let url = &c["url"];
        let before = &c["before"];
        let bare_tag = before == "<" && !url.contains(':');
        if bare_tag || crate::web_url(url).is_some() {
            c[0].to_string()
        } else {
            format!("{before}#")
        }
    })
    .into_owned()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn prepare_html_news_cached_populates_headings_and_read_minutes() {
        clear_html_caches();
        let html = "<h2>Release Notes</h2><p>Fast cached reader path.</p><h3>Details</h3><p>More text here.</p>";
        let first = prepare_html_news_cached(html, None);
        let second = prepare_html_news_cached(html, None);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.headings.len(), 2);
        assert_eq!(first.headings[0].text, "Release Notes");
        assert_eq!(first.headings[1].text, "Details");
        assert!(first.read_minutes >= 1);
    }
}

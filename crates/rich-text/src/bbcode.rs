//! Steam BBCode -> native blocks (sanitized Markdown + inline media) for
//! game announcements and patch notes.
//!
//! Inline `[img]` and HTML `<img>` elements (from Steam CDNs and publisher
//! HTTPS hosts, up to [`MAX_INLINE_IMAGES`] per post) are extracted into
//! [`NewsBlock::Image`] entries in their original position so UI callers can
//! render them natively.

mod helpers;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;

use once_cell::sync::Lazy;
use regex::Regex;

use self::helpers::{
    MediaSlot, clean_link_label, convert_lists_and_paragraphs, extract_attr, format_inline_style,
    push_image_block, push_video_block, push_youtube_block, strip_boilerplate_lines,
    unescape_known_bbcode_tags,
};
use super::html::{format_markdown_url, prepare_markdown};

const CLAN_IMAGE_BASE: &str = "https://clan.fastly.steamstatic.com/images";
const PREPARED_NEWS_CACHE_CAPACITY: usize = 8;
const IMG_SENTINEL_PREFIX: &str = "\u{E000}IRORI_IMG:";
const IMG_SENTINEL_SUFFIX: &str = "\u{E001}";
const CODE_SENTINEL_PREFIX: &str = "\u{E000}IRORI_CODE:";
const CODE_SENTINEL_SUFFIX: &str = "\u{E001}";

/// Maximum inline images rendered natively per announcement to bound cache use.
pub const MAX_INLINE_IMAGES: usize = 20;

thread_local! {
    static PREPARED_NEWS_CACHE: RefCell<VecDeque<(String, Arc<PreparedNews>)>> =
        RefCell::new(VecDeque::with_capacity(PREPARED_NEWS_CACHE_CAPACITY));
}

pub(crate) fn clear_bbcode_cache() {
    PREPARED_NEWS_CACHE.with(|cache| cache.borrow_mut().clear());
}

/// One renderable block in a prepared Steam news announcement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewsBlock {
    /// Section heading extracted from Markdown/BBCode (`#`..`###`) for
    /// styled headers and `In this post` Table of Contents scroll anchors.
    Heading { level: u8, text: String },
    /// Sanitized Markdown chunk ready for `TextView::markdown`.
    Markdown(String),
    /// Inline image rendered natively through the UI image cache.
    Image {
        url: String,
        /// Optional destination URL when the image was wrapped in `[url=...]`.
        link_url: Option<String>,
    },
    /// Inline playable direct video (`[video mp4="..." webm="..."]`).
    Video {
        stream_url: String,
        poster_url: Option<String>,
    },
    /// Clickable / inline-playable YouTube video with 16:9 thumbnail (`i.ytimg.com`).
    YouTube {
        video_id: String,
        watch_url: String,
        thumbnail_url: String,
        fallback_thumbnail_url: String,
    },
}

/// Result of preparing a Steam announcement body for native rendering.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreparedNews {
    /// Ordered text and inline media blocks in their original document flow.
    pub blocks: Vec<NewsBlock>,
    /// Pre-extracted section headings for Table of Contents scroll anchors.
    pub headings: Vec<super::headings::NewsHeading>,
    /// Precomputed estimated read time in whole minutes.
    pub read_minutes: u32,
    /// Flattened sanitized Markdown text (used for excerpts and plain fallback).
    pub markdown: String,
    /// Single-line plain excerpt for feed cards.
    pub excerpt: String,
}

impl PreparedNews {
    /// URL of the first inline image in this announcement, if any.
    pub fn first_image_url(&self) -> Option<&str> {
        self.blocks.iter().find_map(|block| match block {
            NewsBlock::Image { url, .. } => Some(url.as_str()),
            NewsBlock::Video { poster_url, .. } => poster_url.as_deref(),
            NewsBlock::YouTube { thumbnail_url, .. } => Some(thumbnail_url.as_str()),
            NewsBlock::Heading { .. } | NewsBlock::Markdown(_) => None,
        })
    }
}

static RE_CODE: Lazy<Option<Regex>> = Lazy::new(|| Regex::new(r"(?is)\[code\](.*?)\[/code\]").ok());
static RE_LINKED_IMG: Lazy<Option<Regex>> = Lazy::new(|| {
    Regex::new(
        r"(?is)\[url=([^\]]+)\]\s*(?:\[img(?:\s+([^\]]+))?\](.*?)\[/img\]|\[img\s+([^\]]+)\])\s*\[/url\]",
    )
    .ok()
});
static RE_IMG_TAG: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[img(?:\s+([^\]]+))?\](.*?)\[/img\]|\[img\s+([^\]]+)\]").ok());
static RE_HTML_LINKED_IMG: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)<a\b([^>]*)>\s*<img\b([^>]*)>\s*</a>").ok());
static RE_HTML_IMG: Lazy<Option<Regex>> = Lazy::new(|| Regex::new(r"(?is)<img\b([^>]*)>").ok());
static RE_VIDEO: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[video\b([^\]]*)\](.*?)\[/video\]|\[video\b([^\]]*)\]").ok());
static RE_YOUTUBE: Lazy<Option<Regex>> = Lazy::new(|| {
    Regex::new(
        r#"(?is)\[previewyoutube\s*=\s*["']?([A-Za-z0-9_-]{6,20})(?:;[^"'\]]*)?["']?\s*\](?:\s*\[/previewyoutube\])?"#,
    )
    .ok()
});
static RE_YOUTUBE_TAG: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[youtube\](.*?)\[/youtube\]").ok());
static RE_DYNAMIC_LINK: Lazy<Option<Regex>> = Lazy::new(|| {
    Regex::new(r"(?is)\[dynamiclink\b([^\]]*)\](.*?)\[/dynamiclink\]|\[dynamiclink\b([^\]]*)\]")
        .ok()
});
static RE_URL_NAMED: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[url=([^\]]+)\](.*?)\[/url\]").ok());
static RE_URL_BARE: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[url\](.*?)\[/url\]").ok());
static RE_HEADING: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[h([1-6])(?:=[^\]]*|\s+[^\]]*)?\](.*?)\[/h[1-6]\]").ok());
static RE_NEXUS_HEADING: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[heading(?:=[^\]]*|\s+[^\]]*)?\](.*?)\[/heading\]").ok());
static RE_BOLD: Lazy<Option<Regex>> = Lazy::new(|| Regex::new(r"(?is)\[b\](.*?)\[/b\]").ok());
static RE_ITALIC: Lazy<Option<Regex>> = Lazy::new(|| Regex::new(r"(?is)\[i\](.*?)\[/i\]").ok());
static RE_STRIKE: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[strike\](.*?)\[/strike\]").ok());
static RE_STRIKE_SHORT: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[s\](.*?)\[/s\]").ok());
static RE_QUOTE: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[quote(?:=[^\]]*)?\](.*?)\[/quote\]").ok());
static RE_BR: Lazy<Option<Regex>> = Lazy::new(|| Regex::new(r"(?is)\[br\s*/?\]").ok());
static RE_HR: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[(?:hr|line)\s*/?\](?:\s*\[/(?:hr|line)\])?").ok());
static RE_INLINE_STRIP: Lazy<Option<Regex>> = Lazy::new(|| {
    Regex::new(
        r"(?is)\[/?(?:u|spoiler|noparse|expand|center|left|right|color|size|font|doclink)(?:[=\s][^\]]*)?\]",
    )
    .ok()
});
static RE_BLOCK_WRAP: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)\[/?(?:table|tr|th|td|carousel)(?:[=\s][^\]]*)?\]").ok());
static RE_ORPHAN_TAG: Lazy<Option<Regex>> = Lazy::new(|| {
    Regex::new(
        r"(?is)\[/(?:p|b|i|s|strike|url|img|h[1-6]|heading|list|olist|quote|video|dynamiclink|previewyoutube|youtube|hr|line|br|\*)\]",
    )
    .ok()
});
static RE_EMPTY_BULLET: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?m)^[ \t]*(?:-|\d+\.)[ \t]*\n").ok());
static RE_BLANK_RUN: Lazy<Option<Regex>> = Lazy::new(|| Regex::new(r"\n{3,}").ok());
static RE_MD_LINK: Lazy<Option<Regex>> = Lazy::new(|| Regex::new(r"\[([^\]]+)\]\([^)]+\)").ok());

fn expand_clan_tokens(raw: &str) -> String {
    raw.replace("{STEAM_CLAN_IMAGE}", CLAN_IMAGE_BASE)
        .replace("{STEAM_CLAN_LOC_IMAGE}", CLAN_IMAGE_BASE)
}

/// Cached variant of [`prepare_steam_news`] for render paths so redraws
/// while images arrive do not repeat BBCode regex parsing every frame.
pub fn prepare_steam_news_cached(raw: &str) -> Arc<PreparedNews> {
    PREPARED_NEWS_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(pos) = cache
            .iter()
            .position(|(src, _)| src.len() == raw.len() && src == raw)
            && let Some(entry) = cache.remove(pos)
        {
            let prepared = Arc::clone(&entry.1);
            cache.push_front(entry);
            return prepared;
        }
        let prepared = Arc::new(prepare_steam_news(raw));
        if cache.len() >= PREPARED_NEWS_CACHE_CAPACITY {
            cache.pop_back();
        }
        cache.push_front((raw.to_owned(), Arc::clone(&prepared)));
        prepared
    })
}

fn extract_youtube_id(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let candidate = if let Some((_, rest)) = trimmed.split_once("youtu.be/") {
        rest.split(['?', '&', '/', '#']).next().unwrap_or("")
    } else if let Some((_, rest)) = trimmed.split_once("v=") {
        rest.split(['&', '#', ' ']).next().unwrap_or("")
    } else if let Some((_, rest)) = trimmed.split_once("/embed/") {
        rest.split(['?', '&', '/', '#']).next().unwrap_or("")
    } else if let Some((_, rest)) = trimmed.split_once("/shorts/") {
        rest.split(['?', '&', '/', '#']).next().unwrap_or("")
    } else {
        trimmed
    };
    if (6..=20).contains(&candidate.len())
        && candidate
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        Some(candidate)
    } else {
        None
    }
}

/// Convert raw Steam announcement contents (BBCode, HTML, or plain text) into
/// ordered native blocks (sanitized Markdown + inline images) and an excerpt.
pub fn prepare_steam_news(raw: &str) -> PreparedNews {
    // Strip private-use sentinel codepoints from untrusted input so crafted
    // text cannot forge code/image placeholders.
    let sanitized = raw.replace(['\u{E000}', '\u{E001}'], "");
    let expanded = expand_clan_tokens(&sanitized)
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    let (text, code_blocks) = extract_code_blocks(expanded);
    let text = unescape_known_bbcode_tags(&text);
    let (text, media) = extract_bbcode_media(text);
    let text = convert_bbcode_links_and_blocks(text);
    let text = convert_bbcode_inline_and_cleanup(text);
    let text = restore_code_sentinels(text, &code_blocks);

    let (blocks, markdown) = split_media_blocks(&text, media);
    let excerpt = plain_excerpt(&markdown, 180);
    let blocks = super::headings::split_heading_blocks(blocks);
    let headings = super::headings::extract_headings(&blocks);
    let read_minutes = super::headings::estimate_read_minutes(raw);
    PreparedNews {
        blocks,
        headings,
        read_minutes,
        markdown,
        excerpt,
    }
}

fn extract_code_blocks(expanded: String) -> (String, Vec<String>) {
    let mut code_blocks: Vec<String> = Vec::new();
    let text = if let Some(re) = RE_CODE.as_ref() {
        re.replace_all(&expanded, |caps: &regex::Captures<'_>| {
            let body = caps.get(1).map_or("", |m| m.as_str());
            let formatted = if body.contains('\n') {
                format!("\n```\n{}\n```\n", body.trim())
            } else {
                format!("`{}`", body.trim())
            };
            let idx = code_blocks.len();
            code_blocks.push(formatted);
            format!("{CODE_SENTINEL_PREFIX}{idx}{CODE_SENTINEL_SUFFIX}")
        })
        .into_owned()
    } else {
        expanded
    };
    (text, code_blocks)
}

fn extract_bbcode_media(mut text: String) -> (String, Vec<MediaSlot>) {
    let mut media: Vec<MediaSlot> = Vec::new();

    if let Some(re) = RE_LINKED_IMG.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let link = caps.get(1).map(|m| m.as_str());
                let attrs = caps.get(2).or_else(|| caps.get(4)).map(|m| m.as_str());
                let src = attrs
                    .and_then(|a| extract_attr(a, "src"))
                    .or_else(|| caps.get(3).map(|m| m.as_str().to_string()))
                    .unwrap_or_default();
                push_image_block(&mut media, &src, link)
            })
            .into_owned();
    }

    if let Some(re) = RE_IMG_TAG.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let attrs = caps.get(1).or_else(|| caps.get(3)).map(|m| m.as_str());
                let src = attrs
                    .and_then(|a| extract_attr(a, "src"))
                    .or_else(|| caps.get(2).map(|m| m.as_str().to_string()))
                    .unwrap_or_default();
                push_image_block(&mut media, &src, None)
            })
            .into_owned();
    }

    if let Some(re) = RE_HTML_LINKED_IMG.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let href = caps.get(1).and_then(|m| extract_attr(m.as_str(), "href"));
                let src = caps
                    .get(2)
                    .and_then(|m| extract_attr(m.as_str(), "src"))
                    .unwrap_or_default();
                push_image_block(&mut media, &src, href.as_deref())
            })
            .into_owned();
    }

    if let Some(re) = RE_HTML_IMG.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let src = caps
                    .get(1)
                    .and_then(|m| extract_attr(m.as_str(), "src"))
                    .unwrap_or_default();
                push_image_block(&mut media, &src, None)
            })
            .into_owned();
    }

    if let Some(re) = RE_VIDEO.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let attrs = caps
                    .get(1)
                    .or_else(|| caps.get(3))
                    .map_or("", |m| m.as_str());
                let poster = extract_attr(attrs, "poster");
                let video_url = extract_attr(attrs, "mp4").or_else(|| extract_attr(attrs, "webm"));
                match video_url {
                    Some(url) => push_video_block(&mut media, &url, poster.as_deref()),
                    None => poster
                        .as_deref()
                        .map(|p| push_image_block(&mut media, p, None))
                        .unwrap_or_default(),
                }
            })
            .into_owned();
    }

    if let Some(re) = RE_YOUTUBE.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let id = caps.get(1).map_or("", |m| m.as_str());
                push_youtube_block(&mut media, id)
            })
            .into_owned();
    }

    if let Some(re) = RE_YOUTUBE_TAG.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let inner = caps.get(1).map_or("", |m| m.as_str());
                match extract_youtube_id(inner) {
                    Some(id) => push_youtube_block(&mut media, id),
                    None => crate::web_url(inner.trim())
                        .map_or_else(String::new, |u| format!("\n<{u}>\n")),
                }
            })
            .into_owned();
    }

    (text, media)
}

fn convert_bbcode_links_and_blocks(mut text: String) -> String {
    if let Some(re) = RE_DYNAMIC_LINK.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let attrs = caps
                    .get(1)
                    .or_else(|| caps.get(3))
                    .map_or("", |m| m.as_str());
                let inner = caps.get(2).map_or("", |m| m.as_str().trim());
                let href = extract_attr(attrs, "href")
                    .or_else(|| extract_attr(attrs, "url"))
                    .and_then(|u| crate::web_url(&u));
                match href {
                    Some(valid) if !inner.is_empty() => {
                        let label = clean_link_label(inner);
                        if label.is_empty() {
                            format!("\n<{valid}>\n")
                        } else {
                            format!("[{label}]({})", format_markdown_url(&valid))
                        }
                    }
                    Some(valid) => format!("\n<{valid}>\n"),
                    None => inner.to_string(),
                }
            })
            .into_owned();
    }

    if let Some(re) = RE_URL_NAMED.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let raw_url = caps.get(1).map_or("", |m| {
                    m.as_str().trim().trim_matches('"').trim_matches('\'')
                });
                let raw_label = caps.get(2).map_or("", |m| m.as_str());
                let label = clean_link_label(raw_label);
                match crate::web_url(raw_url) {
                    Some(valid) if !label.is_empty() => {
                        format!("[{label}]({})", format_markdown_url(&valid))
                    }
                    Some(valid) if raw_label.trim().is_empty() => format!("<{valid}>"),
                    Some(_) => String::new(),
                    None => label,
                }
            })
            .into_owned();
    }

    if let Some(re) = RE_URL_BARE.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let raw_url = caps.get(1).map_or("", |m| m.as_str().trim());
                crate::web_url(raw_url).map_or_else(String::new, |valid| format!("<{valid}>"))
            })
            .into_owned();
    }

    if let Some(re) = RE_HEADING.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let level = caps.get(1).map_or("2", |m| m.as_str());
                let body = caps.get(2).map_or("", |m| m.as_str().trim());
                let hashes = match level {
                    "1" => "##",
                    "2" => "###",
                    "3" => "####",
                    _ => "#####",
                };
                format!("\n\n{hashes} {body}\n\n")
            })
            .into_owned();
    }

    if let Some(re) = RE_NEXUS_HEADING.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let body = caps.get(1).map_or("", |m| m.as_str().trim());
                if body.is_empty() {
                    String::new()
                } else {
                    format!("\n\n### {body}\n\n")
                }
            })
            .into_owned();
    }

    if let Some(re) = RE_QUOTE.as_ref() {
        text = re
            .replace_all(&text, |caps: &regex::Captures<'_>| {
                let inner = caps.get(1).map_or("", |m| m.as_str().trim());
                if inner.is_empty() {
                    return String::new();
                }
                let quoted = inner
                    .lines()
                    .map(|l| format!("> {}", l.trim()))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("\n\n{quoted}\n\n")
            })
            .into_owned();
    }

    text
}

fn convert_bbcode_inline_and_cleanup(mut text: String) -> String {
    // Run twice to catch nested inline styles such as `[i][b]text[/b][/i]`.
    for _ in 0..2 {
        if let Some(re) = RE_BOLD.as_ref() {
            text = re
                .replace_all(&text, |caps: &regex::Captures<'_>| {
                    format_inline_style(caps.get(1).map_or("", |m| m.as_str()), "**")
                })
                .into_owned();
        }
        if let Some(re) = RE_ITALIC.as_ref() {
            text = re
                .replace_all(&text, |caps: &regex::Captures<'_>| {
                    format_inline_style(caps.get(1).map_or("", |m| m.as_str()), "*")
                })
                .into_owned();
        }
        if let Some(re) = RE_STRIKE.as_ref() {
            text = re
                .replace_all(&text, |caps: &regex::Captures<'_>| {
                    format_inline_style(caps.get(1).map_or("", |m| m.as_str()), "~~")
                })
                .into_owned();
        }
        if let Some(re) = RE_STRIKE_SHORT.as_ref() {
            text = re
                .replace_all(&text, |caps: &regex::Captures<'_>| {
                    format_inline_style(caps.get(1).map_or("", |m| m.as_str()), "~~")
                })
                .into_owned();
        }
    }

    if let Some(re) = RE_BR.as_ref() {
        text = re.replace_all(&text, "\n").into_owned();
    }

    if let Some(re) = RE_HR.as_ref() {
        text = re.replace_all(&text, "\n\n---\n\n").into_owned();
    }

    text = convert_lists_and_paragraphs(&text);

    if let Some(re) = RE_INLINE_STRIP.as_ref() {
        text = re.replace_all(&text, "").into_owned();
    }
    if let Some(re) = RE_BLOCK_WRAP.as_ref() {
        text = re.replace_all(&text, "\n").into_owned();
    }
    if let Some(re) = RE_ORPHAN_TAG.as_ref() {
        text = re.replace_all(&text, "").into_owned();
    }
    if let Some(re) = RE_EMPTY_BULLET.as_ref() {
        text = re.replace_all(&text, "").into_owned();
    }

    text = strip_boilerplate_lines(&text);

    if let Some(re) = RE_BLANK_RUN.as_ref() {
        text = re.replace_all(&text, "\n\n").into_owned();
    }

    text
}

fn restore_code_sentinels(text: String, code_blocks: &[String]) -> String {
    if code_blocks.is_empty() {
        return text;
    }
    let mut restored = String::with_capacity(text.len());
    let mut cursor = text.as_str();
    while let Some((before, after_prefix)) = cursor.split_once(CODE_SENTINEL_PREFIX) {
        restored.push_str(before);
        let Some((id_str, tail)) = after_prefix.split_once(CODE_SENTINEL_SUFFIX) else {
            restored.push_str(CODE_SENTINEL_PREFIX);
            restored.push_str(after_prefix);
            cursor = "";
            break;
        };
        if let Ok(idx) = id_str.parse::<usize>()
            && let Some(code) = code_blocks.get(idx)
        {
            restored.push_str(code);
        }
        cursor = tail;
    }
    restored.push_str(cursor);
    restored
}

fn split_media_blocks(text: &str, media: Vec<MediaSlot>) -> (Vec<NewsBlock>, String) {
    let mut media_slots: Vec<Option<MediaSlot>> = media.into_iter().map(Some).collect();
    let mut blocks: Vec<NewsBlock> = Vec::new();
    let mut md_parts: Vec<String> = Vec::new();
    let mut rest = text;

    while let Some((before_raw, after_prefix)) = rest.split_once(IMG_SENTINEL_PREFIX) {
        let before = before_raw.trim();
        if !before.is_empty() {
            let md = prepare_markdown(before);
            if !md.trim().is_empty() {
                md_parts.push(md.clone());
                blocks.push(NewsBlock::Markdown(md));
            }
        }
        let Some((idx_str, after_suffix)) = after_prefix.split_once(IMG_SENTINEL_SUFFIX) else {
            break;
        };
        if let Ok(idx) = idx_str.parse::<usize>()
            && let Some(slot) = media_slots.get_mut(idx).and_then(Option::take)
        {
            blocks.push(slot.into_block());
        }
        rest = after_suffix;
    }

    let tail = rest.trim();
    if !tail.is_empty() {
        let md = prepare_markdown(tail);
        if !md.trim().is_empty() {
            md_parts.push(md.clone());
            blocks.push(NewsBlock::Markdown(md));
        }
    }

    (blocks, md_parts.join("\n\n"))
}

/// Produce a clean single-line plain-text summary from Markdown for list cards.
pub fn plain_excerpt(markdown: &str, max_chars: usize) -> String {
    let mut cleaned = if let Some(re) = RE_MD_LINK.as_ref() {
        re.replace_all(markdown, "$1").into_owned()
    } else {
        markdown.to_string()
    };
    cleaned = cleaned.replace(['#', '*', '`', '>'], " ");
    let mut out = String::new();
    for word in cleaned.split_whitespace() {
        if word == "---"
            || word == "-"
            || word.starts_with("http://")
            || word.starts_with("https://")
        {
            continue;
        }
        if !out.is_empty() {
            if out.chars().count() + 1 + word.chars().count() > max_chars {
                out.push('…');
                break;
            }
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn prepare_steam_news_caches_headings_and_read_minutes() {
        let raw = "[h1]Patch Highlights[/h1]\n\nAdded offline support and faster startup.\n\n[h2]Bug Fixes[/h2]\n\nFixed minor layout glitch.";
        let first = prepare_steam_news_cached(raw);
        let second = prepare_steam_news_cached(raw);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.headings.len(), 2);
        assert_eq!(first.headings[0].text, "Patch Highlights");
        assert_eq!(first.headings[1].text, "Bug Fixes");
        assert!(first.read_minutes >= 1);
    }
}

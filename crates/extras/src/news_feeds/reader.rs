//! On-demand pure-Rust Reader Mode for RSS articles whose feed only ships a
//! short summary. Uses a bounded single-pass HTML scanner to strip scripts,
//! navigation, and site chrome (follow/social/share widgets, author bios,
//! newsletters, sign-in prompts, tags, likes, related cards, comments, ads),
//! preserves normalized editorial images and embedded videos (YouTube / HTML5
//! MP4/WebM), deduplicates the article title and duplicate gallery copies,
//! caches for 7 days, and falls back gracefully to sanitized RSS HTML on HTTP
//! errors or paywalls.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use url::Url;

use super::{decode_entities, download_text_bounded, is_http_url, strip_tags_plain, url_hash};
use crate::util::{cache_dir, cache_read, cache_write};

/// Cached Reader Mode articles stay valid for 7 days.
const ARTICLE_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Per-article HTTP timeout.
const ARTICLE_TIMEOUT: Duration = Duration::from_secs(15);
/// Hard byte cap per HTML page fetched for Reader Mode.
const MAX_ARTICLE_BYTES: usize = 1_500_000;
/// If the RSS feed already provides at least this many characters of plain
/// prose, skip fetching the web page entirely.
const RICH_RSS_CHARS: usize = 600;
/// Minimum extracted prose characters required to prefer Reader Mode output
/// over the RSS summary.
const MIN_EXTRACTED_CHARS: usize = 220;
/// Maximum inline media items (images + videos) retained per article.
const MAX_INLINE_MEDIA: usize = 20;
/// Minimum explicit pixel dimension for an editorial image (smaller ones are
/// icons, badges, or tracking pixels).
const MIN_EDITORIAL_IMAGE_PX: u32 = 80;
/// Cache filename suffix bumped whenever extraction rules change so older
/// cached scrapes re-extract automatically.
const CACHE_VERSION: &str = "v3";

/// Resolved article HTML ready for Irori's native `rich_text` renderer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArticleContent {
    pub body_html: String,
    pub image_url: Option<String>,
    pub used_reader_mode: bool,
}

fn article_cache_path(url: &str) -> PathBuf {
    cache_dir("news")
        .join("articles")
        .join(format!("{}-{CACHE_VERSION}.json", url_hash(url)))
}

/// Fetch readable article HTML for `url` on demand, returning cached or
/// sanitized RSS fallback content whenever the feed already has full text or
/// the publisher blocks scraping.
pub async fn fetch_reader_article(
    url: &str,
    article_title: &str,
    fallback_html: &str,
    fallback_image: Option<&str>,
) -> ArticleContent {
    let base = is_http_url(url).then_some(url);
    let clean_fallback = sanitize_article_html_with_base(fallback_html, Some(article_title), base);
    let fallback = ArticleContent {
        body_html: clean_fallback,
        image_url: fallback_image.map(str::to_string),
        used_reader_mode: false,
    };

    if strip_tags_plain(&fallback.body_html).chars().count() >= RICH_RSS_CHARS || !is_http_url(url)
    {
        return fallback;
    }

    let path = article_cache_path(url);
    if let Some(cached) = cache_read::<ArticleContent>(&path, ARTICLE_TTL).await {
        return cached;
    }

    let Ok(page_html) = download_text_bounded(url, ARTICLE_TIMEOUT, MAX_ARTICLE_BYTES).await else {
        return fallback;
    };

    let Some((extracted_html, og_image)) =
        extract_readable_html(&page_html, Some(article_title), base)
    else {
        return fallback;
    };

    let content = ArticleContent {
        body_html: extracted_html,
        image_url: fallback.image_url.or(og_image),
        used_reader_mode: true,
    };
    let _ = cache_write(&path, &content).await;
    content
}

static RE_OG_IMAGE_A: Lazy<Option<Regex>> = Lazy::new(|| {
    Regex::new(
        r#"(?is)<meta\b[^>]*\b(?:property|name)\s*=\s*["']og:image["'][^>]*\bcontent\s*=\s*["'](https?://[^"']+)["']"#,
    )
    .ok()
});
static RE_OG_IMAGE_B: Lazy<Option<Regex>> = Lazy::new(|| {
    Regex::new(
        r#"(?is)<meta\b[^>]*\bcontent\s*=\s*["'](https?://[^"']+)["'][^>]*\b(?:property|name)\s*=\s*["']og:image["']"#,
    )
    .ok()
});
static RE_HEADING_TAG: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)<h([12])\b[^>]*>(.*?)</h[12]>").ok());
static RE_LEAF_BLOCK: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)<(p|div|span|a|li)\b[^>]*>([^<]*)</(?:p|div|span|a|li)>").ok());
static RE_PLAIN_TAGS_BLOCK: Lazy<Option<Regex>> = Lazy::new(|| {
    Regex::new(r"(?is)<(p|div|span)\b[^>]*>\s*tags\s*:\s*(.*?)</(?:p|div|span)>").ok()
});
static RE_ANCHOR_TAG: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"(?is)<a\b[^>]*>.*?</a>").ok());

/// Extract clean `<article>` or `<main>` HTML and optional `og:image` from raw
/// HTML without spawning any web engine.
pub(crate) fn extract_readable_html(
    page_html: &str,
    article_title: Option<&str>,
    base_url: Option<&str>,
) -> Option<(String, Option<String>)> {
    let og_image = RE_OG_IMAGE_A
        .as_ref()
        .and_then(|re| re.captures(page_html))
        .or_else(|| RE_OG_IMAGE_B.as_ref().and_then(|re| re.captures(page_html)))
        .and_then(|c| c.get(1))
        .map(|m| decode_entities(m.as_str()))
        .filter(|u| is_http_url(u));

    let raw_fragment = extract_best_container(page_html, "article")
        .or_else(|| extract_best_container(page_html, "main"))?;

    let cleaned = sanitize_article_html_with_base(raw_fragment, article_title, base_url);
    let plain_len = strip_tags_plain(&cleaned).chars().count();
    if plain_len < MIN_EXTRACTED_CHARS {
        return None;
    }
    Some((cleaned, og_image))
}

/// Strip boilerplate chrome, tags/likes blocks, duplicate title headings, and
/// stray UI micro-copy from article or RSS HTML while preserving normalized
/// editorial images and embedded videos.
pub fn sanitize_article_html(html: &str, article_title: Option<&str>) -> String {
    sanitize_article_html_with_base(html, article_title, None)
}

/// Like [`sanitize_article_html`], also resolving relative media URLs against
/// `base_url` when available.
pub fn sanitize_article_html_with_base(
    html: &str,
    article_title: Option<&str>,
    base_url: Option<&str>,
) -> String {
    let scrubbed = scrub_html_fragment(html, base_url);
    let deduped = match article_title {
        Some(title) if !title.trim().is_empty() => strip_duplicate_title(&scrubbed, title),
        _ => scrubbed,
    };
    let no_tags = strip_plain_tags_blocks(&deduped);
    strip_ui_micro_copy(&no_tags).trim().to_string()
}

/// Locate the `<target>` block (`article` or `main`) with the richest visible
/// text using balanced tag nesting so nested `<article>` cards don't truncate
/// the outer article.
fn extract_best_container<'a>(html: &'a str, target: &str) -> Option<&'a str> {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut best: Option<(&'a str, usize)> = None;
    let mut stack: Vec<usize> = Vec::new();

    while i < len {
        let Some(rel) = html[i..].find('<') else {
            break;
        };
        let tag_start = i + rel;
        let rest = &html[tag_start..];
        if rest.starts_with("<!--") {
            i = rest.find("-->").map_or(len, |e| tag_start + e + 3);
            continue;
        }
        let Some(tag_end) = find_tag_end(html, tag_start) else {
            break;
        };
        let raw_tag = &html[tag_start + 1..tag_end];
        let next_i = tag_end + 1;

        if let Some((closing, name, _, self_closing)) = parse_tag_head(raw_tag) {
            if !closing && is_raw_text_tag(&name) && !self_closing {
                i = skip_until_close(html, next_i, &name);
                continue;
            }
            if name == target {
                if !closing && !self_closing {
                    stack.push(next_i);
                } else if closing && let Some(content_start) = stack.pop() {
                    let fragment = &html[content_start..tag_start];
                    let score = strip_tags_plain(fragment).len();
                    if best.is_none_or(|(_, best_score)| score > best_score) {
                        best = Some((fragment, score));
                    }
                }
            }
        }
        i = next_i;
    }

    best.map(|(frag, _)| frag)
}

#[derive(Default)]
struct PendingVideo {
    stream_url: Option<String>,
    stream_is_mp4: bool,
    poster_url: Option<String>,
    depth: usize,
}

/// Single-pass balanced-tag scrubber removing boilerplate containers, hidden
/// blocks, tags/likes chrome, and interactive elements while preserving
/// normalized editorial images, YouTube embeds, and direct HTML5 videos.
fn scrub_html_fragment(html: &str, base_url: Option<&str>) -> String {
    let base = base_url.and_then(|u| Url::parse(u).ok());
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    let mut skipping: Option<(String, usize)> = None;
    let mut in_video: Option<PendingVideo> = None;
    let mut seen_media: HashSet<String> = HashSet::new();
    let mut media_count: usize = 0;

    while i < len {
        let Some(rel) = html[i..].find('<') else {
            if skipping.is_none() && in_video.is_none() {
                out.push_str(&html[i..]);
            }
            break;
        };
        let tag_start = i + rel;
        if skipping.is_none() && in_video.is_none() && tag_start > i {
            out.push_str(&html[i..tag_start]);
        }

        let rest = &html[tag_start..];
        if rest.starts_with("<!--") {
            i = rest.find("-->").map_or(len, |e| tag_start + e + 3);
            continue;
        }

        let Some(tag_end) = find_tag_end(html, tag_start) else {
            if skipping.is_none() && in_video.is_none() {
                out.push_str(rest);
            }
            break;
        };
        let raw_tag = &html[tag_start + 1..tag_end];
        let next_i = tag_end + 1;

        let Some((closing, name, attrs, self_closing)) = parse_tag_head(raw_tag) else {
            if skipping.is_none() && in_video.is_none() {
                out.push_str(&html[tag_start..next_i]);
            }
            i = next_i;
            continue;
        };

        if !closing && is_raw_text_tag(&name) && !self_closing {
            i = skip_until_close(html, next_i, &name);
            continue;
        }

        if let Some((ref skip_tag, ref mut depth)) = skipping {
            if name == *skip_tag {
                if closing {
                    *depth = depth.saturating_sub(1);
                    if *depth == 0 {
                        skipping = None;
                    }
                } else if !self_closing && !is_void_tag(&name) {
                    *depth += 1;
                }
            }
            i = next_i;
            continue;
        }

        if let Some(ref mut pending) = in_video {
            if name == "video" {
                if closing {
                    pending.depth = pending.depth.saturating_sub(1);
                    if pending.depth == 0
                        && let Some(done) = in_video.take()
                    {
                        emit_video_tag(done, &mut seen_media, &mut media_count, &mut out);
                    }
                } else if !self_closing {
                    pending.depth += 1;
                }
            } else if !closing && name == "source" {
                let parsed = parse_attrs(attrs);
                consider_video_source(pending, &parsed, base.as_ref());
            }
            i = next_i;
            continue;
        }

        // Transparent wrapper `<picture>`: keep its inner `<img>` and drop `<source>`.
        if name == "picture" {
            i = next_i;
            continue;
        }

        if is_dropped_void_tag(&name) {
            i = next_i;
            continue;
        }

        if closing {
            if !is_always_skipped_container(&name) && name != "video" {
                out.push_str(&html[tag_start..next_i]);
            }
            i = next_i;
            continue;
        }

        let parsed_attrs = parse_attrs(attrs);

        if should_skip_by_parsed_attrs(&name, &parsed_attrs) {
            if !self_closing && !is_void_tag(&name) {
                skipping = Some((name, 1));
            }
            i = next_i;
            continue;
        }

        if name == "img" {
            if let Some(clean_img) = sanitize_img_tag(
                &parsed_attrs,
                base.as_ref(),
                &mut seen_media,
                &mut media_count,
            ) {
                out.push_str(&clean_img);
            }
            i = next_i;
            continue;
        }

        if let Some(video_id) = extract_youtube_id_from_tag(&name, &parsed_attrs) {
            if media_count < MAX_INLINE_MEDIA && seen_media.insert(format!("yt:{video_id}")) {
                out.push_str(&format!(
                    r#"<iframe src="https://www.youtube.com/embed/{video_id}"></iframe>"#
                ));
                media_count += 1;
            }
            if !self_closing && !is_void_tag(&name) {
                skipping = Some((name, 1));
            }
            i = next_i;
            continue;
        }

        if name == "video" {
            let mut pending = PendingVideo {
                depth: 1,
                ..PendingVideo::default()
            };
            pending.poster_url = attr_value(&parsed_attrs, "poster")
                .or_else(|| attr_value(&parsed_attrs, "data-poster"))
                .and_then(|u| resolve_media_url(u, base.as_ref()))
                .filter(|u| is_editorial_image_url(u));
            consider_video_source(&mut pending, &parsed_attrs, base.as_ref());
            if self_closing {
                emit_video_tag(pending, &mut seen_media, &mut media_count, &mut out);
            } else {
                in_video = Some(pending);
            }
            i = next_i;
            continue;
        }

        if is_always_skipped_container(&name) {
            if !self_closing && !is_void_tag(&name) {
                skipping = Some((name, 1));
            }
            i = next_i;
            continue;
        }

        out.push_str(&html[tag_start..next_i]);
        i = next_i;
    }

    if let Some(done) = in_video.take() {
        emit_video_tag(done, &mut seen_media, &mut media_count, &mut out);
    }

    out
}

fn find_tag_end(html: &str, tag_start: usize) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut i = tag_start + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'>' => return Some(i),
                _ => {}
            },
        }
        i += 1;
    }
    None
}

fn parse_tag_head(raw: &str) -> Option<(bool, String, &str, bool)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
        return None;
    }
    let (closing, rest) = match trimmed.strip_prefix('/') {
        Some(r) => (true, r.trim_start()),
        None => (false, trimmed),
    };
    let name_end = rest
        .find(|c: char| c.is_ascii_whitespace() || c == '/')
        .unwrap_or(rest.len());
    let name = &rest[..name_end];
    if name.is_empty() || !name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let self_closing = !closing && trimmed.ends_with('/');
    let mut attrs = &rest[name_end..];
    if self_closing && let Some(stripped) = attrs.strip_suffix('/') {
        attrs = stripped;
    }
    Some((closing, name.to_ascii_lowercase(), attrs, self_closing))
}

fn skip_until_close(html: &str, start: usize, tag_name: &str) -> usize {
    let lower = html[start..].to_ascii_lowercase();
    let needle = format!("</{tag_name}");
    let mut offset = 0;
    while let Some(pos) = lower[offset..].find(&needle) {
        let abs = offset + pos;
        let after = abs + needle.len();
        if let Some(gt) = lower[after..].find('>') {
            let between = lower[after..after + gt].trim();
            if between.is_empty() {
                return start + after + gt + 1;
            }
        }
        offset = after;
    }
    html.len()
}

fn is_raw_text_tag(name: &str) -> bool {
    matches!(
        name,
        "script" | "style" | "noscript" | "template" | "textarea"
    )
}

fn is_void_tag(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_dropped_void_tag(name: &str) -> bool {
    matches!(
        name,
        "source" | "input" | "track" | "embed" | "param" | "meta" | "link"
    )
}

fn is_always_skipped_container(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "style"
            | "noscript"
            | "svg"
            | "nav"
            | "aside"
            | "footer"
            | "header"
            | "form"
            | "iframe"
            | "button"
            | "select"
            | "textarea"
            | "dialog"
            | "template"
            | "audio"
            | "canvas"
            | "object"
            | "menu"
            | "fieldset"
            | "figcaption"
    )
}

fn attr_value<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
}

fn escape_html_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Resolve an absolute, protocol-relative, or path-relative media URL into a
/// clean `http://` or `https://` URL.
fn resolve_media_url(raw: &str, base: Option<&Url>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("javascript:")
        || lower.starts_with("about:")
    {
        return None;
    }
    if is_http_url(trimmed) {
        return Some(trimmed.to_string());
    }
    if trimmed.starts_with("//") {
        let candidate = format!("https:{trimmed}");
        return is_http_url(&candidate).then_some(candidate);
    }
    let joined = base?.join(trimmed).ok()?.to_string();
    is_http_url(&joined).then_some(joined)
}

/// Canonical deduplication key (`host + path` lowercased, without resize query
/// parameters) so thumbnail and full-size copies of the same image collapse.
fn canonical_media_key(url: &str) -> String {
    if let Ok(parsed) = Url::parse(url)
        && let Some(host) = parsed.host_str()
    {
        return format!(
            "{}{}",
            host.to_ascii_lowercase(),
            parsed.path().to_ascii_lowercase()
        );
    }
    url.split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase()
}

/// Pick the widest candidate URL from an HTML `srcset` / `data-srcset` list.
fn pick_largest_srcset(srcset: &str, base: Option<&Url>) -> Option<String> {
    let mut best: Option<(u32, String)> = None;
    for entry in srcset.split(',') {
        let mut parts = entry.split_whitespace();
        let Some(raw_url) = parts.next() else {
            continue;
        };
        let Some(resolved) = resolve_media_url(raw_url, base) else {
            continue;
        };
        let score = parts
            .next()
            .and_then(|desc| {
                let d = desc.to_ascii_lowercase();
                if let Some(w) = d.strip_suffix('w') {
                    w.parse::<u32>().ok()
                } else if let Some(x) = d.strip_suffix('x') {
                    x.parse::<f32>().ok().map(|v| (v * 1000.0) as u32)
                } else {
                    None
                }
            })
            .unwrap_or(1);
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, resolved));
        }
    }
    best.map(|(_, url)| url)
}

fn is_editorial_image_url(url: &str) -> bool {
    if !is_http_url(url) {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or("");
    if path.ends_with(".svg")
        || path.ends_with(".ico")
        || path.ends_with(".mp4")
        || path.ends_with(".webm")
        || path.ends_with(".gifv")
    {
        return false;
    }
    const NON_EDITORIAL_URL_PARTS: &[&str] = &[
        "/network-icons/",
        "/avatars/",
        "/author_pictures/",
        "preferred-source",
        "preferred_source",
        "pixel.gif",
        "spacer.gif",
        "1x1.",
        "gravatar.com/avatar",
    ];
    !NON_EDITORIAL_URL_PARTS.iter().any(|p| lower.contains(p))
}

fn parse_px_dim(raw: &str) -> Option<u32> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.ends_with('%') {
        return None;
    }
    trimmed
        .strip_suffix("px")
        .unwrap_or(&trimmed)
        .trim()
        .parse::<u32>()
        .ok()
}

fn is_non_editorial_img_attrs(attrs: &[(String, String)]) -> bool {
    let mut width_px = None;
    let mut height_px = None;
    for (key, value) in attrs {
        let lower = value.to_ascii_lowercase();
        match key.as_str() {
            "width" => width_px = parse_px_dim(&lower),
            "height" => height_px = parse_px_dim(&lower),
            "class" | "id" => {
                const IMG_NOISE_SUBSTRINGS: &[&str] = &[
                    "u-photo",
                    "author-image",
                    "author-photo",
                    "author-avatar",
                    "profile-pic",
                    "preferred-source",
                    "preferred_source",
                    "network-icon",
                    "video-facade__image",
                ];
                if IMG_NOISE_SUBSTRINGS.iter().any(|p| lower.contains(p)) {
                    return true;
                }
                for item in lower.split_whitespace() {
                    if item.split(['-', '_', ':']).any(|tok| {
                        matches!(
                            tok,
                            "avatar" | "emoji" | "smiley" | "icon" | "beacon" | "pixel" | "spacer"
                        )
                    }) {
                        return true;
                    }
                }
            }
            "alt" => {
                let trimmed = lower.trim();
                if trimmed == "author picture"
                    || trimmed == "author avatar"
                    || trimmed.ends_with(" avatar")
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    if width_px.is_some_and(|w| w > 0 && w < MIN_EDITORIAL_IMAGE_PX)
        || height_px.is_some_and(|h| h > 0 && h < MIN_EDITORIAL_IMAGE_PX)
    {
        return true;
    }
    // Small square avatars (e.g. 96x96 author thumbnails).
    if let (Some(w), Some(h)) = (width_px, height_px)
        && w == h
        && w <= 96
    {
        return true;
    }
    false
}

fn sanitize_img_tag(
    attrs: &[(String, String)],
    base: Option<&Url>,
    seen_media: &mut HashSet<String>,
    media_count: &mut usize,
) -> Option<String> {
    if *media_count >= MAX_INLINE_MEDIA || is_non_editorial_img_attrs(attrs) {
        return None;
    }
    let resolved = [
        "data-img-url",
        "data-src",
        "data-lazy-src",
        "data-original",
        "data-full-src",
        "src",
    ]
    .into_iter()
    .find_map(|key| attr_value(attrs, key).and_then(|v| resolve_media_url(v, base)))
    .or_else(|| {
        attr_value(attrs, "data-srcset")
            .or_else(|| attr_value(attrs, "srcset"))
            .and_then(|s| pick_largest_srcset(s, base))
    })?;
    if !is_editorial_image_url(&resolved) {
        return None;
    }
    let key = format!("img:{}", canonical_media_key(&resolved));
    if !seen_media.insert(key) {
        return None;
    }
    *media_count += 1;
    Some(format!(r#"<img src="{}">"#, escape_html_attr(&resolved)))
}

fn is_valid_youtube_id(id: &str, strict_len: bool) -> bool {
    let len_ok = if strict_len {
        id.len() == 11
    } else {
        (6..=20).contains(&id.len())
    };
    len_ok
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Extract a YouTube video ID from standard embed, watch, shorts, or `youtu.be` URLs.
fn extract_youtube_video_id(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    let normalized = if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else {
        trimmed.to_string()
    };
    let parsed = Url::parse(&normalized).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let path = parsed.path().trim_matches('/');

    let candidate = if host == "youtu.be" || host.ends_with(".youtu.be") {
        path.split('/').next().map(str::to_string)
    } else if host == "youtube.com"
        || host.ends_with(".youtube.com")
        || host == "youtube-nocookie.com"
        || host.ends_with(".youtube-nocookie.com")
    {
        if let Some(rest) = path
            .strip_prefix("embed/")
            .or_else(|| path.strip_prefix("shorts/"))
            .or_else(|| path.strip_prefix("v/"))
        {
            rest.split('/').next().map(str::to_string)
        } else if path == "watch" {
            parsed
                .query_pairs()
                .find(|(k, _)| k == "v")
                .map(|(_, v)| v.into_owned())
        } else {
            None
        }
    } else {
        None
    }?;

    is_valid_youtube_id(&candidate, false).then_some(candidate)
}

/// Recognize YouTube `<iframe>` embeds and common editorial facade wrappers
/// (GamingOnLinux `data-video-id`, PCGamesN `div.youtube[data-embed]`,
/// Eurogamer/RPS `a[data-platform=youtube]`).
fn extract_youtube_id_from_tag(tag_name: &str, attrs: &[(String, String)]) -> Option<String> {
    if tag_name == "iframe" {
        return attr_value(attrs, "src")
            .or_else(|| attr_value(attrs, "data-src"))
            .and_then(extract_youtube_video_id);
    }

    if tag_name == "a" {
        let is_facade = attr_value(attrs, "data-platform")
            .is_some_and(|p| p.eq_ignore_ascii_case("youtube"))
            || attr_value(attrs, "class")
                .is_some_and(|c| c.to_ascii_lowercase().contains("video-facade"));
        if is_facade {
            return attr_value(attrs, "href").and_then(extract_youtube_video_id);
        }
        return None;
    }

    if !matches!(tag_name, "div" | "figure" | "section" | "lite-youtube") {
        return None;
    }

    let mentions_youtube = tag_name == "lite-youtube"
        || attrs
            .iter()
            .any(|(_, v)| v.to_ascii_lowercase().contains("youtube"));

    if let Some(vid) = attr_value(attrs, "data-video-id").or_else(|| attr_value(attrs, "videoid")) {
        if let Some(id) = extract_youtube_video_id(vid) {
            return Some(id);
        }
        if mentions_youtube && is_valid_youtube_id(vid, true) {
            return Some(vid.to_string());
        }
    }

    if mentions_youtube && let Some(embed) = attr_value(attrs, "data-embed") {
        if let Some(id) = extract_youtube_video_id(embed) {
            return Some(id);
        }
        if is_valid_youtube_id(embed, true) {
            return Some(embed.to_string());
        }
    }

    None
}

fn is_direct_video_stream(url: &str, mime: Option<&str>) -> Option<bool> {
    if !url.starts_with("https://") {
        return None;
    }
    let lower_mime = mime.map(str::to_ascii_lowercase);
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if path.ends_with(".mp4") || lower_mime.as_deref() == Some("video/mp4") {
        return Some(true);
    }
    if path.ends_with(".webm") || lower_mime.as_deref() == Some("video/webm") {
        return Some(false);
    }
    None
}

fn consider_video_source(
    pending: &mut PendingVideo,
    attrs: &[(String, String)],
    base: Option<&Url>,
) {
    let mime = attr_value(attrs, "type");
    let Some(resolved) = attr_value(attrs, "src")
        .or_else(|| attr_value(attrs, "data-src"))
        .and_then(|u| resolve_media_url(u, base))
    else {
        return;
    };
    let Some(is_mp4) = is_direct_video_stream(&resolved, mime) else {
        return;
    };
    if pending.stream_url.is_none() || (!pending.stream_is_mp4 && is_mp4) {
        pending.stream_url = Some(resolved);
        pending.stream_is_mp4 = is_mp4;
    }
}

fn emit_video_tag(
    pending: PendingVideo,
    seen_media: &mut HashSet<String>,
    media_count: &mut usize,
    out: &mut String,
) {
    let Some(stream) = pending.stream_url else {
        return;
    };
    if *media_count >= MAX_INLINE_MEDIA {
        return;
    }
    let key = format!("vid:{}", canonical_media_key(&stream));
    if !seen_media.insert(key) {
        return;
    }
    *media_count += 1;
    out.push_str(r#"<video src=""#);
    out.push_str(&escape_html_attr(&stream));
    out.push('"');
    if let Some(poster) = pending.poster_url {
        out.push_str(r#" poster=""#);
        out.push_str(&escape_html_attr(&poster));
        out.push('"');
    }
    out.push_str("></video>");
}

fn should_skip_by_parsed_attrs(tag_name: &str, attrs: &[(String, String)]) -> bool {
    if attrs.is_empty() {
        return false;
    }

    // Never strip a container explicitly marked as the primary article body.
    let is_article_body = attrs.iter().any(|(k, v)| {
        matches!(k.as_str(), "class" | "id" | "data-testid") && is_protected_body_marker(v)
    });

    for (key, value) in attrs {
        let lower_val = value.to_ascii_lowercase();
        match key.as_str() {
            "hidden" => return true,
            "aria-hidden" if lower_val.trim() == "true" => return true,
            "style" => {
                let compact: String = lower_val.chars().filter(|c| !c.is_whitespace()).collect();
                if compact.contains("display:none") || compact.contains("visibility:hidden") {
                    return true;
                }
            }
            "role" => {
                let role = lower_val.trim();
                if matches!(
                    role,
                    "navigation"
                        | "complementary"
                        | "banner"
                        | "contentinfo"
                        | "dialog"
                        | "alertdialog"
                        | "alert"
                        | "status"
                        | "toolbar"
                        | "search"
                        | "menu"
                        | "menubar"
                        | "tablist"
                        | "form"
                ) {
                    return true;
                }
            }
            "aria-label" if !is_article_body && matches_chrome_phrase(&lower_val) => return true,
            "class" | "id" | "data-testid" | "data-component" | "data-module"
                if !is_article_body
                    && !matches!(tag_name, "article" | "main")
                    && matches_boilerplate_identifier(&lower_val) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn is_protected_body_marker(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    const PROTECTED: &[&str] = &[
        "article-body",
        "article_body",
        "article-content",
        "article_content",
        "post-body",
        "post-content",
        "entry-content",
        "story-body",
        "content-body",
        "content-block-regular",
    ];
    PROTECTED.iter().any(|p| lower.contains(p))
}

fn matches_chrome_phrase(lower: &str) -> bool {
    const PHRASES: &[&str] = &[
        "follow",
        "share",
        "social",
        "sign in",
        "log in",
        "newsletter",
        "subscribe",
        "advertisement",
        "related",
        "comment",
        "bookmark",
        "copy link",
        "breadcrumb",
        "google news",
        "thread",
    ];
    PHRASES.iter().any(|p| lower.contains(p))
}

fn matches_boilerplate_identifier(lower: &str) -> bool {
    const SUBSTRINGS: &[&str] = &[
        "author-bio",
        "author_bio",
        "authorbio",
        "author-card",
        "author-box",
        "author-info",
        "author-profile",
        "writer-bio",
        "bio-box",
        "heading_meta",
        "heading-meta",
        "article-meta",
        "post-meta",
        "entry-meta",
        "w-author",
        "copy-link",
        "copylink",
        "google-news",
        "googlenews",
        "preferred-source",
        "sign-in",
        "signin",
        "sign-up",
        "signup",
        "log-in",
        "login",
        "read-next",
        "readnext",
        "more-from",
        "up-next",
        "see-also",
        "further-reading",
        "ad-slot",
        "ad-unit",
        "ad-container",
        "ad-wrapper",
        "ad-banner",
        "ad-box",
        "adsbox",
        "google-ad",
        "ai-summary",
        "summary-box",
        "link-card",
        "inline-card",
        "tag-list",
        "tags-list",
        "tag-links",
        "tags-links",
        "article-tags",
        "post-tags",
        "entry-tags",
        "story-tags",
        "topic-tags",
        "category-tags",
        "article-categories",
        "post-categories",
        "cat-links",
        "search-tags",
        "article-likes",
        "article_likes",
        "post-likes",
        "post_likes",
        "who-likes",
        "like-button",
        "like-count",
        "like-widget",
        "bottom-meta",
        "reaction-bar",
        "reactions-bar",
        "upvote",
        "gallery-thumbnails",
        "gallery-thumbnail",
        "gallery_thumbnails",
        "carousel-fullscreen",
        "gallery-fullscreen",
        "lightbox",
        "body-img-caption",
        "img-caption",
        "image-caption",
        "image-credit",
        "photo-credit",
        "media-credit",
        "hidden-message",
        "hidden_message",
        "top-articles",
        "top_articles",
        "top-missed",
        "popular-articles",
        "rules-reminder",
        "rules_reminder",
        "adsbygoogle",
        "table-of-contents",
        "member-gate",
        "account-gate",
        "commerce-widget",
        "price-widget",
        "deal-box",
        "promo-box",
        "promo-banner",
    ];
    if SUBSTRINGS.iter().any(|p| lower.contains(p)) {
        return true;
    }

    // Check individual whitespace-separated class/id items, splitting each item
    // into hyphen/underscore tokens so modifier classes like `has-sidebar` or
    // `no-comments` never drop the article wrapper.
    for item in lower.split_whitespace() {
        let tokens: Vec<&str> = item
            .split(['-', '_', ':'])
            .filter(|t| !t.is_empty())
            .collect();
        for (idx, &tok) in tokens.iter().enumerate() {
            let preceded_by_modifier = idx > 0
                && matches!(
                    tokens.get(idx - 1).copied(),
                    Some("has" | "no" | "with" | "without" | "is" | "non")
                );
            if preceded_by_modifier {
                continue;
            }
            if matches!(
                tok,
                "follow"
                    | "followed"
                    | "following"
                    | "social"
                    | "socials"
                    | "share"
                    | "sharing"
                    | "bookmark"
                    | "clipboard"
                    | "byline"
                    | "bio"
                    | "newsletter"
                    | "subscribe"
                    | "subscription"
                    | "paywall"
                    | "related"
                    | "recommended"
                    | "recirc"
                    | "trending"
                    | "comments"
                    | "comment"
                    | "disqus"
                    | "conversation"
                    | "thread"
                    | "threads"
                    | "tags"
                    | "likes"
                    | "reactions"
                    | "outbrain"
                    | "taboola"
                    | "ad"
                    | "ads"
                    | "advert"
                    | "advertisement"
                    | "dfp"
                    | "sponsor"
                    | "sponsored"
                    | "affiliate"
                    | "promo"
                    | "toast"
                    | "snackbar"
                    | "modal"
                    | "popup"
                    | "cookie"
                    | "consent"
                    | "breadcrumb"
                    | "breadcrumbs"
                    | "sidebar"
                    | "nav"
                    | "footer"
                    | "header"
                    | "cta"
            ) {
                return true;
            }
        }
    }
    false
}

fn parse_attrs(raw: &str) -> Vec<(String, String)> {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut out = Vec::new();

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let key_start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        if i == key_start {
            i += 1;
            continue;
        }
        let key = raw[key_start..i].to_ascii_lowercase();
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < len && bytes[i] == b'=' {
            i += 1;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < len && matches!(bytes[i], b'"' | b'\'') {
                let quote = bytes[i];
                i += 1;
                let val_start = i;
                while i < len && bytes[i] != quote {
                    i += 1;
                }
                val = decode_entities(&raw[val_start..i]);
                if i < len {
                    i += 1;
                }
            } else {
                let val_start = i;
                while i < len && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                val = decode_entities(&raw[val_start..i]);
            }
        }
        out.push((key, val));
    }
    out
}

fn normalize_title(s: &str) -> String {
    decode_entities(s)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Remove a heading (`<h1>` or leading `<h2>`) that duplicates the article's
/// title already displayed in the reader header.
fn strip_duplicate_title(html: &str, article_title: &str) -> String {
    let wanted = normalize_title(article_title);
    if wanted.is_empty() {
        return html.to_string();
    }
    let Some(re) = RE_HEADING_TAG.as_ref() else {
        return html.to_string();
    };
    let mut removed = false;
    re.replace_all(html, |caps: &regex::Captures<'_>| {
        if removed {
            return caps.get(0).map_or("", |m| m.as_str()).to_string();
        }
        let heading_text = strip_tags_plain(caps.get(2).map_or("", |m| m.as_str()));
        let norm = normalize_title(&heading_text);
        let is_dup = !norm.is_empty()
            && (norm == wanted
                || (norm.len() >= 12 && (wanted.contains(&norm) || norm.contains(&wanted))));
        if is_dup {
            removed = true;
            String::new()
        } else {
            caps.get(0).map_or("", |m| m.as_str()).to_string()
        }
    })
    .into_owned()
}

/// Remove plain `<p>` / `<div>` / `<span>` blocks that contain only `Tags: ...`
/// link lists without relying on a specific CSS class name.
fn strip_plain_tags_blocks(html: &str) -> String {
    let Some(re) = RE_PLAIN_TAGS_BLOCK.as_ref() else {
        return html.to_string();
    };
    let Some(re_a) = RE_ANCHOR_TAG.as_ref() else {
        return html.to_string();
    };
    re.replace_all(html, |caps: &regex::Captures<'_>| {
        let full = caps.get(0).map_or("", |m| m.as_str());
        let inner = caps.get(2).map_or("", |m| m.as_str());
        let inner_lower = inner.to_ascii_lowercase();
        if inner_lower.contains("<div") || inner_lower.contains("<p") {
            return full.to_string();
        }
        let has_anchor = inner_lower.contains("<a");
        if has_anchor {
            let without_links = re_a.replace_all(inner, "");
            let leftover = strip_tags_plain(&without_links);
            if leftover.chars().all(|c| {
                c.is_whitespace() || matches!(c, ',' | ';' | '|' | '/' | '·' | '•' | '-' | '#')
            }) {
                return String::new();
            }
        } else {
            let plain = strip_tags_plain(inner);
            if !plain.is_empty()
                && plain.len() <= 120
                && !plain.contains(". ")
                && !plain.ends_with('.')
                && plain.contains(',')
            {
                return String::new();
            }
        }
        full.to_string()
    })
    .into_owned()
}

/// Remove isolated leaf tags containing only site UI micro-copy (e.g. Valnet /
/// Polygon follow, thread, clipboard, sign-in, or like counter strings).
fn strip_ui_micro_copy(html: &str) -> String {
    let Some(re) = RE_LEAF_BLOCK.as_ref() else {
        return html.to_string();
    };
    re.replace_all(html, |caps: &regex::Captures<'_>| {
        let text = decode_entities(caps.get(2).map_or("", |m| m.as_str()));
        let trimmed = text.trim().to_ascii_lowercase();
        let trimmed = trimmed.trim_end_matches(['.', '!', ':']);
        if is_ui_micro_copy(trimmed) {
            String::new()
        } else {
            caps.get(0).map_or("", |m| m.as_str()).to_string()
        }
    })
    .into_owned()
}

fn is_like_count_text(lower: &str) -> bool {
    let mut parts = lower.split_whitespace();
    let (Some(num), Some(word), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    if !matches!(word, "like" | "likes") {
        return false;
    }
    num.bytes().any(|b| b.is_ascii_digit())
        && num
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b',' | b'.' | b'k' | b'm' | b'+'))
}

fn is_ui_micro_copy(lower: &str) -> bool {
    matches!(
        lower,
        "follow"
            | "followed"
            | "following"
            | "unfollow"
            | "thread"
            | "threads"
            | "like"
            | "likes"
            | "link copied"
            | "link copied to clipboard"
            | "copy link"
            | "share"
            | "sign in"
            | "sign in to your account"
            | "sign up"
            | "log in"
            | "subscribe"
            | "advertisement"
            | "sponsored"
            | "close"
            | "skip to main content"
            | "follow us on google news"
            | "add as preferred source"
    ) || is_like_count_text(lower)
        || lower.starts_with("sign in to ")
        || lower.starts_with("add ") && lower.contains("preferred source")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_valnet_polygon_chrome_duplicate_title_and_keeps_editorial_images() {
        let title = "Hades II gets a massive new balance update on PC";
        let polygon_fixture = format!(
            r##"<!doctype html>
            <html>
              <head>
                <meta property="og:image" content="https://static.polygon.com/hero.jpg">
              </head>
              <body>
                <nav class="site-nav"><a href="/">Home</a></nav>
                <article class="w-article has-sidebar">
                  <div class="article-header">
                    <div class="heading_meta">
                      <span class="byline">By Jane Doe</span>
                      <div class="follow-wrapper">
                        <div class="follow-inner"><span>Follow</span><span>Followed</span></div>
                      </div>
                    </div>
                  </div>
                  <h1>{title}</h1>
                  <div class="w-social-share" role="toolbar">
                    <button>Share</button>
                    <span>Link copied to clipboard</span>
                    <a href="#comments" class="thread-link">Thread</a>
                  </div>
                  <div class="google-news-banner">
                    <p>Add Polygon as a preferred source on Google</p>
                  </div>
                  <div class="article-body">
                    <figure>
                      <picture><source srcset="https://static.polygon.com/a.webp"><img src="https://static.polygon.com/inline1.jpg" alt="Screenshot"></picture>
                      <figcaption>Image: Supergiant Games</figcaption>
                    </figure>
                    <p>Supergiant Games released a comprehensive patch for Hades II today, tuning weapon aspects, boon synergies, and late-game encounter pacing across both surface and underworld routes.</p>
                    <div class="ad-slot"><div class="ad-inner"><p>Advertisement</p></div></div>
                    <img src="https://static.polygon.com/inline2.png" alt="Boon screen" />
                    <h2>What changed in the underworld</h2>
                    <p>Players will notice faster dash recovery, reworked hammer upgrades for the Sister Blades, and smoother frame pacing on Steam Deck and desktop Linux setups running Proton.</p>
                    <div class="signin-prompt" aria-label="Sign in to comment">
                      <p>Sign in to your account to join the conversation.</p>
                    </div>
                    <p>Sign in to your account</p>
                    <div class="related-articles">
                      <h3>Related</h3>
                      <a href="https://example.com/other">Other guide</a>
                    </div>
                  </div>
                  <div class="author-bio">
                    <p>Jane Doe covers indie roguelikes and PC hardware.</p>
                  </div>
                  <section id="comments-section" class="comments">
                    <p>Leave a comment</p>
                  </section>
                </article>
              </body>
            </html>"##
        );

        let (cleaned, og) = extract_readable_html(
            &polygon_fixture,
            Some(title),
            Some("https://www.polygon.com/hades-2-patch/"),
        )
        .expect("should extract article prose");
        assert_eq!(og.as_deref(), Some("https://static.polygon.com/hero.jpg"));

        // Real prose, subheadings, and editorial images survive.
        assert!(cleaned.contains("Supergiant Games released a comprehensive patch"));
        assert!(cleaned.contains("What changed in the underworld"));
        assert!(cleaned.contains("smoother frame pacing on Steam Deck"));
        assert!(cleaned.contains(r#"<img src="https://static.polygon.com/inline1.jpg">"#));
        assert!(cleaned.contains(r#"<img src="https://static.polygon.com/inline2.png">"#));

        // Duplicate title, chrome, boilerplate, `<picture>` wrapper, and captions are gone.
        assert!(!cleaned.contains("<h1>"));
        assert!(!cleaned.contains("Follow"));
        assert!(!cleaned.contains("Followed"));
        assert!(!cleaned.contains("Link copied to clipboard"));
        assert!(!cleaned.contains("Thread"));
        assert!(!cleaned.contains("preferred source"));
        assert!(!cleaned.contains("Advertisement"));
        assert!(!cleaned.contains("Sign in to your account"));
        assert!(!cleaned.contains("Other guide"));
        assert!(!cleaned.contains("covers indie roguelikes"));
        assert!(!cleaned.contains("Leave a comment"));
        assert!(!cleaned.contains("<picture"));
        assert!(!cleaned.contains("<source"));
        assert!(!cleaned.contains("Image: Supergiant Games"));
    }

    #[test]
    fn preserves_article_inside_modifier_classes_like_has_sidebar_and_no_comments() {
        let html = r#"<html><body><main>
            <div class="layout-shell has-sidebar no-comments with-ads">
                <div class="article-body">
                    <p>First paragraph discussing native Vulkan shader pre-caching, frame pacing improvements, and controller latency reductions across modern Linux desktops and handhelds.</p>
                    <p>Second paragraph confirming that modifier classes on parent layout wrappers do not accidentally discard the main editorial text of the article.</p>
                </div>
            </div>
        </main></body></html>"#;

        let (cleaned, _) = extract_readable_html(html, Some("Vulkan update"), None)
            .expect("should extract content");
        assert!(cleaned.contains("First paragraph discussing native Vulkan"));
        assert!(cleaned.contains("Second paragraph confirming"));
    }

    #[test]
    fn sanitize_article_html_preserves_editorial_images_from_rss_fallback() {
        let rss_html = r#"<p><img src="https://cdn.example.com/pic.jpg" alt="pic">Check out the <a href="https://example.com/notes">full notes</a>.</p>"#;
        let clean = sanitize_article_html(rss_html, Some("Full notes"));
        assert!(clean.contains(r#"<img src="https://cdn.example.com/pic.jpg">"#));
        assert!(clean.contains("Check out the"));
        assert!(clean.contains("https://example.com/notes"));
    }

    #[test]
    fn strips_gamingonlinux_tags_likes_and_chrome_and_extracts_youtube_facade() {
        let html = r##"
            <div class="content">
                <p>The first Itch.io Showcase highlighted dozens of creative indie games with native Linux builds and Proton compatibility.</p>
                <div class="hidden_video" data-video-id="EkE3tqJoPKs" data-thumbnail-endpoint="https://www.gamingonlinux.com/includes/ajax/youtube_thumbnail.php">
                    <img alt="YouTube video preview" src="https://www.gamingonlinux.com/cache/youtube/EkE3tqJoPKs.jpg">
                    <button type="button" class="accept_video">Accept cookies and play this YouTube video</button>
                </div>
                <img src="/uploads/articles/indie-shot.webp" alt="Indie screenshot" width="800" height="450">
                <img class="u-photo" src="https://www.gamingonlinux.com/uploads/avatars/author_pictures/liam.jpg" alt="author picture">
                <img src="/templates/default/images/network-icons/bluesky.svg" alt="Bluesky">
                <img src="https://www.gamingonlinux.com/templates/default/images/logos/icon_deck1.webp" width="49" height="49" alt="Logo">
                <span class="hidden_message">Article taken from <a href="https://www.gamingonlinux.com/">GamingOnLinux.com.</a></span>
            </div>
            <div class="tags group">
                Tags: <a href="https://www.gamingonlinux.com/articles/category/event/">Event</a>,
                <a href="https://www.gamingonlinux.com/articles/category/indie-game/">Indie Game</a>
            </div>
            <div class="article_likes bottom-meta group">
                <span id="article-likes"><span class="who-likes"><a href="#">6 Likes</a></span></span>
            </div>
            <p>Tags: <a href="https://example.com/t/indie">Indie</a>, <a href="https://example.com/t/linux">Linux</a></p>
            <p>12 Likes</p>
            <div class="box info_box_top_articles-container">
                <strong>Some you may have missed</strong>
                <img src="https://www.gamingonlinux.com/uploads/articles/tagline_images/missed.webp" width="250" height="142">
            </div>
            <div class="box"><div class="body group rules-reminder">All posts need to follow our rules.</div></div>
        "##;

        let clean = sanitize_article_html_with_base(
            html,
            Some("Itch.io Showcase"),
            Some("https://www.gamingonlinux.com/2026/11/itch-showcase/"),
        );

        assert!(clean.contains("creative indie games"));
        assert!(
            clean.contains(r#"<iframe src="https://www.youtube.com/embed/EkE3tqJoPKs"></iframe>"#)
        );
        assert!(clean.contains(
            r#"<img src="https://www.gamingonlinux.com/uploads/articles/indie-shot.webp">"#
        ));

        // Duplicate preview image, avatars, SVGs, tiny icons, tags, likes, and footer chrome are gone.
        assert!(!clean.contains("cache/youtube/EkE3tqJoPKs.jpg"));
        assert!(!clean.contains("Accept cookies"));
        assert!(!clean.contains("author_pictures"));
        assert!(!clean.contains("bluesky.svg"));
        assert!(!clean.contains("icon_deck1.webp"));
        assert!(!clean.contains("Article taken from"));
        assert!(!clean.contains("Tags:"));
        assert!(!clean.contains("Indie Game"));
        assert!(!clean.contains("6 Likes"));
        assert!(!clean.contains("12 Likes"));
        assert!(!clean.contains("Some you may have missed"));
        assert!(!clean.contains("missed.webp"));
        assert!(!clean.contains("follow our rules"));
    }

    #[test]
    fn dedups_polygon_gallery_and_strips_captions_and_fullscreen_copies() {
        let html = r##"
            <div class="valnet-gallery images-count-2">
                <div class="w-gallery-carousel">
                    <section id="main-carousel-1" class="splide splide-gallery">
                        <ul class="splide__list">
                            <li class="splide__slide gallery-main-img"><figure><picture><source srcset="https://static0.polygonimages.com/v1.jpg?w=705"><img data-img-url="https://static0.polygonimages.com/v1.jpg?w=750" src="https://static0.polygonimages.com/v1.jpg?w=750"></picture><small class="body-img-caption">Image: Prime Video</small></figure></li>
                            <li class="splide__slide gallery-main-img"><figure><picture><img src="https://static0.polygonimages.com/v2.jpg?w=750"></picture><small class="body-img-caption">Image: Prime Video</small></figure></li>
                        </ul>
                    </section>
                    <section id="gallery-thumbnails-1" class="splide gallery-thumbnails">
                        <ul class="splide__list">
                            <li class="splide__slide"><img src="https://static0.polygonimages.com/v1.jpg?w=120"></li>
                            <li class="splide__slide"><img src="https://static0.polygonimages.com/v2.jpg?w=120"></li>
                        </ul>
                    </section>
                    <div class="w-gallery-carousel-fullscreen">
                        <ul class="splide__list">
                            <li class="splide__slide"><figure><img src="https://static0.polygonimages.com/v1.jpg?w=1600"><small class="body-img-caption">Image: Prime Video</small></figure></li>
                        </ul>
                    </div>
                </div>
            </div>
        "##;

        let clean = sanitize_article_html(html, None);
        assert_eq!(clean.matches("<img ").count(), 2);
        assert!(clean.contains("https://static0.polygonimages.com/v1.jpg?w=750"));
        assert!(clean.contains("https://static0.polygonimages.com/v2.jpg?w=750"));
        assert!(!clean.contains("Image: Prime Video"));
        assert!(!clean.contains("w=120"));
        assert!(!clean.contains("w=1600"));
    }

    #[test]
    fn extracts_eurogamer_pcgamesn_and_polygon_videos_without_ad_players() {
        let html = r##"
            <div class="video_wrapper youtube">
                <a class="video-facade full-size" data-platform="youtube" href="https://www.youtube.com/embed/zCY0C8tTddM?autoplay=1">
                    <img class="video-facade__image" src="https://i.ytimg.com/vi/zCY0C8tTddM/hqdefault.jpg">
                </a>
                <template><iframe src="https://www.youtube-nocookie.com/embed/zCY0C8tTddM?autoplay=1"></iframe></template>
            </div>
            <div class="youtube" data-embed="cNDX7cKgC-s" data-embed-type="standard">
                <img src="https://img.youtube.com/vi/cNDX7cKgC-s/sddefault.jpg" alt="YouTube Thumbnail">
            </div>
            <div class="w-adsninja-video-player">
                <video class="adsninja-video-player" poster="https://static0.polygonimages.com/poster.png" controls>
                    <source src="https://video.polygonimages.com/2026/11/clip.mp4" type="video/mp4">
                    Your browser does not support the video tag.
                </video>
            </div>
            <div class="snigel_ad advertising_slot_video_player_outstream">
                <video><source src="https://ads.example.com/ad.mp4" type="video/mp4"></video>
            </div>
        "##;

        let clean = sanitize_article_html(html, None);
        assert!(
            clean.contains(r#"<iframe src="https://www.youtube.com/embed/zCY0C8tTddM"></iframe>"#)
        );
        assert!(
            clean.contains(r#"<iframe src="https://www.youtube.com/embed/cNDX7cKgC-s"></iframe>"#)
        );
        assert!(clean.contains(
            r#"<video src="https://video.polygonimages.com/2026/11/clip.mp4" poster="https://static0.polygonimages.com/poster.png"></video>"#
        ));
        assert!(!clean.contains("hqdefault.jpg"));
        assert!(!clean.contains("sddefault.jpg"));
        assert!(!clean.contains("Your browser does not support"));
        assert!(!clean.contains("ads.example.com/ad.mp4"));
    }
}

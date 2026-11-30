//! On-demand pure-Rust Reader Mode for RSS articles whose feed only ships a
//! short summary. Uses a bounded single-pass HTML scanner to strip scripts,
//! navigation, inline images, and site chrome (follow/social/share widgets,
//! author bios, newsletters, sign-in prompts, related cards, comments, ads),
//! deduplicates the article title, caches for 7 days, and falls back gracefully
//! to sanitized RSS HTML on HTTP errors or paywalls.

use std::path::PathBuf;
use std::time::Duration;

use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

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
/// Cache filename suffix bumped whenever extraction rules tighten so older
/// cached scrapes re-extract automatically.
const CACHE_VERSION: &str = "v2";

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
    let clean_fallback = sanitize_article_html(fallback_html, Some(article_title));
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

    let Some((extracted_html, og_image)) = extract_readable_html(&page_html, Some(article_title))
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

/// Extract clean `<article>` or `<main>` HTML and optional `og:image` from raw
/// HTML without spawning any web engine.
pub(crate) fn extract_readable_html(
    page_html: &str,
    article_title: Option<&str>,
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

    let cleaned = sanitize_article_html(raw_fragment, article_title);
    let plain_len = strip_tags_plain(&cleaned).chars().count();
    if plain_len < MIN_EXTRACTED_CHARS {
        return None;
    }
    Some((cleaned, og_image))
}

/// Strip boilerplate chrome, inline `<img>` / media tags, duplicate title
/// headings, and stray UI micro-copy from article or RSS HTML.
pub fn sanitize_article_html(html: &str, article_title: Option<&str>) -> String {
    let scrubbed = scrub_html_fragment(html);
    let deduped = match article_title {
        Some(title) if !title.trim().is_empty() => strip_duplicate_title(&scrubbed, title),
        _ => scrubbed,
    };
    strip_ui_micro_copy(&deduped).trim().to_string()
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

/// Single-pass balanced-tag scrubber removing boilerplate containers, hidden
/// blocks, interactive elements, and inline `<img>` / media tags.
fn scrub_html_fragment(html: &str) -> String {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    let mut skipping: Option<(String, usize)> = None;

    while i < len {
        let Some(rel) = html[i..].find('<') else {
            if skipping.is_none() {
                out.push_str(&html[i..]);
            }
            break;
        };
        let tag_start = i + rel;
        if skipping.is_none() && tag_start > i {
            out.push_str(&html[i..tag_start]);
        }

        let rest = &html[tag_start..];
        if rest.starts_with("<!--") {
            i = rest.find("-->").map_or(len, |e| tag_start + e + 3);
            continue;
        }

        let Some(tag_end) = find_tag_end(html, tag_start) else {
            if skipping.is_none() {
                out.push_str(rest);
            }
            break;
        };
        let raw_tag = &html[tag_start + 1..tag_end];
        let next_i = tag_end + 1;

        let Some((closing, name, attrs, self_closing)) = parse_tag_head(raw_tag) else {
            if skipping.is_none() {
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

        // Always strip void/media tags such as `<img>` and `<source>` so no
        // remote Markdown image syntax reaches GPUI's NullHttpClient.
        if is_dropped_void_tag(&name) {
            i = next_i;
            continue;
        }

        if closing {
            if !is_always_skipped_container(&name) {
                out.push_str(&html[tag_start..next_i]);
            }
            i = next_i;
            continue;
        }

        if is_always_skipped_container(&name) || should_skip_by_attrs(&name, attrs) {
            if !self_closing && !is_void_tag(&name) {
                skipping = Some((name, 1));
            }
            i = next_i;
            continue;
        }

        out.push_str(&html[tag_start..next_i]);
        i = next_i;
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
        "img" | "source" | "input" | "track" | "embed" | "param" | "meta" | "link"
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
            | "picture"
            | "video"
            | "audio"
            | "canvas"
            | "object"
            | "menu"
            | "fieldset"
            | "figcaption"
    )
}

fn should_skip_by_attrs(tag_name: &str, raw_attrs: &str) -> bool {
    if raw_attrs.trim().is_empty() {
        return false;
    }
    let attrs = parse_attrs(raw_attrs);

    // Never strip a container explicitly marked as the primary article body.
    let is_article_body = attrs.iter().any(|(k, v)| {
        matches!(k.as_str(), "class" | "id" | "data-testid") && is_protected_body_marker(v)
    });

    for (key, value) in &attrs {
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
        "article-tags",
        "post-tags",
        "topic-tags",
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

/// Remove isolated leaf tags containing only site UI micro-copy (e.g. Valnet /
/// Polygon follow, thread, clipboard, or sign-in strings).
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

fn is_ui_micro_copy(lower: &str) -> bool {
    matches!(
        lower,
        "follow"
            | "followed"
            | "following"
            | "unfollow"
            | "thread"
            | "threads"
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
    ) || lower.starts_with("sign in to ")
        || lower.starts_with("add ") && lower.contains("preferred source")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_valnet_polygon_chrome_duplicate_title_and_inline_images() {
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

        let (cleaned, og) = extract_readable_html(&polygon_fixture, Some(title))
            .expect("should extract article prose");
        assert_eq!(og.as_deref(), Some("https://static.polygon.com/hero.jpg"));

        // Real prose and subheadings survive.
        assert!(cleaned.contains("Supergiant Games released a comprehensive patch"));
        assert!(cleaned.contains("What changed in the underworld"));
        assert!(cleaned.contains("smoother frame pacing on Steam Deck"));

        // Duplicate title, chrome, boilerplate, and inline images are gone.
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
        assert!(!cleaned.contains("<img"));
        assert!(!cleaned.contains("<picture"));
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

        let (cleaned, _) =
            extract_readable_html(html, Some("Vulkan update")).expect("should extract content");
        assert!(cleaned.contains("First paragraph discussing native Vulkan"));
        assert!(cleaned.contains("Second paragraph confirming"));
    }

    #[test]
    fn sanitize_article_html_strips_inline_images_from_rss_fallback() {
        let rss_html = r#"<p><img src="https://cdn.example.com/pic.jpg" alt="pic">Check out the <a href="https://example.com/notes">full notes</a>.</p>"#;
        let clean = sanitize_article_html(rss_html, Some("Full notes"));
        assert!(!clean.contains("<img"));
        assert!(clean.contains("Check out the"));
        assert!(clean.contains("https://example.com/notes"));
    }
}

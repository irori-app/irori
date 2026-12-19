//! Parsing helpers for Steam BBCode attributes, nested lists, paragraphs,
//! link labels, and standalone boilerplate removal.

use once_cell::sync::Lazy;
use regex::Regex;

use super::super::html::format_markdown_url;
use super::{IMG_SENTINEL_PREFIX, IMG_SENTINEL_SUFFIX, MAX_INLINE_IMAGES, NewsBlock};

/// One queued inline media block before splitting into [`NewsBlock`]s.
pub(super) enum MediaSlot {
    Image {
        url: String,
        link_url: Option<String>,
    },
    Video {
        stream_url: String,
        poster_url: Option<String>,
    },
    YouTube {
        video_id: String,
        watch_url: String,
        thumbnail_url: String,
        fallback_thumbnail_url: String,
    },
}

impl MediaSlot {
    pub(super) fn into_block(self) -> NewsBlock {
        match self {
            Self::Image { url, link_url } => NewsBlock::Image { url, link_url },
            Self::Video {
                stream_url,
                poster_url,
            } => NewsBlock::Video {
                stream_url,
                poster_url,
            },
            Self::YouTube {
                video_id,
                watch_url,
                thumbnail_url,
                fallback_thumbnail_url,
            } => NewsBlock::YouTube {
                video_id,
                watch_url,
                thumbnail_url,
                fallback_thumbnail_url,
            },
        }
    }
}

/// Remove a stray leading backslash before known Steam BBCode tags (for
/// example `\[h4]...\[/h4]`), while keeping literal bracketed prose labels
/// like `\[AMD]` or `\[ MAPS ]` untouched.
pub(super) fn unescape_known_bbcode_tags(input: &str) -> String {
    if !input.contains("\\[") {
        return input.to_string();
    }
    const TAGS: &[&str] = &[
        "p",
        "b",
        "i",
        "u",
        "s",
        "strike",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "heading",
        "list",
        "olist",
        "*",
        "hr",
        "line",
        "br",
        "quote",
        "url",
        "img",
        "video",
        "previewyoutube",
        "youtube",
        "dynamiclink",
        "expand",
        "spoiler",
        "noparse",
        "table",
        "tr",
        "th",
        "td",
        "carousel",
        "center",
        "left",
        "right",
        "color",
        "size",
        "font",
        "doclink",
    ];
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some((before, after_bracket)) = rest.split_once("\\[") {
        out.push_str(before);
        let trimmed = after_bracket.strip_prefix('/').unwrap_or(after_bracket);
        let name_end = trimmed
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'*')
            .count();
        let name = trimmed.get(..name_end).unwrap_or_default();
        let next_byte = trimmed.as_bytes().get(name_end).copied();
        let is_known_tag = !name.is_empty()
            && next_byte.is_some_and(|b| matches!(b, b']' | b'=' | b' ' | b'\t' | b'/'))
            && TAGS.iter().any(|t| name.eq_ignore_ascii_case(t));
        if is_known_tag {
            out.push('[');
        } else {
            out.push_str("\\[");
        }
        rest = after_bracket;
    }
    out.push_str(rest);
    out
}

static RE_STANDALONE_MD_LINK: Lazy<Option<Regex>> =
    Lazy::new(|| Regex::new(r"^\[([^\]]+)\]\(([^)]+)\)$").ok());

/// Extract an attribute value (double-quoted, single-quoted, or unquoted) from
/// a BBCode or HTML tag attribute slice.
pub(super) fn extract_attr(attrs: &str, name: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key_start = i;
        while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
            i += 1;
        }
        let key = attrs.get(key_start..i).unwrap_or_default();
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < len && bytes[i] == b'=' {
            i += 1;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= len {
                break;
            }
            let val = if matches!(bytes[i], b'"' | b'\'') {
                let quote = bytes[i];
                i += 1;
                let start = i;
                while i < len && bytes[i] != quote {
                    i += 1;
                }
                let v = attrs.get(start..i).unwrap_or_default();
                if i < len {
                    i += 1;
                }
                v
            } else {
                let start = i;
                while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                attrs.get(start..i).unwrap_or_default()
            };
            if key.eq_ignore_ascii_case(name) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        } else if i == key_start {
            i += attrs
                .get(i..)
                .and_then(|s| s.chars().next())
                .map_or(1, char::len_utf8);
        }
    }
    None
}

fn is_renderable_image_url(url: &str) -> bool {
    let Some(clean) = crate::web_url(url) else {
        return false;
    };
    let lower = clean.to_ascii_lowercase();
    let Some(after_scheme) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    else {
        return false;
    };
    let host = after_scheme.split('/').next().unwrap_or("");
    let path = after_scheme.split(['?', '#']).next().unwrap_or("");
    if path.ends_with(".png")
        || path.ends_with(".jpg")
        || path.ends_with(".jpeg")
        || path.ends_with(".webp")
        || path.ends_with(".gif")
    {
        return true;
    }
    // Steam CDN image URLs sometimes omit an explicit extension.
    let is_steam_cdn = host == "steamstatic.com"
        || host.ends_with(".steamstatic.com")
        || host == "steamcdn-a.akamaihd.net";
    is_steam_cdn
        && !path.ends_with(".avif")
        && !path.ends_with(".svg")
        && !path.ends_with(".mp4")
        && !path.ends_with(".webm")
}

pub(super) fn push_image_block(
    media: &mut Vec<MediaSlot>,
    raw_src: &str,
    raw_link: Option<&str>,
) -> String {
    let clean_src = raw_src.trim().trim_matches('"').trim_matches('\'');
    let clean_link = raw_link
        .map(|u| u.trim().trim_matches('"').trim_matches('\''))
        .and_then(crate::web_url);

    if is_renderable_image_url(clean_src)
        && let Some(valid_src) = crate::web_url(clean_src)
    {
        if media.len() < MAX_INLINE_IMAGES {
            let idx = media.len();
            media.push(MediaSlot::Image {
                url: valid_src,
                link_url: clean_link,
            });
            return format!("\n\n{IMG_SENTINEL_PREFIX}{idx}{IMG_SENTINEL_SUFFIX}\n\n");
        }
        let target = clean_link.unwrap_or(valid_src);
        return format!("\n[Image]({})\n", format_markdown_url(&target));
    }

    if let Some(target) = clean_link.or_else(|| crate::web_url(clean_src)) {
        format!("\n[Image]({})\n", format_markdown_url(&target))
    } else {
        String::new()
    }
}

pub(super) fn push_video_block(
    media: &mut Vec<MediaSlot>,
    raw_stream: &str,
    raw_poster: Option<&str>,
) -> String {
    let Some(stream_url) = crate::web_url(raw_stream.trim().trim_matches('"').trim_matches('\''))
    else {
        return String::new();
    };
    let poster_url = raw_poster
        .map(|p| p.trim().trim_matches('"').trim_matches('\''))
        .filter(|p| is_renderable_image_url(p))
        .and_then(crate::web_url);

    if stream_url.starts_with("https://") && media.len() < MAX_INLINE_IMAGES {
        let idx = media.len();
        media.push(MediaSlot::Video {
            stream_url,
            poster_url,
        });
        format!("\n\n{IMG_SENTINEL_PREFIX}{idx}{IMG_SENTINEL_SUFFIX}\n\n")
    } else {
        format!("\n[Watch video]({})\n", format_markdown_url(&stream_url))
    }
}

pub(super) fn push_youtube_block(media: &mut Vec<MediaSlot>, video_id: &str) -> String {
    let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
    if media.len() < MAX_INLINE_IMAGES {
        let idx = media.len();
        media.push(MediaSlot::YouTube {
            video_id: video_id.to_string(),
            watch_url,
            thumbnail_url: format!("https://i.ytimg.com/vi/{video_id}/maxresdefault.jpg"),
            fallback_thumbnail_url: format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
        });
        format!("\n\n{IMG_SENTINEL_PREFIX}{idx}{IMG_SENTINEL_SUFFIX}\n\n")
    } else {
        format!("\n[YouTube video]({watch_url})\n")
    }
}

/// Remove a single matching outer `[...]` pair when the entire trimmed label is
/// wrapped in balanced brackets (e.g. `[Crimson Desert Known Issues]` or `[here]`).
fn strip_outer_brackets(s: &str) -> &str {
    let trimmed = s.trim();
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        let mut depth = 0i32;
        let mut balanced = true;
        for ch in inner.chars() {
            match ch {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth < 0 {
                        balanced = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if balanced && depth == 0 {
            return inner.trim();
        }
    }
    trimmed
}

pub(super) fn clean_link_label(raw: &str) -> String {
    let unescaped = raw.replace("\\[", "[").replace("\\]", "]");
    let collapsed: String = unescaped.split_whitespace().collect::<Vec<_>>().join(" ");
    let unwrapped = strip_outer_brackets(&collapsed);
    // Drop publisher-broken labels that contain only stray brackets/punctuation.
    if unwrapped
        .trim_matches(|c: char| matches!(c, '[' | ']' | ' ' | '\t'))
        .is_empty()
    {
        return String::new();
    }
    unwrapped.replace('[', "\\[").replace(']', "\\]")
}

pub(super) fn format_inline_style(body: &str, marker: &str) -> String {
    if body.trim().is_empty() {
        return String::new();
    }
    let lower = body.to_ascii_lowercase();
    let wraps_block = body.contains("\n\n")
        || body.contains(IMG_SENTINEL_PREFIX)
        || lower.contains("[list")
        || lower.contains("[olist")
        || lower.contains("[p]")
        || lower.contains("[p ")
        || lower.contains("[/p]")
        || lower.contains("[h1")
        || lower.contains("[h2")
        || lower.contains("[h3")
        || lower.contains("[h4")
        || lower.contains("[h5")
        || lower.contains("[h6")
        || lower.contains("[heading")
        || lower.contains("[hr")
        || lower.contains("[line")
        || lower.contains("[quote")
        || body.lines().any(|l| {
            let t = l.trim_start();
            t.starts_with("- ") || t.starts_with("# ") || t.starts_with("##")
        });
    if wraps_block {
        return body.to_string();
    }
    // CommonMark forbids whitespace immediately inside `**...**` / `*...*`.
    let lead_len = body.len() - body.trim_start().len();
    let trail_len = body.len() - body.trim_end().len();
    let leading = body.get(..lead_len).unwrap_or_default();
    let inner = body.trim();
    let trailing = body.get(body.len() - trail_len..).unwrap_or_default();
    format!("{leading}{marker}{inner}{marker}{trailing}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Unordered,
    Ordered(usize),
}

/// Maximum byte length inspected inside `[...]` when matching structural tags,
/// preventing `O(N^2)` scanning on pathological inputs like `"[".repeat(N)`.
const MAX_STRUCTURAL_TAG_BYTES: usize = 64;

fn find_closing_tag_bracket(bytes: &[u8], start: usize) -> Option<usize> {
    let limit = bytes
        .len()
        .min(start.saturating_add(MAX_STRUCTURAL_TAG_BYTES + 2));
    let mut j = start + 1;
    while j < limit {
        match *bytes.get(j)? {
            b']' => return Some(j - start),
            b'[' | b'\n' | b'\r' => return None,
            _ => j += 1,
        }
    }
    None
}

/// Convert `[list]` / `[olist]` / `[*]` / `[/*]` and `[p ...]` / `[/p]` in a
/// single linear pass, preserving nested list indentation and meaningful line
/// breaks inside paragraphs while discarding empty `[p] [/p]` paragraphs.
pub(super) fn convert_lists_and_paragraphs(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 64);
    let mut list_stack: Vec<ListKind> = Vec::new();
    let mut in_p = false;
    let mut p_buf = String::new();
    let mut just_opened_item = false;

    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    let push_text_to_out = |out: &mut String, text: &str, just_opened_item: &mut bool| {
        if *just_opened_item {
            let trimmed = text.trim_start_matches([' ', '\t', '\n']);
            if trimmed.is_empty() {
                return;
            }
            out.push_str(trimmed);
            *just_opened_item = false;
        } else {
            out.push_str(text);
        }
    };

    let flush_paragraph =
        |out: &mut String, p_buf: &mut String, in_list: bool, just_opened_item: &mut bool| {
            let trimmed = p_buf.trim();
            if !trimmed.is_empty() {
                if !*just_opened_item && !out.is_empty() {
                    if in_list {
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                    } else if !out.ends_with("\n\n") {
                        if out.ends_with('\n') {
                            out.push('\n');
                        } else {
                            out.push_str("\n\n");
                        }
                    }
                }
                let lines: Vec<&str> = trimmed.lines().map(str::trim).collect();
                for (idx, line) in lines.iter().enumerate() {
                    if idx > 0 {
                        if line.is_empty() || lines[idx - 1].is_empty() {
                            out.push('\n');
                        } else {
                            out.push_str("  \n");
                        }
                    }
                    out.push_str(line);
                }
                if !in_list {
                    out.push_str("\n\n");
                }
                *just_opened_item = false;
            }
            p_buf.clear();
        };

    while i < len {
        if bytes.get(i) == Some(&b'[')
            && let Some(rel_end) = find_closing_tag_bracket(bytes, i)
            && let Some(tag) = input.get(i + 1..i + rel_end)
        {
            let lower = tag.trim().to_ascii_lowercase();
            let head = lower
                .split(|c: char| c.is_ascii_whitespace() || c == '=')
                .next()
                .unwrap_or("");

            match head {
                "list" | "olist" => {
                    if in_p {
                        flush_paragraph(
                            &mut out,
                            &mut p_buf,
                            !list_stack.is_empty(),
                            &mut just_opened_item,
                        );
                        in_p = false;
                    }
                    if list_stack.is_empty() {
                        if !out.is_empty() && !out.ends_with("\n\n") {
                            if out.ends_with('\n') {
                                out.push('\n');
                            } else {
                                out.push_str("\n\n");
                            }
                        }
                    } else if !out.ends_with('\n') {
                        out.push('\n');
                    }
                    let has_ordered_arg = head == "list"
                        && lower
                            .strip_prefix("list")
                            .map(str::trim_start)
                            .and_then(|s| s.strip_prefix('='))
                            .is_some_and(|arg| !arg.trim().is_empty());
                    let kind = if head == "olist" || has_ordered_arg {
                        ListKind::Ordered(1)
                    } else {
                        ListKind::Unordered
                    };
                    list_stack.push(kind);
                    i += rel_end + 1;
                    continue;
                }
                "/list" | "/olist" => {
                    if in_p {
                        flush_paragraph(
                            &mut out,
                            &mut p_buf,
                            !list_stack.is_empty(),
                            &mut just_opened_item,
                        );
                        in_p = false;
                    }
                    list_stack.pop();
                    just_opened_item = false;
                    if list_stack.is_empty() {
                        if !out.is_empty() && !out.ends_with("\n\n") {
                            if out.ends_with('\n') {
                                out.push('\n');
                            } else {
                                out.push_str("\n\n");
                            }
                        }
                    } else if !out.ends_with('\n') {
                        out.push('\n');
                    }
                    i += rel_end + 1;
                    continue;
                }
                "*" => {
                    if in_p {
                        flush_paragraph(
                            &mut out,
                            &mut p_buf,
                            !list_stack.is_empty(),
                            &mut just_opened_item,
                        );
                        in_p = false;
                    }
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    let indent = list_stack.len().saturating_sub(1) * 2;
                    for _ in 0..indent {
                        out.push(' ');
                    }
                    match list_stack.last_mut() {
                        Some(ListKind::Ordered(n)) => {
                            out.push_str(&format!("{n}. "));
                            *n += 1;
                        }
                        _ => out.push_str("- "),
                    }
                    just_opened_item = true;
                    i += rel_end + 1;
                    continue;
                }
                "/*" => {
                    if in_p {
                        flush_paragraph(
                            &mut out,
                            &mut p_buf,
                            !list_stack.is_empty(),
                            &mut just_opened_item,
                        );
                        in_p = false;
                    }
                    just_opened_item = false;
                    i += rel_end + 1;
                    continue;
                }
                "p" => {
                    if in_p {
                        flush_paragraph(
                            &mut out,
                            &mut p_buf,
                            !list_stack.is_empty(),
                            &mut just_opened_item,
                        );
                    }
                    in_p = true;
                    i += rel_end + 1;
                    continue;
                }
                "/p" => {
                    if in_p {
                        flush_paragraph(
                            &mut out,
                            &mut p_buf,
                            !list_stack.is_empty(),
                            &mut just_opened_item,
                        );
                        in_p = false;
                    } else if !list_stack.is_empty() {
                        just_opened_item = false;
                    } else if !out.is_empty() && !out.ends_with("\n\n") {
                        out.push_str("\n\n");
                    }
                    i += rel_end + 1;
                    continue;
                }
                _ => {}
            }
        }

        let step = input
            .get(i..)
            .and_then(|s| s.chars().next())
            .map_or(1, char::len_utf8);
        let next_bracket = input
            .get(i + step..)
            .and_then(|s| s.find('['))
            .map_or(len, |rel| i + step + rel);
        let chunk = input.get(i..next_bracket).unwrap_or_default();
        if in_p {
            p_buf.push_str(chunk);
        } else {
            push_text_to_out(&mut out, chunk, &mut just_opened_item);
        }
        i = next_bracket;
    }

    if in_p {
        flush_paragraph(
            &mut out,
            &mut p_buf,
            !list_stack.is_empty(),
            &mut just_opened_item,
        );
    }

    out
}

/// True when a standalone line (not a list item or sentence) is purely a
/// publisher boilerplate `"Report an Issue"` / `"Report a Bug"` CTA link.
fn is_boilerplate_report_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with("- ") || trimmed.starts_with("* ") {
        return false;
    }
    let stripped = trimmed.trim_matches(['*', '_', ' ']);
    let label = if let Some(re) = RE_STANDALONE_MD_LINK.as_ref()
        && let Some(caps) = re.captures(stripped)
    {
        caps.get(1)
            .map_or("", |m| m.as_str())
            .trim_matches(['*', '_', '[', ']', ' '])
    } else {
        stripped
    };
    let normalized = label.to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "report an issue" | "report a bug" | "report issue" | "report bug"
    )
}

/// Remove standalone `"Report an Issue"` CTA lines and collapse any resulting
/// consecutive horizontal rules (`---`).
pub(super) fn strip_boilerplate_lines(text: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines() {
        if is_boilerplate_report_line(line) {
            continue;
        }
        lines.push(line);
    }

    // Collapse duplicate/consecutive horizontal rules separated only by blanks.
    let mut deduped: Vec<&str> = Vec::with_capacity(lines.len());
    let mut last_non_empty_was_hr = false;
    for line in lines {
        let trimmed = line.trim();
        if trimmed == "---" {
            if last_non_empty_was_hr || deduped.iter().all(|l| l.trim().is_empty()) {
                continue;
            }
            last_non_empty_was_hr = true;
            deduped.push(line);
        } else {
            if !trimmed.is_empty() {
                last_non_empty_was_hr = false;
            }
            deduped.push(line);
        }
    }
    while deduped
        .last()
        .is_some_and(|l| l.trim().is_empty() || l.trim() == "---")
    {
        deduped.pop();
    }
    deduped.join("\n")
}

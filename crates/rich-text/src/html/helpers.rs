//! HTML attribute, entity, media URL, and Markdown escaping helpers.

use std::borrow::Cow;

use crate::detect::skip_code_span_or_fence;

use super::converter::PendingHtmlVideo;

pub(super) fn canonical_media_key(url: &str) -> String {
    let lower = url.trim().to_ascii_lowercase();
    let without_scheme = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    without_scheme
        .split(['?', '#'])
        .next()
        .unwrap_or(without_scheme)
        .to_string()
}

pub fn is_blocked_image_ext(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let (path, query) = lower
        .split_once('?')
        .map(|(p, q)| (p, Some(q.split('#').next().unwrap_or(q))))
        .unwrap_or((lower.split('#').next().unwrap_or(&lower), None));
    if path.ends_with(".avif")
        || path.ends_with(".heic")
        || path.ends_with(".heif")
        || path.ends_with(".jxl")
        || path.ends_with(".svg")
        || path.ends_with(".ico")
        || path.ends_with(".mp4")
        || path.ends_with(".webm")
        || path.ends_with(".gifv")
    {
        return true;
    }
    if let Some(q) = query {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=')
                && matches!(k, "format" | "fm" | "f" | "auto")
                && matches!(v, "avif" | "heic" | "heif" | "jxl" | "svg")
            {
                return true;
            }
        }
    }
    false
}

/// Remove Markdown image tags `![alt](url)` whose target is not a supported
/// HTTP(S) raster format (e.g. `.avif`, `.svg`, or non-web URLs), leaving code
/// spans and fenced blocks intact.
pub(super) fn strip_blocked_markdown_images(text: &str) -> Cow<'_, str> {
    if !text.contains("![") {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut changed = false;
    let mut i = 0;

    while i < len {
        if bytes[i] == b'`'
            && let Some(after) = skip_code_span_or_fence(bytes, i)
        {
            out.push_str(text.get(i..after).unwrap_or_default());
            i = after;
            continue;
        }
        if bytes[i] == b'!'
            && i + 1 < len
            && bytes[i + 1] == b'['
            && let Some((dest, end)) = parse_markdown_image_at(text, i)
        {
            let allowed = crate::web_url(dest).is_some_and(|u| !is_blocked_image_ext(&u));
            if allowed {
                out.push_str(text.get(i..end).unwrap_or_default());
            } else {
                changed = true;
            }
            i = end;
            continue;
        }
        let ch = text.get(i..).and_then(|s| s.chars().next()).unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }

    if changed {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(text)
    }
}

/// Parse an inline Markdown image `![alt](dest ...)` starting at byte `start`,
/// returning `(destination_url, end_byte_offset)`.
fn parse_markdown_image_at(text: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    // Skip `![` and walk balanced `[...]` for alt text.
    let mut i = start + 2;
    let mut bracket_depth = 1usize;
    while i < len && bracket_depth > 0 {
        match bytes[i] {
            b'\\' if i + 1 < len => i += 2,
            b'[' => {
                bracket_depth += 1;
                i += 1;
            }
            b']' => {
                bracket_depth -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    if bracket_depth != 0 || i >= len || bytes[i] != b'(' {
        return None;
    }
    i += 1; // skip '('
    while i < len && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= len {
        return None;
    }
    let dest = if bytes[i] == b'<' {
        let dest_start = i + 1;
        let close = text.get(dest_start..)?.find('>')? + dest_start;
        i = close + 1;
        text.get(dest_start..close)?
    } else {
        let dest_start = i;
        let mut paren_depth = 0usize;
        while i < len {
            match bytes[i] {
                b'\\' if i + 1 < len => i += 2,
                b'(' => {
                    paren_depth += 1;
                    i += 1;
                }
                b')' => {
                    if paren_depth == 0 {
                        break;
                    }
                    paren_depth -= 1;
                    i += 1;
                }
                b if b.is_ascii_whitespace() => break,
                _ => i += 1,
            }
        }
        text.get(dest_start..i)?
    };
    // Skip optional title and whitespace until matching ')'.
    let mut paren_depth = 1usize;
    while i < len && paren_depth > 0 {
        match bytes[i] {
            b'\\' if i + 1 < len => i += 2,
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    if paren_depth != 0 {
        return None;
    }
    Some((dest.trim(), i))
}

pub(super) fn is_youtube_thumbnail_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("i.ytimg.com/vi/")
        || lower.contains("img.youtube.com/vi/")
        || lower.contains("/cache/youtube/")
}

pub(super) fn extract_youtube_video_id(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    let after_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("//"))?;
    let (host_raw, rest) = after_scheme.split_once('/')?;
    let host = host_raw.to_ascii_lowercase();
    let (path_raw, query) = rest
        .split_once('?')
        .map(|(p, q)| (p, Some(q.split('#').next().unwrap_or(q))))
        .unwrap_or((rest.split('#').next().unwrap_or(rest), None));
    let path = path_raw.trim_matches('/');

    let candidate = if host == "youtu.be" || host.ends_with(".youtu.be") {
        path.split('/').next()
    } else if host == "youtube.com"
        || host.ends_with(".youtube.com")
        || host == "youtube-nocookie.com"
        || host.ends_with(".youtube-nocookie.com")
    {
        if let Some(tail) = path
            .strip_prefix("embed/")
            .or_else(|| path.strip_prefix("shorts/"))
            .or_else(|| path.strip_prefix("v/"))
        {
            tail.split('/').next()
        } else if path == "watch" {
            query.and_then(|q| {
                q.split('&')
                    .find_map(|pair| pair.strip_prefix("v="))
                    .filter(|v| !v.is_empty())
            })
        } else {
            None
        }
    } else {
        None
    }?;

    let valid = (6..=20).contains(&candidate.len())
        && candidate
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    valid.then(|| candidate.to_string())
}

pub(super) fn consider_html_video_source(
    pending: &mut PendingHtmlVideo,
    attrs: &[(String, String)],
) {
    let mime = attrs
        .iter()
        .find(|(k, _)| k == "type")
        .map(|(_, v)| v.trim().to_ascii_lowercase());
    let Some(url) = ["src", "data-src"].into_iter().find_map(|key| {
        attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| decode_entities(v).into_owned())
            .and_then(|u| crate::web_url(&u))
    }) else {
        return;
    };
    if !url.starts_with("https://") {
        return;
    }
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_mp4 = if path.ends_with(".mp4") || mime.as_deref() == Some("video/mp4") {
        true
    } else if path.ends_with(".webm") || mime.as_deref() == Some("video/webm") {
        false
    } else {
        return;
    };
    if pending.stream_url.is_none() || (!pending.stream_is_mp4 && is_mp4) {
        pending.stream_url = Some(url);
        pending.stream_is_mp4 = is_mp4;
    }
}

/// Find the index of the closing `>` of a tag starting at `s[0] == '<'`,
/// ignoring `>` inside quoted attribute values (quotes following `=`).
/// If a quoted attribute is malformed and left unclosed until EOF, fall back
/// to the first `>` so subsequent body text is not swallowed.
pub(super) fn find_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote: Option<u8> = None;
    let mut after_eq = false;
    let mut first_gt: Option<usize> = None;

    for (i, &b) in bytes.iter().enumerate().skip(1) {
        if b == b'>' && first_gt.is_none() {
            first_gt = Some(i);
        }
        match quote {
            Some(q) if b == q => {
                quote = None;
                after_eq = false;
            }
            Some(_) => {}
            None if after_eq && (b == b'"' || b == b'\'') => {
                quote = Some(b);
                after_eq = false;
            }
            None if b == b'>' => return Some(i),
            None if b == b'=' => after_eq = true,
            None if after_eq && b.is_ascii_whitespace() => {}
            None => after_eq = false,
        }
    }

    if quote.is_some() { first_gt } else { None }
}

/// Advance past the matching closing `</tag>` for raw skipped containers like
/// `<script>` or `<style>`.
pub(super) fn skip_until_close(html: &str, start: usize, tag: &str) -> usize {
    let mut pos = start;
    let bytes = html.as_bytes();
    while pos < bytes.len() {
        let Some(rel) = html.get(pos..).and_then(|s| s.find("</")) else {
            return bytes.len();
        };
        let close_start = pos + rel;
        let after = &html.as_bytes()[close_start + 2..];
        if after
            .get(..tag.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(tag.as_bytes()))
            && after
                .get(tag.len())
                .is_some_and(|b| *b == b'>' || b.is_ascii_whitespace())
        {
            return match html.get(close_start..).and_then(find_tag_end) {
                Some(end) => close_start + end + 1,
                None => bytes.len(),
            };
        }
        pos = close_start + 2;
    }
    bytes.len()
}

pub(super) fn is_skipped_container(tag: &str) -> bool {
    matches!(
        tag,
        "script" | "style" | "noscript" | "head" | "svg" | "iframe"
    )
}

pub(super) fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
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

pub(super) fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "center"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "aside"
            | "figure"
            | "figcaption"
            | "address"
            | "details"
            | "summary"
            | "dl"
            | "dt"
            | "dd"
            | "form"
            | "fieldset"
            | "nav"
            | "dialog"
    )
}

/// Parse HTML attributes from the text between the tag name and `>`.
pub(super) fn parse_attrs(raw: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        while i < len && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= len {
            break;
        }
        let name_start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        let name = raw
            .get(name_start..i)
            .unwrap_or_default()
            .to_ascii_lowercase();
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < len && bytes[i] == b'=' {
            i += 1;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let value = if i < len && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let val_start = i;
                while i < len && bytes[i] != q {
                    i += 1;
                }
                let val = raw.get(val_start..i).unwrap_or_default();
                if i < len {
                    i += 1;
                }
                val
            } else {
                let val_start = i;
                while i < len && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                raw.get(val_start..i).unwrap_or_default()
            };
            if !name.is_empty() {
                attrs.push((name, value.to_string()));
            }
        } else if !name.is_empty() {
            attrs.push((name, String::new()));
        }
    }
    attrs
}

/// Decode common named and numeric HTML character references.
pub(super) fn decode_entities(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut cursor = s;
    while let Some((before, rest)) = cursor.split_once('&') {
        out.push_str(before);
        let semi = rest.bytes().take(12).position(|b| b == b';');
        if let Some(semi) = semi
            && let Some(name) = rest.get(..semi)
            && let Some(decoded) = decode_entity(name)
        {
            out.push_str(decoded.as_str());
            cursor = rest.get(semi + 1..).unwrap_or_default();
            continue;
        }
        out.push('&');
        cursor = rest;
    }
    out.push_str(cursor);
    Cow::Owned(out)
}

fn decode_entity(name: &str) -> Option<String> {
    if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
        let code = u32::from_str_radix(hex, 16).ok()?;
        return (code != 0)
            .then(|| char::from_u32(code))
            .flatten()
            .map(|c| c.to_string());
    }
    if let Some(dec) = name.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        return (code != 0)
            .then(|| char::from_u32(code))
            .flatten()
            .map(|c| c.to_string());
    }
    let ch = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        "hellip" => '\u{2026}',
        "trade" => '\u{2122}',
        "reg" => '\u{00ae}',
        "copy" => '\u{00a9}',
        "bull" => '\u{2022}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "times" => '\u{00d7}',
        "euro" => '\u{20ac}',
        "pound" => '\u{00a3}',
        "yen" => '\u{00a5}',
        "laquo" => '\u{00ab}',
        "raquo" => '\u{00bb}',
        _ => return None,
    };
    Some(ch.to_string())
}

pub(super) fn has_odd_trailing_backslashes(s: &str) -> bool {
    s.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
}

/// Append `text` to `out`, collapsing ASCII whitespace runs into single spaces
/// and optionally escaping `<` when it could start a raw HTML tag in Markdown
/// (including across adjacent text chunks).
pub(super) fn append_collapsed(out: &mut String, text: &str, escape_html_open: bool) {
    let mut prev_space = out.is_empty() || out.ends_with([' ', '\n']);
    let mut iter = text.chars().peekable();
    while let Some(ch) = iter.next() {
        if ch.is_ascii_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            if escape_html_open {
                if (ch.is_ascii_alphabetic() || matches!(ch, '/' | '!' | '?'))
                    && out
                        .strip_suffix('<')
                        .is_some_and(|before_lt| !has_odd_trailing_backslashes(before_lt))
                {
                    out.pop();
                    out.push_str("\\<");
                }
                if ch == '<'
                    && iter.peek().is_some_and(|next| {
                        next.is_ascii_alphabetic() || matches!(next, '/' | '!' | '?')
                    })
                    && !has_odd_trailing_backslashes(out)
                {
                    out.push('\\');
                }
            }
            out.push(ch);
            prev_space = false;
        }
    }
}

pub(super) fn split_edge_whitespace(s: &str) -> (&str, &str, &str) {
    let start = s
        .bytes()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(s.len());
    let rest = s.get(start..).unwrap_or_default();
    let end_in_rest = rest
        .bytes()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(0, |i| i + 1);
    (
        s.get(..start).unwrap_or_default(),
        rest.get(..end_in_rest).unwrap_or_default(),
        rest.get(end_in_rest..).unwrap_or_default(),
    )
}

pub(super) fn collapse_single_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    append_collapsed(&mut out, s, false);
    out.trim().to_string()
}

pub(super) fn escape_alt(alt: &str) -> String {
    let mut collapsed = String::with_capacity(alt.len());
    append_collapsed(&mut collapsed, alt, true);
    collapsed.trim().replace('[', "\\[").replace(']', "\\]")
}

pub(crate) fn format_markdown_url(url: &str) -> String {
    if url.contains([' ', '\t', '\n', '\r', '(', ')', '<', '>']) {
        let mut out = String::with_capacity(url.len() + 8);
        for ch in url.chars() {
            match ch {
                ' ' => out.push_str("%20"),
                '\t' => out.push_str("%09"),
                '\n' => out.push_str("%0A"),
                '\r' => out.push_str("%0D"),
                '(' => out.push_str("%28"),
                ')' => out.push_str("%29"),
                '<' => out.push_str("%3C"),
                '>' => out.push_str("%3E"),
                _ => out.push(ch),
            }
        }
        out
    } else {
        url.to_string()
    }
}

pub(super) fn max_backtick_run(s: &str) -> usize {
    let mut best = 0;
    let mut current = 0;
    for b in s.bytes() {
        if b == b'`' {
            current += 1;
            best = best.max(current);
        } else {
            current = 0;
        }
    }
    best
}

pub(super) fn format_inline_code(content: &str) -> String {
    let ticks = max_backtick_run(content) + 1;
    let fence: String = "`".repeat(ticks);
    let pad = content.starts_with('`') || content.ends_with('`');
    if pad {
        format!("{fence} {content} {fence}")
    } else {
        format!("{fence}{content}{fence}")
    }
}

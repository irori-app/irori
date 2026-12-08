//! Plain-text synopsis sanitization for the Surprise Me showcase modal.

pub(super) const MAX_SYNOPSIS_CHARS: usize = 205;

/// Strip HTML, BBCode, and simple Markdown from a store description into a
/// clean single-paragraph plain-text synopsis capped at [`MAX_SYNOPSIS_CHARS`]
/// characters on a word boundary.
pub(crate) fn clean_synopsis(raw: &str) -> Option<String> {
    let without_blocks = strip_html_blocks(raw);
    let no_html = strip_html_tags(&without_blocks);
    let no_bb = strip_bbcode(&no_html);
    let decoded = decode_html_entities(&no_bb);
    let no_md = strip_simple_markdown(&decoded);

    let mut collapsed = String::with_capacity(no_md.len().min(MAX_SYNOPSIS_CHARS + 32));
    for word in no_md.split_whitespace() {
        if !collapsed.is_empty() {
            collapsed.push(' ');
        }
        collapsed.push_str(word);
    }
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        return None;
    }

    if trimmed.chars().count() <= MAX_SYNOPSIS_CHARS {
        return Some(trimmed.to_owned());
    }

    let mut cut_byte = trimmed.len();
    for (count, (byte_ix, _)) in trimmed.char_indices().enumerate() {
        if count == MAX_SYNOPSIS_CHARS {
            cut_byte = byte_ix;
            break;
        }
    }
    let prefix = &trimmed[..cut_byte];
    let boundary = prefix
        .rfind(char::is_whitespace)
        .filter(|&ix| ix > cut_byte / 2)
        .unwrap_or(cut_byte);
    let clipped = prefix[..boundary].trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-' | '—' | '–' | '(')
    });
    Some(format!("{clipped}…"))
}

fn strip_html_blocks(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while cursor < input.len() {
        let rest_lower = &lower[cursor..];
        let next_block = ["<script", "<style"]
            .into_iter()
            .filter_map(|tag| rest_lower.find(tag).map(|pos| (pos, tag)))
            .min_by_key(|(pos, _)| *pos);
        let Some((rel_pos, tag)) = next_block else {
            out.push_str(&input[cursor..]);
            break;
        };
        out.push_str(&input[cursor..cursor + rel_pos]);
        let close_tag = if tag == "<script" {
            "</script>"
        } else {
            "</style>"
        };
        let search_from = cursor + rel_pos + tag.len();
        if let Some(close_rel) = lower[search_from..].find(close_tag) {
            cursor = search_from + close_rel + close_tag.len();
            out.push(' ');
        } else {
            break;
        }
    }
    out
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for ch in input.chars() {
        if in_tag {
            if ch == '>' {
                let tag_name = tag_buf
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(
                    tag_name.as_str(),
                    "br" | "p" | "div" | "li" | "h1" | "h2" | "h3" | "h4" | "tr"
                ) {
                    out.push(' ');
                }
                tag_buf.clear();
                in_tag = false;
            } else if tag_buf.len() < 32 {
                tag_buf.push(ch);
            }
        } else if ch == '<' {
            in_tag = true;
            tag_buf.clear();
        } else {
            out.push(ch);
        }
    }
    if in_tag {
        // Unclosed `<` (e.g. "score < 50"): keep literal text.
        out.push('<');
        out.push_str(&tag_buf);
    }
    out
}

fn strip_bbcode(input: &str) -> String {
    const BBCODE_TAGS: &[&str] = &[
        "b", "i", "u", "s", "strike", "h1", "h2", "h3", "url", "img", "list", "olist", "*",
        "quote", "code", "spoiler", "noparse", "hr", "table", "tr", "th", "td",
    ];
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();
    while let Some((ix, ch)) = chars.next() {
        if ch == '['
            && let Some(end_rel) = input[ix + 1..].find(']')
        {
            let inner = &input[ix + 1..ix + 1 + end_rel];
            let name = inner
                .trim_start_matches('/')
                .split('=')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if BBCODE_TAGS.contains(&name.as_str()) {
                if matches!(name.as_str(), "h1" | "h2" | "h3" | "*" | "hr" | "list") {
                    out.push(' ');
                }
                let target = ix + 1 + end_rel;
                while let Some(&(next_ix, _)) = chars.peek() {
                    chars.next();
                    if next_ix >= target {
                        break;
                    }
                }
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(rel) = input[cursor..].find('&') {
        let amp = cursor + rel;
        out.push_str(&input[cursor..amp]);
        if let Some(semi_rel) = input[amp + 1..].find(';')
            && semi_rel <= 12
        {
            let entity = &input[amp + 1..amp + 1 + semi_rel];
            if let Some(decoded) = decode_entity(entity) {
                out.push_str(&decoded);
                cursor = amp + 1 + semi_rel + 1;
                continue;
            }
        }
        out.push('&');
        cursor = amp + 1;
    }
    out.push_str(&input[cursor..]);
    out
}

fn decode_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".into()),
        "lt" => Some("<".into()),
        "gt" => Some(">".into()),
        "quot" => Some("\"".into()),
        "apos" => Some("'".into()),
        "nbsp" => Some(" ".into()),
        "mdash" => Some("—".into()),
        "ndash" => Some("–".into()),
        "hellip" => Some("…".into()),
        "lsquo" | "rsquo" => Some("'".into()),
        "ldquo" | "rdquo" => Some("\"".into()),
        "trade" => Some("™".into()),
        "reg" => Some("®".into()),
        "copy" => Some("©".into()),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            u32::from_str_radix(&entity[2..], 16)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
        }
        _ if entity.starts_with('#') => entity[1..]
            .parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string()),
        _ => None,
    }
}

fn strip_simple_markdown(input: &str) -> String {
    // Turn Markdown links `[label](url)` into `label`.
    let mut linked = String::with_capacity(input.len());
    let mut cursor = 0;
    while cursor < input.len() {
        let rest = &input[cursor..];
        let Some(open_rel) = rest.find('[') else {
            linked.push_str(rest);
            break;
        };
        let open = cursor + open_rel;
        linked.push_str(&input[cursor..open]);
        if let Some(mid_rel) = input[open + 1..].find("](") {
            let mid = open + 1 + mid_rel;
            if let Some(close_rel) = input[mid + 2..].find(')') {
                let label = &input[open + 1..mid];
                let url = &input[mid + 2..mid + 2 + close_rel];
                if !url.contains(char::is_whitespace) {
                    linked.push_str(label);
                    cursor = mid + 2 + close_rel + 1;
                    continue;
                }
            }
        }
        linked.push('[');
        cursor = open + 1;
    }

    let mut out = String::with_capacity(linked.len());
    for line in linked.lines() {
        if !out.is_empty() {
            out.push(' ');
        }
        let cleaned_line = line
            .trim_start()
            .trim_start_matches('#')
            .trim_start_matches(['-', '*', '>'])
            .trim_start();
        out.push_str(cleaned_line);
    }
    out.replace("**", "").replace("__", "").replace('`', "")
}

//! Plain-text synopsis sanitization for the Surprise Me showcase modal.

pub(super) const MAX_SYNOPSIS_CHARS: usize = 205;

const HTML_ENTITIES: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", " "),
    ("mdash", "—"),
    ("ndash", "–"),
    ("hellip", "…"),
    ("lsquo", "'"),
    ("rsquo", "'"),
    ("ldquo", "\""),
    ("rdquo", "\""),
    ("trade", "™"),
    ("reg", "®"),
    ("copy", "©"),
];

const BBCODE_TAGS: &[&str] = &[
    "b", "i", "u", "s", "strike", "h1", "h2", "h3", "url", "img", "list", "olist", "*", "quote",
    "code", "spoiler", "noparse", "hr", "table", "tr", "th", "td",
];

/// Strip HTML, BBCode, and simple Markdown from a store description into a
/// clean single-paragraph plain-text synopsis capped at [`MAX_SYNOPSIS_CHARS`]
/// characters on a word boundary.
pub(crate) fn clean_synopsis(raw: &str) -> Option<String> {
    let text = strip_simple_markdown(&decode_html_entities(&strip_bbcode(&strip_html_tags(
        &strip_html_blocks(raw),
    ))));
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let Some((cut_byte, _)) = collapsed.char_indices().nth(MAX_SYNOPSIS_CHARS) else {
        return Some(collapsed);
    };
    let prefix = collapsed.get(..cut_byte)?;
    let boundary = prefix
        .rfind(char::is_whitespace)
        .filter(|&ix| ix > cut_byte / 2)
        .unwrap_or(cut_byte);
    let clipped = prefix.get(..boundary)?.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-' | '—' | '–' | '(')
    });
    Some(format!("{clipped}…"))
}

fn strip_html_blocks(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while let (Some(rest), Some(rest_lower)) = (input.get(cursor..), lower.get(cursor..)) {
        let next_block = [("<script", "</script>"), ("<style", "</style>")]
            .into_iter()
            .filter_map(|(open, close)| rest_lower.find(open).map(|pos| (pos, open.len(), close)))
            .min_by_key(|(pos, _, _)| *pos);
        let Some((rel_pos, open_len, close_tag)) = next_block else {
            out.push_str(rest);
            break;
        };
        if let Some(before) = rest.get(..rel_pos) {
            out.push_str(before);
        }
        let search_from = cursor + rel_pos + open_len;
        let Some(close_rel) = lower.get(search_from..).and_then(|s| s.find(close_tag)) else {
            break;
        };
        cursor = search_from + close_rel + close_tag.len();
        out.push(' ');
    }
    out
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let (mut in_tag, mut tag_buf) = (false, String::new());
    for ch in input.chars() {
        if in_tag {
            if ch == '>' {
                let name = tag_buf
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(
                    name.as_str(),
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
        out.push('<');
        out.push_str(&tag_buf);
    }
    out
}

fn strip_bbcode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();
    while let Some((ix, ch)) = chars.next() {
        if ch == '['
            && let Some(rest) = input.get(ix + 1..)
            && let Some(end_rel) = rest.find(']')
            && let Some(inner) = rest.get(..end_rel)
        {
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
    while let Some(rest) = input.get(cursor..) {
        let Some(rel) = rest.find('&') else {
            out.push_str(rest);
            break;
        };
        if let Some(before) = rest.get(..rel) {
            out.push_str(before);
        }
        let amp = cursor + rel;
        if let Some(after_amp) = input.get(amp + 1..)
            && let Some(semi_rel) = after_amp.find(';')
            && semi_rel <= 12
            && let Some(entity) = after_amp.get(..semi_rel)
            && let Some(decoded) = decode_entity(entity)
        {
            out.push_str(&decoded);
            cursor = amp + 1 + semi_rel + 1;
            continue;
        }
        out.push('&');
        cursor = amp + 1;
    }
    out
}

fn decode_entity(entity: &str) -> Option<String> {
    if let Some((_, val)) = HTML_ENTITIES.iter().find(|(k, _)| *k == entity) {
        return Some((*val).into());
    }
    let hex = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"));
    let code = if let Some(h) = hex {
        u32::from_str_radix(h, 16).ok()?
    } else {
        entity.strip_prefix('#')?.parse::<u32>().ok()?
    };
    char::from_u32(code).map(|c| c.to_string())
}

fn strip_simple_markdown(input: &str) -> String {
    let mut linked = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(rest) = input.get(cursor..) {
        let Some(open_rel) = rest.find('[') else {
            linked.push_str(rest);
            break;
        };
        if let Some(before) = rest.get(..open_rel) {
            linked.push_str(before);
        }
        let open = cursor + open_rel;
        if let Some(after_open) = input.get(open + 1..)
            && let Some(mid_rel) = after_open.find("](")
            && let Some(after_mid) = after_open.get(mid_rel + 2..)
            && let Some(close_rel) = after_mid.find(')')
            && let (Some(label), Some(url)) =
                (after_open.get(..mid_rel), after_mid.get(..close_rel))
            && !url.contains(char::is_whitespace)
        {
            linked.push_str(label);
            cursor = open + 1 + mid_rel + 2 + close_rel + 1;
            continue;
        }
        linked.push('[');
        cursor = open + 1;
    }
    linked
        .lines()
        .map(|line| {
            line.trim_start()
                .trim_start_matches('#')
                .trim_start_matches(['-', '*', '>'])
                .trim_start()
        })
        .collect::<Vec<_>>()
        .join(" ")
        .replace("**", "")
        .replace("__", "")
        .replace('`', "")
}

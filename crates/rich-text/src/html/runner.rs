//! Streaming HTML tag scanner driving [`Converter`] to produce sanitized
//! Markdown or ordered [`NewsBlock`] slices.

use crate::bbcode::NewsBlock;

use super::converter::{BlockCollector, Converter};
use super::helpers::{find_tag_end, is_skipped_container, is_void_tag, skip_until_close};

/// Convert HTML store markup into Markdown without raw HTML blocks.
pub(crate) fn html_to_markdown(html: &str) -> String {
    let mut conv = Converter::new(html.len());
    run_converter(html, &mut conv);
    conv.finish()
}

/// Convert sanitized article HTML into ordered [`NewsBlock`]s.
pub(super) fn html_to_blocks(html: &str, hero_image_url: Option<&str>) -> Vec<NewsBlock> {
    let mut conv = Converter::with_collector(html.len(), Some(BlockCollector::new(hero_image_url)));
    run_converter(html, &mut conv);
    conv.finish_blocks()
}

fn run_converter(html: &str, conv: &mut Converter) {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut pos = 0;

    while pos < len {
        let Some(slice) = html.get(pos..) else {
            break;
        };
        let Some(rel_lt) = slice.find('<') else {
            if !conv.in_pending_video() {
                conv.push_collapsed_text(slice);
            }
            break;
        };
        if rel_lt > 0 && !conv.in_pending_video() {
            conv.push_collapsed_text(slice.get(..rel_lt).unwrap_or_default());
        }
        let lt = pos + rel_lt;
        let rest = slice.get(rel_lt..).unwrap_or_default();

        // HTML comment: <!-- ... -->
        if rest.starts_with("<!--") {
            pos = match rest.find("-->") {
                Some(end) => lt + end + 3,
                None => len,
            };
            continue;
        }

        // Doctype or processing instruction: <!...> / <?...>
        if rest.starts_with("<!") || rest.starts_with("<?") {
            pos = match find_tag_end(rest) {
                Some(end) => lt + end + 1,
                None => len,
            };
            continue;
        }

        // Closing tag: </name ...>
        if let Some(after_slash) = rest.strip_prefix("</")
            && let Some(first) = after_slash.as_bytes().first()
            && first.is_ascii_alphabetic()
        {
            let end = match find_tag_end(rest) {
                Some(end) => end,
                None => {
                    pos = len;
                    continue;
                }
            };
            let inner = rest.get(2..end).unwrap_or_default();
            let name_end = inner
                .bytes()
                .position(|b| !(b.is_ascii_alphanumeric() || b == b'-' || b == b':'))
                .unwrap_or(inner.len());
            let name = inner
                .get(..name_end)
                .unwrap_or_default()
                .to_ascii_lowercase();
            if conv.in_pending_video() {
                conv.handle_pending_video_close(&name);
            } else {
                conv.handle_close(&name);
            }
            pos = lt + end + 1;
            continue;
        }

        // Opening tag: <name ...>
        if let Some(first) = rest.as_bytes().get(1)
            && first.is_ascii_alphabetic()
        {
            let Some(end) = find_tag_end(rest) else {
                // Unclosed tag at EOF: treat '<' as literal text.
                if !conv.in_pending_video() {
                    conv.push_collapsed_text("<");
                }
                pos = lt + 1;
                continue;
            };
            let inner = rest.get(1..end).unwrap_or_default();
            let name_end = inner
                .bytes()
                .position(|b| !(b.is_ascii_alphanumeric() || b == b'-' || b == b':'))
                .unwrap_or(inner.len());
            let name = inner
                .get(..name_end)
                .unwrap_or_default()
                .to_ascii_lowercase();
            let after_name = inner.get(name_end..).unwrap_or_default();
            // A valid HTML tag has whitespace, '/', or end-of-tag right after its name.
            let valid_delim = after_name.is_empty()
                || after_name
                    .as_bytes()
                    .first()
                    .is_some_and(|b| b.is_ascii_whitespace() || *b == b'/');
            if !valid_delim {
                if !conv.in_pending_video() {
                    conv.push_collapsed_text("<");
                }
                pos = lt + 1;
                continue;
            }
            let trimmed_after = after_name.trim_end();
            let self_closing = trimmed_after.ends_with('/') || is_void_tag(&name);
            let raw_attrs = trimmed_after.strip_suffix('/').unwrap_or(trimmed_after);

            if conv.in_pending_video() {
                conv.handle_pending_video_open(&name, raw_attrs, self_closing);
                pos = lt + end + 1;
                continue;
            }

            if name == "iframe" && conv.blocks_enabled() {
                conv.handle_iframe_block(raw_attrs);
            }

            if is_skipped_container(&name) && !self_closing {
                pos = skip_until_close(html, lt + end + 1, &name);
                continue;
            }

            conv.handle_open(&name, raw_attrs, self_closing);
            pos = lt + end + 1;
            continue;
        }

        // Bare '<' not starting a tag (e.g. "a < b" or "<3").
        if !conv.in_pending_video() {
            conv.push_collapsed_text("<");
        }
        pos = lt + 1;
    }
}

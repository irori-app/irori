//! Heading extraction, Markdown heading-block splitting, and reading-time
//! estimation shared by `Updates` (Steam BBCode) and `Press` (Reader Mode HTML).

use super::NewsBlock;

/// One navigable section heading inside a prepared [`NewsBlock`] sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewsHeading {
    /// Index of the corresponding [`NewsBlock::Heading`] inside `blocks`.
    pub block_idx: usize,
    /// Heading depth (`1`..=`3`).
    pub level: u8,
    /// Clean plain-text heading label for display and table of contents.
    pub text: String,
}

/// Split ATX headings (`#`, `##`, `###`) inside [`NewsBlock::Markdown`] blocks
/// (outside fenced code blocks) into dedicated [`NewsBlock::Heading`] entries
/// so readers can style section headers and attach scroll anchors for TOC jumps.
pub(crate) fn split_heading_blocks(blocks: Vec<NewsBlock>) -> Vec<NewsBlock> {
    let mut out = Vec::with_capacity(blocks.len());
    for block in blocks {
        match block {
            NewsBlock::Markdown(md) => split_markdown_headings(&md, &mut out),
            other => out.push(other),
        }
    }
    out
}

fn split_markdown_headings(md: &str, out: &mut Vec<NewsBlock>) {
    let mut buf = String::new();
    let mut in_fence = false;

    for line in md.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            push_line(&mut buf, line);
            continue;
        }
        if !in_fence && let Some((level, raw_title)) = parse_atx_heading(trimmed) {
            let clean = clean_heading_text(raw_title);
            if !clean.is_empty() {
                flush_markdown(&mut buf, out);
                out.push(NewsBlock::Heading { level, text: clean });
                continue;
            }
        }
        push_line(&mut buf, line);
    }
    flush_markdown(&mut buf, out);
}

fn push_line(buf: &mut String, line: &str) {
    if !buf.is_empty() {
        buf.push('\n');
    }
    buf.push_str(line);
}

fn flush_markdown(buf: &mut String, out: &mut Vec<NewsBlock>) {
    let trimmed = buf.trim();
    if !trimmed.is_empty() {
        out.push(NewsBlock::Markdown(trimmed.to_owned()));
    }
    buf.clear();
}

/// Parse an ATX Markdown heading of depth 1..=3 (`# `, `## `, `### `).
/// Deeper levels (`####`..`######`) stay inside Markdown prose so sub-subheadings
/// do not clutter the Table of Contents.
fn parse_atx_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=3).contains(&hashes) {
        return None;
    }
    let rest = trimmed.get(hashes..)?;
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim();
    if title.is_empty() {
        None
    } else {
        Some((u8::try_from(hashes).unwrap_or(2), title))
    }
}

/// Strip inline Markdown emphasis/code/link syntax from a heading label.
fn clean_heading_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '[' {
            // Convert `[label](url)` -> `label`.
            let mut label = String::new();
            let mut closed = false;
            for ch in chars.by_ref() {
                if ch == ']' {
                    closed = true;
                    break;
                }
                label.push(ch);
            }
            if closed && chars.peek() == Some(&'(') {
                chars.next();
                let mut depth = 1usize;
                for ch in chars.by_ref() {
                    if ch == '(' {
                        depth += 1;
                    } else if ch == ')' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                out.push_str(&label);
            } else {
                out.push('[');
                out.push_str(&label);
                if closed {
                    out.push(']');
                }
            }
            continue;
        }
        if matches!(c, '*' | '_' | '`' | '~') {
            continue;
        }
        out.push(c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Extract ordered section headings from a prepared [`NewsBlock`] slice for
/// `In this post` Table of Contents navigation.
pub fn extract_headings(blocks: &[NewsBlock]) -> Vec<NewsHeading> {
    blocks
        .iter()
        .enumerate()
        .filter_map(|(block_idx, block)| match block {
            NewsBlock::Heading { level, text } => Some(NewsHeading {
                block_idx,
                level: *level,
                text: text.clone(),
            }),
            _ => None,
        })
        .collect()
}

/// Estimate reading time in minutes (~200 words/min, minimum 1 min) from raw
/// HTML, BBCode, or plain-text article prose.
pub fn estimate_read_minutes(raw: &str) -> u32 {
    let mut in_angle = false;
    let mut in_bracket = false;
    let mut in_word = false;
    let mut words: u32 = 0;

    for ch in raw.chars() {
        if ch == '<' {
            in_angle = true;
            in_word = false;
            continue;
        }
        if ch == '>' && in_angle {
            in_angle = false;
            continue;
        }
        if ch == '[' {
            in_bracket = true;
            in_word = false;
            continue;
        }
        if ch == ']' && in_bracket {
            in_bracket = false;
            continue;
        }
        if in_angle || in_bracket {
            continue;
        }
        if ch.is_alphanumeric() {
            if !in_word {
                words = words.saturating_add(1);
                in_word = true;
            }
        } else {
            in_word = false;
        }
    }
    words.div_ceil(200).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_headings_outside_fences_and_extracts_toc() {
        let blocks = vec![NewsBlock::Markdown(
            concat!(
                "Intro paragraph.\n\n",
                "## **Major Update** Content\n\n",
                "- Item A\n\n",
                "```sh\n",
                "# Not a heading inside code\n",
                "```\n\n",
                "### [Blessings](https://example.com)\n\n",
                "Body text."
            )
            .into(),
        )];
        let split = split_heading_blocks(blocks);
        let toc = extract_headings(&split);
        assert_eq!(toc.len(), 2);
        assert_eq!(toc[0].level, 2);
        assert_eq!(toc[0].text, "Major Update Content");
        assert_eq!(toc[1].level, 3);
        assert_eq!(toc[1].text, "Blessings");
        assert!(matches!(
            &split[toc[0].block_idx],
            NewsBlock::Heading { level: 2, text } if text == "Major Update Content"
        ));
    }

    #[test]
    fn estimates_read_minutes_stripping_markup() {
        assert_eq!(estimate_read_minutes("<p>Short blurb.</p>"), 1);
        let words_450 = format!("<article><p>{}</p></article>", "word ".repeat(450));
        assert_eq!(estimate_read_minutes(&words_450), 3);
    }
}

//! Opening-tag dispatch for the HTML converter.

use crate::bbcode::{MAX_INLINE_IMAGES, NewsBlock};

use super::converter::{
    Converter, InlineFrame, InlineKind, ListKind, ListLevel, PendingHtmlVideo, TableBuilder,
};
use super::helpers::{
    canonical_media_key, consider_html_video_source, decode_entities, escape_alt,
    extract_youtube_video_id, format_markdown_url, is_block_tag, is_blocked_image_ext,
    is_youtube_thumbnail_url, parse_attrs,
};

impl Converter {
    pub(super) fn handle_open(&mut self, name: &str, raw_attrs: &str, self_closing: bool) {
        if self.pre_depth > 0 {
            if name == "pre" && !self_closing {
                self.pre_depth += 1;
            } else if name == "br" {
                self.pre_buf.push('\n');
            }
            return;
        }
        if self.code_depth > 0 && !self.handle_open_inside_code(name, self_closing) {
            return;
        }

        match name {
            "pre" if !self_closing => {
                self.flush_all_inline();
                self.pre_depth = 1;
                self.pre_buf.clear();
            }
            "code" if !self_closing => {
                self.code_depth = 1;
                self.code_buf.clear();
            }
            "br" => self.handle_open_br(),
            "hr" if !self.in_table_cell() => {
                self.flush_all_inline();
                self.ensure_blank_line();
                self.push_blockquote_prefix();
                self.out.push_str("---\n\n");
                self.at_list_item_start = false;
            }
            "img" => self.handle_open_img(raw_attrs),
            "video" if self.blocks_enabled() && !self.in_table_cell() => {
                self.handle_open_video(raw_attrs, self_closing);
            }
            "strong" | "b" if !self_closing => {
                self.push_inline_frame(InlineKind::Strong);
            }
            "em" | "i" if !self_closing => {
                self.push_inline_frame(InlineKind::Emphasis);
            }
            "del" | "s" | "strike" if !self_closing => {
                self.push_inline_frame(InlineKind::Strike);
            }
            "a" if !self_closing => {
                let attrs = parse_attrs(raw_attrs);
                let href = attrs
                    .into_iter()
                    .find(|(k, _)| k == "href")
                    .map(|(_, v)| decode_entities(&v).into_owned());
                self.push_inline_frame(InlineKind::Link(href));
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if !self_closing => {
                self.flush_all_inline();
                let level = name.as_bytes().get(1).copied().unwrap_or(b'2') - b'0';
                self.push_inline_frame(InlineKind::Heading(level));
            }
            "ul" if !self_closing && !self.in_table_cell() => {
                self.open_list(ListKind::Unordered, 2);
            }
            "ol" if !self_closing && !self.in_table_cell() => {
                let start = parse_attrs(raw_attrs)
                    .into_iter()
                    .find(|(k, _)| k == "start")
                    .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                    .unwrap_or(1);
                self.open_list(ListKind::Ordered(start), 3);
            }
            "li" => self.handle_open_li(),
            "blockquote" if !self_closing && !self.in_table_cell() => {
                self.flush_all_inline();
                self.ensure_blank_line();
                self.blockquote_depth += 1;
            }
            "table" if !self_closing => {
                if self.table.is_none() {
                    self.flush_all_inline();
                    self.table = Some(TableBuilder::default());
                } else {
                    self.nested_table_depth += 1;
                }
            }
            "tr" if !self_closing => {
                if self.nested_table_depth > 0 {
                    self.append_space_to_target();
                } else if self.table.is_some() {
                    self.finish_table_row();
                }
            }
            "td" | "th" if !self_closing => {
                if self.nested_table_depth > 0 {
                    self.append_space_to_target();
                } else if self.table.is_some() {
                    self.finish_table_cell();
                    if let Some(table) = self.table.as_mut() {
                        table.in_cell = true;
                    }
                }
            }
            tag if is_block_tag(tag) => {
                if self.in_table_cell() {
                    self.append_space_to_target();
                } else {
                    self.flush_all_inline();
                    if !self.at_list_item_start {
                        self.ensure_blank_line();
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_open_inside_code(&mut self, name: &str, self_closing: bool) -> bool {
        if name == "code" && !self_closing {
            self.code_depth += 1;
            return false;
        }
        if name == "br" {
            self.code_buf.push(' ');
            return false;
        }
        if is_block_tag(name)
            || matches!(
                name,
                "h1" | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "ul"
                    | "ol"
                    | "li"
                    | "blockquote"
                    | "table"
                    | "tr"
                    | "td"
                    | "th"
                    | "pre"
                    | "hr"
            )
        {
            self.code_depth = 0;
            self.flush_code();
            return true;
        }
        false
    }

    fn push_inline_frame(&mut self, kind: InlineKind) {
        self.inline_stack.push(InlineFrame {
            kind,
            buf: String::new(),
        });
    }

    fn open_list(&mut self, kind: ListKind, item_indent: usize) {
        self.flush_all_inline();
        if self.list_stack.is_empty() {
            self.ensure_blank_line();
        } else {
            self.ensure_newline();
        }
        self.list_stack.push(ListLevel { kind, item_indent });
    }

    fn handle_open_br(&mut self) {
        let in_heading = self
            .inline_stack
            .iter()
            .any(|f| matches!(f.kind, InlineKind::Heading(_)));
        if self.in_table_cell() || in_heading {
            self.append_space_to_target();
        } else if !self.inline_stack.is_empty() {
            // CommonMark emphasis and links cannot span a blank line;
            // emit at most a single hard line break inside an inline frame.
            let target = self.target_mut();
            let trimmed = target.trim_end_matches([' ', '\t']).len();
            target.truncate(trimmed);
            if !target.is_empty() && !target.ends_with('\n') {
                target.push_str("  \n");
            }
        } else {
            let target = self.target_mut();
            let trimmed = target.trim_end_matches([' ', '\t']).len();
            target.truncate(trimmed);
            if !target.is_empty() && !target.ends_with("\n\n") {
                if target.ends_with("  \n") {
                    target.truncate(target.len() - 3);
                    target.push_str("\n\n");
                } else if target.ends_with('\n') {
                    target.push('\n');
                } else {
                    target.push_str("  \n");
                }
            }
        }
    }

    fn handle_open_img(&mut self, raw_attrs: &str) {
        let attrs = parse_attrs(raw_attrs);
        let src = ["src", "data-src", "data-img-url"]
            .into_iter()
            .find_map(|key| {
                attrs
                    .iter()
                    .find(|(k, _)| k == key)
                    .map(|(_, v)| decode_entities(v).into_owned())
                    .and_then(|u| crate::web_url(&u))
            });
        let Some(url) = src else {
            return;
        };
        if self.blocks_enabled() && !self.in_table_cell() {
            let link_url = self.active_link_href();
            if let Some(yt_id) = link_url.as_deref().and_then(extract_youtube_video_id)
                && is_youtube_thumbnail_url(&url)
            {
                self.push_youtube_block(&yt_id);
                return;
            }
            if is_blocked_image_ext(&url) {
                return;
            }
            let key = format!("img:{}", canonical_media_key(&url));
            let should_push = self
                .collector
                .as_mut()
                .is_some_and(|c| c.media_count < MAX_INLINE_IMAGES && c.seen_media.insert(key));
            if should_push {
                self.flush_markdown_block();
                if let Some(collector) = self.collector.as_mut() {
                    collector.media_count += 1;
                    collector.blocks.push(NewsBlock::Image { url, link_url });
                }
            }
            return;
        }
        if is_blocked_image_ext(&url) {
            return;
        }
        let alt = attrs
            .iter()
            .find(|(k, _)| k == "alt")
            .map(|(_, v)| escape_alt(&decode_entities(v)))
            .unwrap_or_default();
        if self.inline_stack.is_empty()
            && !self.in_table_cell()
            && (self.out.is_empty() || self.out.ends_with('\n'))
        {
            self.push_line_prefix();
        }
        let target = self.target_mut();
        target.push_str("![");
        target.push_str(&alt);
        target.push_str("](");
        target.push_str(&format_markdown_url(&url));
        target.push(')');
        self.at_list_item_start = false;
    }

    fn handle_open_video(&mut self, raw_attrs: &str, self_closing: bool) {
        let attrs = parse_attrs(raw_attrs);
        let mut pending = PendingHtmlVideo {
            depth: 1,
            ..PendingHtmlVideo::default()
        };
        pending.poster_url = attrs
            .iter()
            .find(|(k, _)| k == "poster")
            .or_else(|| attrs.iter().find(|(k, _)| k == "data-poster"))
            .map(|(_, v)| decode_entities(v).into_owned())
            .and_then(|u| crate::web_url(&u))
            .filter(|u| !is_blocked_image_ext(u));
        consider_html_video_source(&mut pending, &attrs);
        if self_closing {
            if let Some(stream) = pending.stream_url {
                self.push_video_block(stream, pending.poster_url);
            }
        } else if let Some(collector) = self.collector.as_mut() {
            collector.pending_video = Some(pending);
        }
    }

    fn handle_open_li(&mut self) {
        if self.in_table_cell() {
            self.append_space_to_target();
            return;
        }
        self.flush_all_inline();
        self.ensure_newline();
        self.push_blockquote_prefix();
        let parent_indent: usize = self
            .list_stack
            .iter()
            .take(self.list_stack.len().saturating_sub(1))
            .map(|l| l.item_indent)
            .sum();
        for _ in 0..parent_indent {
            self.out.push(' ');
        }
        match self.list_stack.last_mut() {
            Some(level) => match &mut level.kind {
                ListKind::Ordered(n) => {
                    let marker = format!("{n}. ");
                    level.item_indent = marker.len();
                    self.out.push_str(&marker);
                    *n += 1;
                }
                ListKind::Unordered => {
                    level.item_indent = 2;
                    self.out.push_str("- ");
                }
            },
            None => self.out.push_str("- "),
        }
        self.in_list_item = true;
        self.at_list_item_start = true;
    }
}

//! Stateful HTML-to-Markdown and HTML-to-`NewsBlock` converter.

use std::collections::HashSet;

use crate::bbcode::{MAX_INLINE_IMAGES, NewsBlock};

use super::helpers::{
    append_collapsed, canonical_media_key, collapse_single_line, consider_html_video_source,
    decode_entities, extract_youtube_video_id, format_inline_code, format_markdown_url,
    is_block_tag, max_backtick_run, parse_attrs, split_edge_whitespace,
};
use super::web_links_only;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ListKind {
    Unordered,
    Ordered(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ListLevel {
    pub(super) kind: ListKind,
    pub(super) item_indent: usize,
}

pub(super) enum InlineKind {
    Strong,
    Emphasis,
    Strike,
    Link(Option<String>),
    Heading(u8),
}

pub(super) struct InlineFrame {
    pub(super) kind: InlineKind,
    pub(super) buf: String,
}

#[derive(Default)]
pub(super) struct TableBuilder {
    rows: Vec<Vec<String>>,
    current_row: Vec<String>,
    pub(super) in_cell: bool,
    cell_buf: String,
}

#[derive(Default)]
pub(super) struct PendingHtmlVideo {
    pub(super) stream_url: Option<String>,
    pub(super) stream_is_mp4: bool,
    pub(super) poster_url: Option<String>,
    pub(super) depth: usize,
}

pub(super) struct BlockCollector {
    pub(super) blocks: Vec<NewsBlock>,
    pub(super) seen_media: HashSet<String>,
    pub(super) media_count: usize,
    pub(super) pending_video: Option<PendingHtmlVideo>,
}

impl BlockCollector {
    pub(super) fn new(hero_image_url: Option<&str>) -> Self {
        let mut seen_media = HashSet::new();
        if let Some(hero) = hero_image_url.and_then(crate::web_url) {
            seen_media.insert(format!("img:{}", canonical_media_key(&hero)));
        }
        Self {
            blocks: Vec::new(),
            seen_media,
            media_count: 0,
            pending_video: None,
        }
    }
}

pub(super) struct Converter {
    pub(super) out: String,
    pub(super) inline_stack: Vec<InlineFrame>,
    pub(super) list_stack: Vec<ListLevel>,
    pub(super) in_list_item: bool,
    pub(super) at_list_item_start: bool,
    pub(super) blockquote_depth: usize,
    pub(super) pre_depth: usize,
    pub(super) pre_buf: String,
    pub(super) code_depth: usize,
    pub(super) code_buf: String,
    pub(super) table: Option<TableBuilder>,
    pub(super) nested_table_depth: usize,
    pub(super) collector: Option<BlockCollector>,
}

impl Converter {
    pub(super) fn new(capacity: usize) -> Self {
        Self::with_collector(capacity, None)
    }

    pub(super) fn with_collector(capacity: usize, collector: Option<BlockCollector>) -> Self {
        Self {
            out: String::with_capacity(capacity),
            inline_stack: Vec::new(),
            list_stack: Vec::new(),
            in_list_item: false,
            at_list_item_start: false,
            blockquote_depth: 0,
            pre_depth: 0,
            pre_buf: String::new(),
            code_depth: 0,
            code_buf: String::new(),
            table: None,
            nested_table_depth: 0,
            collector,
        }
    }

    pub(super) fn blocks_enabled(&self) -> bool {
        self.collector.is_some()
    }

    pub(super) fn in_pending_video(&self) -> bool {
        self.collector
            .as_ref()
            .is_some_and(|c| c.pending_video.is_some())
    }

    /// Remove a pending empty list marker (such as `- ` or `1. `) at the tail
    /// of `self.out` when a `<li>` contained only inline media blocks (even if
    /// an inner block wrapper like `</figure>` already emitted a newline).
    fn strip_empty_list_marker_tail(&mut self) {
        if !self.at_list_item_start || self.inline_stack.iter().any(|f| !f.buf.trim().is_empty()) {
            return;
        }
        let end = self.out.trim_end_matches('\n').len();
        let line_start = self
            .out
            .get(..end)
            .and_then(|s| s.rfind('\n'))
            .map_or(0, |p| p + 1);
        let tail = self.out.get(line_start..end).unwrap_or_default();
        let mut s = tail.trim_start_matches(' ');
        while let Some(rest) = s.strip_prefix("> ") {
            s = rest.trim_start_matches(' ');
        }
        let is_empty_marker = s == "-"
            || s == "- "
            || s.strip_suffix(". ")
                .or_else(|| s.strip_suffix('.'))
                .is_some_and(|digits| {
                    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
                });
        if is_empty_marker {
            self.out.truncate(line_start);
            self.in_list_item = false;
            self.at_list_item_start = false;
        }
    }

    pub(super) fn flush_markdown_block(&mut self) {
        if self.collector.is_none() {
            return;
        }
        if self.inline_stack.iter().any(|f| !f.buf.trim().is_empty()) {
            self.flush_all_inline();
        } else {
            self.strip_empty_list_marker_tail();
        }
        let raw = std::mem::take(&mut self.out);
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let safe = web_links_only(trimmed);
            if !safe.trim().is_empty()
                && let Some(collector) = self.collector.as_mut()
            {
                collector.blocks.push(NewsBlock::Markdown(safe));
            }
        }
        self.in_list_item = false;
        self.at_list_item_start = false;
    }

    pub(super) fn active_link_href(&self) -> Option<String> {
        self.inline_stack.iter().rev().find_map(|f| match &f.kind {
            InlineKind::Link(Some(href)) => crate::web_url(href),
            _ => None,
        })
    }

    pub(super) fn push_youtube_block(&mut self, video_id: &str) {
        if self.in_table_cell() {
            return;
        }
        let should_push = self.collector.as_mut().is_some_and(|c| {
            c.media_count < MAX_INLINE_IMAGES && c.seen_media.insert(format!("yt:{video_id}"))
        });
        if !should_push {
            return;
        }
        self.flush_markdown_block();
        if let Some(collector) = self.collector.as_mut() {
            collector.media_count += 1;
            collector.blocks.push(NewsBlock::YouTube {
                video_id: video_id.to_string(),
                watch_url: format!("https://www.youtube.com/watch?v={video_id}"),
                thumbnail_url: format!("https://i.ytimg.com/vi/{video_id}/maxresdefault.jpg"),
                fallback_thumbnail_url: format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
            });
        }
    }

    pub(super) fn push_video_block(&mut self, stream_url: String, poster_url: Option<String>) {
        if self.in_table_cell() || !stream_url.starts_with("https://") {
            return;
        }
        let key = format!("vid:{}", canonical_media_key(&stream_url));
        let should_push = self
            .collector
            .as_mut()
            .is_some_and(|c| c.media_count < MAX_INLINE_IMAGES && c.seen_media.insert(key));
        if !should_push {
            return;
        }
        self.flush_markdown_block();
        if let Some(collector) = self.collector.as_mut() {
            collector.media_count += 1;
            collector.blocks.push(NewsBlock::Video {
                stream_url,
                poster_url,
            });
        }
    }

    pub(super) fn handle_iframe_block(&mut self, raw_attrs: &str) {
        if !self.blocks_enabled() || self.in_table_cell() {
            return;
        }
        let attrs = parse_attrs(raw_attrs);
        let src = attrs
            .iter()
            .find(|(k, _)| k == "src")
            .or_else(|| attrs.iter().find(|(k, _)| k == "data-src"))
            .map(|(_, v)| decode_entities(v).into_owned());
        if let Some(video_id) = src.as_deref().and_then(extract_youtube_video_id) {
            self.push_youtube_block(&video_id);
        }
    }

    pub(super) fn handle_pending_video_open(
        &mut self,
        name: &str,
        raw_attrs: &str,
        self_closing: bool,
    ) {
        if name == "video" && !self_closing {
            if let Some(collector) = self.collector.as_mut()
                && let Some(pending) = collector.pending_video.as_mut()
            {
                pending.depth += 1;
            }
            return;
        }
        if name == "source" {
            let attrs = parse_attrs(raw_attrs);
            if let Some(collector) = self.collector.as_mut()
                && let Some(pending) = collector.pending_video.as_mut()
            {
                consider_html_video_source(pending, &attrs);
            }
        }
    }

    pub(super) fn handle_pending_video_close(&mut self, name: &str) {
        if name != "video" {
            return;
        }
        let finished = if let Some(collector) = self.collector.as_mut()
            && let Some(pending) = collector.pending_video.as_mut()
        {
            pending.depth = pending.depth.saturating_sub(1);
            if pending.depth == 0 {
                collector.pending_video.take()
            } else {
                None
            }
        } else {
            None
        };
        if let Some(done) = finished
            && let Some(stream) = done.stream_url
        {
            self.push_video_block(stream, done.poster_url);
        }
    }

    /// The buffer currently receiving inline output.
    pub(super) fn target_mut(&mut self) -> &mut String {
        if let Some(frame) = self.inline_stack.last_mut() {
            &mut frame.buf
        } else if let Some(table) = self.table.as_mut()
            && table.in_cell
        {
            &mut table.cell_buf
        } else {
            &mut self.out
        }
    }

    pub(super) fn in_table_cell(&self) -> bool {
        self.table.as_ref().is_some_and(|t| t.in_cell)
    }

    pub(super) fn push_blockquote_prefix(&mut self) {
        if self.blockquote_depth > 0 && self.inline_stack.is_empty() && !self.in_table_cell() {
            for _ in 0..self.blockquote_depth {
                self.out.push_str("> ");
            }
        }
    }

    pub(super) fn push_line_prefix(&mut self) {
        if !self.inline_stack.is_empty() || self.in_table_cell() {
            return;
        }
        self.push_blockquote_prefix();
        if self.in_list_item && !self.at_list_item_start {
            let indent: usize = self.list_stack.iter().map(|l| l.item_indent).sum();
            for _ in 0..indent {
                self.out.push(' ');
            }
        }
    }

    pub(super) fn ensure_blank_line(&mut self) {
        if self.in_table_cell() {
            return;
        }
        let trimmed_len = self.out.trim_end_matches([' ', '\t']).len();
        self.out.truncate(trimmed_len);
        if self.out.is_empty() {
            return;
        }
        if self.out.ends_with("\n\n") {
            return;
        }
        if self.out.ends_with('\n') {
            self.out.push('\n');
        } else {
            self.out.push_str("\n\n");
        }
        self.at_list_item_start = false;
    }

    pub(super) fn ensure_newline(&mut self) {
        if self.in_table_cell() {
            return;
        }
        let trimmed_len = self.out.trim_end_matches([' ', '\t']).len();
        self.out.truncate(trimmed_len);
        if self.out.is_empty() || self.out.ends_with('\n') {
            return;
        }
        self.out.push('\n');
    }

    pub(super) fn push_collapsed_text(&mut self, text: &str) {
        let decoded = decode_entities(text);
        if self.pre_depth > 0 {
            self.pre_buf.push_str(&decoded);
            return;
        }
        if self.code_depth > 0 {
            append_collapsed(&mut self.code_buf, &decoded, false);
            return;
        }
        let at_line_start = self.inline_stack.is_empty()
            && !self.in_table_cell()
            && (self.out.is_empty() || self.out.ends_with('\n'));
        if at_line_start && decoded.trim().is_empty() {
            return;
        }
        if at_line_start {
            self.push_line_prefix();
        }
        let target = self.target_mut();
        append_collapsed(target, &decoded, true);
        if !decoded.trim().is_empty() {
            self.at_list_item_start = false;
        }
    }

    pub(super) fn flush_code(&mut self) {
        let content = self.code_buf.trim().to_string();
        self.code_buf.clear();
        if content.is_empty() {
            return;
        }
        let formatted = format_inline_code(&content);
        if self.inline_stack.is_empty()
            && !self.in_table_cell()
            && (self.out.is_empty() || self.out.ends_with('\n'))
        {
            self.push_line_prefix();
        }
        self.target_mut().push_str(&formatted);
        self.at_list_item_start = false;
    }

    fn flush_pre(&mut self) {
        let raw = std::mem::take(&mut self.pre_buf);
        let body = raw
            .strip_prefix("\r\n")
            .or_else(|| raw.strip_prefix('\n'))
            .unwrap_or(&raw)
            .replace("\r\n", "\n");
        let body = body.trim_end_matches('\n');
        if body.is_empty() {
            return;
        }
        if self.in_table_cell() {
            let single = body.replace('\n', " ");
            let formatted = format_inline_code(single.trim());
            self.target_mut().push_str(&formatted);
            return;
        }
        self.flush_all_inline();
        self.ensure_blank_line();
        let fence_len = max_backtick_run(body).max(2) + 1;
        let fence: String = "`".repeat(fence_len);
        self.push_blockquote_prefix();
        self.out.push_str(&fence);
        self.out.push('\n');
        for line in body.split('\n') {
            self.push_blockquote_prefix();
            self.out.push_str(line);
            self.out.push('\n');
        }
        self.push_blockquote_prefix();
        self.out.push_str(&fence);
        self.out.push_str("\n\n");
        self.at_list_item_start = false;
    }

    fn close_inline_frame(&mut self, frame: InlineFrame) {
        match frame.kind {
            InlineKind::Heading(level) => {
                let text = collapse_single_line(&frame.buf);
                if text.is_empty() {
                    return;
                }
                if self.in_table_cell() {
                    let target = self.target_mut();
                    if !target.is_empty() && !target.ends_with(' ') {
                        target.push(' ');
                    }
                    target.push_str("**");
                    target.push_str(&text);
                    target.push_str("**");
                    return;
                }
                self.ensure_blank_line();
                self.push_blockquote_prefix();
                for _ in 0..level.clamp(1, 6) {
                    self.out.push('#');
                }
                self.out.push(' ');
                self.out.push_str(&text);
                self.out.push_str("\n\n");
                self.at_list_item_start = false;
            }
            InlineKind::Strong => self.emit_wrapped(&frame.buf, "**"),
            InlineKind::Emphasis => self.emit_wrapped(&frame.buf, "*"),
            InlineKind::Strike => self.emit_wrapped(&frame.buf, "~~"),
            InlineKind::Link(href) => {
                let (lead, core, trail) = split_edge_whitespace(&frame.buf);
                if core.is_empty() {
                    if !lead.is_empty() || !trail.is_empty() {
                        self.append_space_to_target();
                    }
                    return;
                }
                let formatted = match href.and_then(|u| crate::web_url(&u)) {
                    Some(url) => format!("[{core}]({})", format_markdown_url(&url)),
                    None => core.to_string(),
                };
                if self.inline_stack.is_empty()
                    && !self.in_table_cell()
                    && (self.out.is_empty() || self.out.ends_with('\n'))
                {
                    self.push_line_prefix();
                }
                let target = self.target_mut();
                if !lead.is_empty() && !target.is_empty() && !target.ends_with([' ', '\n']) {
                    target.push(' ');
                }
                target.push_str(&formatted);
                if !trail.is_empty() {
                    target.push(' ');
                }
                self.at_list_item_start = false;
            }
        }
    }

    fn emit_wrapped(&mut self, buf: &str, marker: &str) {
        let (lead, core, trail) = split_edge_whitespace(buf);
        if core.is_empty() {
            if !lead.is_empty() || !trail.is_empty() {
                self.append_space_to_target();
            }
            return;
        }
        if self.inline_stack.is_empty()
            && !self.in_table_cell()
            && (self.out.is_empty() || self.out.ends_with('\n'))
        {
            self.push_line_prefix();
        }
        let target = self.target_mut();
        if !lead.is_empty() && !target.is_empty() && !target.ends_with([' ', '\n']) {
            target.push(' ');
        }
        target.push_str(marker);
        target.push_str(core);
        target.push_str(marker);
        if !trail.is_empty() {
            target.push(' ');
        }
        self.at_list_item_start = false;
    }

    pub(super) fn append_space_to_target(&mut self) {
        let target = self.target_mut();
        if !target.is_empty() && !target.ends_with([' ', '\n']) {
            target.push(' ');
        }
    }

    fn pop_matching_inline(&mut self, predicate: impl Fn(&InlineKind) -> bool) {
        if let Some(pos) = self.inline_stack.iter().rposition(|f| predicate(&f.kind)) {
            while self.inline_stack.len() > pos {
                if let Some(frame) = self.inline_stack.pop() {
                    self.close_inline_frame(frame);
                }
            }
        }
    }

    pub(super) fn flush_all_inline(&mut self) {
        if self.code_depth > 0 {
            self.code_depth = 0;
            self.flush_code();
        }
        while let Some(frame) = self.inline_stack.pop() {
            self.close_inline_frame(frame);
        }
    }

    pub(super) fn finish_table_cell(&mut self) {
        self.flush_all_inline();
        if let Some(table) = self.table.as_mut()
            && table.in_cell
        {
            let cell = collapse_single_line(&table.cell_buf).replace('|', "\\|");
            table.cell_buf.clear();
            table.in_cell = false;
            table.current_row.push(cell);
        }
    }

    pub(super) fn finish_table_row(&mut self) {
        self.finish_table_cell();
        if let Some(table) = self.table.as_mut()
            && !table.current_row.is_empty()
        {
            let row = std::mem::take(&mut table.current_row);
            table.rows.push(row);
        }
    }

    fn finish_table(&mut self) {
        self.finish_table_row();
        let Some(table) = self.table.take() else {
            return;
        };
        let cols = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        self.ensure_blank_line();
        for (row_ix, row) in table.rows.iter().enumerate() {
            self.push_blockquote_prefix();
            self.out.push('|');
            for col in 0..cols {
                self.out.push(' ');
                if let Some(cell) = row.get(col) {
                    self.out.push_str(cell);
                }
                self.out.push_str(" |");
            }
            self.out.push('\n');
            if row_ix == 0 {
                self.push_blockquote_prefix();
                self.out.push('|');
                for _ in 0..cols {
                    self.out.push_str(" --- |");
                }
                self.out.push('\n');
            }
        }
        self.out.push('\n');
        self.at_list_item_start = false;
    }

    pub(super) fn handle_close(&mut self, name: &str) {
        if self.pre_depth > 0 {
            if name == "pre" {
                self.pre_depth -= 1;
                if self.pre_depth == 0 {
                    self.flush_pre();
                }
            }
            return;
        }
        if self.code_depth > 0 {
            if name == "code" {
                self.code_depth -= 1;
                if self.code_depth == 0 {
                    self.flush_code();
                }
                return;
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
                )
            {
                self.code_depth = 0;
                self.flush_code();
            } else {
                return;
            }
        }

        match name {
            "strong" | "b" => self.pop_matching_inline(|k| matches!(k, InlineKind::Strong)),
            "em" | "i" => self.pop_matching_inline(|k| matches!(k, InlineKind::Emphasis)),
            "del" | "s" | "strike" => self.pop_matching_inline(|k| matches!(k, InlineKind::Strike)),
            "a" => self.pop_matching_inline(|k| matches!(k, InlineKind::Link(_))),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = name.as_bytes()[1] - b'0';
                self.pop_matching_inline(|k| matches!(k, InlineKind::Heading(l) if *l == level));
            }
            "ul" | "ol" if !self.in_table_cell() => {
                self.flush_all_inline();
                self.list_stack.pop();
                if self.list_stack.is_empty() {
                    self.in_list_item = false;
                    self.ensure_blank_line();
                } else {
                    self.ensure_newline();
                }
            }
            "li" if !self.in_table_cell() => {
                self.flush_all_inline();
                if self.blocks_enabled() {
                    self.strip_empty_list_marker_tail();
                }
                self.ensure_newline();
                self.in_list_item = false;
                self.at_list_item_start = false;
            }
            "blockquote" if !self.in_table_cell() => {
                self.flush_all_inline();
                self.blockquote_depth = self.blockquote_depth.saturating_sub(1);
                self.ensure_blank_line();
            }
            "td" | "th" => {
                if self.nested_table_depth > 0 {
                    self.append_space_to_target();
                } else {
                    self.finish_table_cell();
                }
            }
            "tr" => {
                if self.nested_table_depth > 0 {
                    self.append_space_to_target();
                } else {
                    self.finish_table_row();
                }
            }
            "table" => {
                if self.nested_table_depth > 0 {
                    self.nested_table_depth -= 1;
                    self.append_space_to_target();
                } else {
                    self.finish_table();
                }
            }
            tag if is_block_tag(tag) => {
                if self.in_table_cell() {
                    self.append_space_to_target();
                } else {
                    self.flush_all_inline();
                    if self.list_stack.is_empty() {
                        self.ensure_blank_line();
                    } else {
                        self.ensure_newline();
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn finish(mut self) -> String {
        if self.pre_depth > 0 {
            self.pre_depth = 0;
            self.flush_pre();
        }
        if self.table.is_some() {
            self.finish_table();
        }
        self.flush_all_inline();
        self.out.trim().to_string()
    }

    pub(super) fn finish_blocks(mut self) -> Vec<NewsBlock> {
        if let Some(done) = self.collector.as_mut().and_then(|c| c.pending_video.take())
            && let Some(stream) = done.stream_url
        {
            self.push_video_block(stream, done.poster_url);
        }
        if self.pre_depth > 0 {
            self.pre_depth = 0;
            self.flush_pre();
        }
        if self.table.is_some() {
            self.finish_table();
        }
        self.flush_all_inline();
        self.strip_empty_list_marker_tail();
        self.flush_markdown_block();
        self.collector.map(|c| c.blocks).unwrap_or_default()
    }
}

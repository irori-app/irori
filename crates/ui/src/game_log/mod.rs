//! Log parsing, filtering, highlighting, harmless-entry classification, and
//! event-driven tailing shared by [`crate::log_viewer::LogViewer`] and Big
//! Picture's log panel.

use gpui_kit::SharedString;

use crate::i18n::t;

/// Bytes read from the end of a log file.
pub const TAIL_BYTES: u64 = 1024 * 1024;

/// Severity of a log line, for colouring and level filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LineLevel {
    Info,
    Warning,
    Error,
}

/// Level filter applied by [`crate::log_viewer::LogViewer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LevelFilter {
    All,
    Errors,
    Warnings,
}

impl LineLevel {
    /// Classify a raw log line from `tracing`, Wine/Proton, DXVK/vkd3d or
    /// generic game output without false positives on words like `override`,
    /// `deferred` or `stderr`.
    pub fn of(line: &str) -> Self {
        let trimmed = line.trim_start();
        if let Some(level) = tracing_level(trimmed) {
            return level;
        }
        if let Some(level) = wine_level(trimmed) {
            return level;
        }
        if let Some(level) = dxvk_level(trimmed) {
            return level;
        }
        let upper = trimmed.to_ascii_uppercase();
        if has_word(&upper, "ERROR")
            || has_word(&upper, "FATAL")
            || has_word(&upper, "PANIC")
            || upper.contains(":ERR:")
            || upper.contains("[ERR")
        {
            LineLevel::Error
        } else if has_word(&upper, "WARN")
            || has_word(&upper, "WARNING")
            || upper.contains("FIXME:")
        {
            LineLevel::Warning
        } else {
            LineLevel::Info
        }
    }
}

/// Structured fields extracted from a single log line.
#[derive(Debug, Clone)]
pub struct ParsedLine {
    /// Zero-based line index within the loaded tail.
    pub index: usize,
    pub raw: SharedString,
    pub ts_full: Option<SharedString>,
    pub ts_short: Option<SharedString>,
    pub level: LineLevel,
    pub module: SharedString,
    pub module_short: SharedString,
    pub message: SharedString,
    /// Stable hash of `(level, module, message)` for collapsing repeated runs.
    pub dedupe_key: u64,
}

/// One row shown in the viewer, possibly collapsing consecutive duplicates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayRow {
    pub entry_idx: usize,
    pub last_idx: usize,
    pub count: usize,
}

/// A loaded log tail (kept for Big Picture and launch-problem callers).
#[derive(Debug, Clone, Default)]
pub struct LogTail {
    pub lines: Vec<(LineLevel, SharedString)>,
    /// Earlier content was cut off.
    pub truncated: bool,
}

/// A loaded structured log tail for the unified viewer.
#[derive(Debug, Clone, Default)]
pub struct ParsedTail {
    pub lines: Vec<ParsedLine>,
    pub file_size: u64,
    pub truncated: bool,
}

/// Parse one raw log line into structured fields.
pub fn parse_line(index: usize, raw: &str) -> ParsedLine {
    let trimmed = raw.trim_end_matches('\r');
    if let Some((ts_full, ts_short, level, module, message)) = parse_tracing_line(trimmed) {
        return build_parsed(
            index,
            trimmed,
            Some(ts_full),
            Some(ts_short),
            level,
            module,
            message,
        );
    }
    if let Some((level, module, message)) = parse_wine_line(trimmed) {
        return build_parsed(index, trimmed, None, None, level, &module, &message);
    }
    if let Some((level, module, message)) = parse_dxvk_line(trimmed) {
        return build_parsed(index, trimmed, None, None, level, module, message);
    }
    let level = LineLevel::of(trimmed);
    build_parsed(index, trimmed, None, None, level, "output", trimmed)
}

fn build_parsed(
    index: usize,
    raw: &str,
    ts_full: Option<&str>,
    ts_short: Option<&str>,
    level: LineLevel,
    module: &str,
    message: &str,
) -> ParsedLine {
    let dedupe_key = fnv1a_hash(level, module, message);
    ParsedLine {
        index,
        raw: SharedString::from(raw.to_string()),
        ts_full: ts_full.map(|s| SharedString::from(s.to_string())),
        ts_short: ts_short.map(|s| SharedString::from(s.to_string())),
        level,
        module: SharedString::from(module.to_string()),
        module_short: SharedString::from(shorten_module(module)),
        message: SharedString::from(message.to_string()),
        dedupe_key,
    }
}

/// Shorten deeply nested Rust module paths (`gpui_linux::linux::platform` ->
/// `gpui_linux::platform`) while keeping short targets intact.
pub fn shorten_module(module: &str) -> String {
    let mut parts = module.split("::");
    let Some(first) = parts.next() else {
        return String::new();
    };
    let rest: Vec<&str> = parts.collect();
    if rest.len() <= 1 {
        return module.to_string();
    }
    match rest.last() {
        Some(last) => format!("{first}::{last}"),
        None => module.to_string(),
    }
}

fn fnv1a_hash(level: LineLevel, module: &str, message: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(&mut h, &[level as u8, 0xff]);
    mix(&mut h, module.as_bytes());
    mix(&mut h, &[0xff]);
    mix(&mut h, message.as_bytes());
    h
}

/// Stable color bucket (`0..6`) for a module tag.
pub fn module_color_bucket(module: &str) -> usize {
    let mut h: u64 = 5381;
    for b in module.bytes() {
        h = h.wrapping_mul(33).wrapping_add(u64::from(b));
    }
    (h as usize) % 6
}

fn has_word(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let n = needle.len();
    let mut offset = 0;
    while let Some(pos) = haystack[offset..].find(needle) {
        let start = offset + pos;
        let end = start + n;
        let left_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        offset = start + 1;
    }
    false
}

fn tracing_level(line: &str) -> Option<LineLevel> {
    parse_tracing_line(line).map(|(_, _, level, _, _)| level)
}

fn parse_tracing_line(line: &str) -> Option<(&str, &str, LineLevel, &str, &str)> {
    // Expects RFC-3339 timestamp prefix: `YYYY-MM-DDTHH:MM:SS...Z`
    if line.len() < 24 || !line.is_char_boundary(19) {
        return None;
    }
    let b = line.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let ts_end = line.find(char::is_whitespace)?;
    let ts_full = &line[..ts_end];
    if !ts_full.ends_with('Z') && !ts_full.contains('+') {
        return None;
    }
    let ts_short = ts_full.get(11..19)?;
    let rest = line[ts_end..].trim_start();
    let lvl_end = rest.find(char::is_whitespace)?;
    let level = match &rest[..lvl_end] {
        "ERROR" => LineLevel::Error,
        "WARN" => LineLevel::Warning,
        "INFO" | "DEBUG" | "TRACE" => LineLevel::Info,
        _ => return None,
    };
    let after_lvl = rest[lvl_end..].trim_start();
    let (module, message) = split_tracing_target(after_lvl)?;
    if module.is_empty() || module.contains(char::is_whitespace) {
        return None;
    }
    Some((ts_full, ts_short, level, module, message.trim_start()))
}

fn split_tracing_target(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b':' {
            if bytes.get(i + 1) == Some(&b':') {
                i += 2;
                continue;
            }
            return Some((&s[..i], &s[i + 1..]));
        }
        if bytes[i].is_ascii_whitespace() {
            return None;
        }
        i += 1;
    }
    None
}

fn wine_level(line: &str) -> Option<LineLevel> {
    parse_wine_line(line).map(|(level, _, _)| level)
}

fn parse_wine_line(line: &str) -> Option<(LineLevel, String, String)> {
    // Format: `0124:err:module:import_dll ...` or `0124:fixme:ntdll:...`
    let (tid, rest) = line.split_once(':')?;
    if tid.len() != 4 || !tid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let (kind, rest) = rest.split_once(':')?;
    let level = if kind.eq_ignore_ascii_case("err") {
        LineLevel::Error
    } else if kind.eq_ignore_ascii_case("warn") || kind.eq_ignore_ascii_case("fixme") {
        LineLevel::Warning
    } else if kind.eq_ignore_ascii_case("trace") {
        LineLevel::Info
    } else {
        return None;
    };
    let (channel, body) = rest.split_once(':')?;
    if channel.is_empty() || channel.contains(char::is_whitespace) {
        return None;
    }
    let module = format!("wine:{channel}");
    let message = if kind.eq_ignore_ascii_case("fixme") {
        format!("fixme:{body}")
    } else {
        body.trim_start().to_string()
    };
    Some((level, module, message))
}

fn dxvk_level(line: &str) -> Option<LineLevel> {
    parse_dxvk_line(line).map(|(level, _, _)| level)
}

fn parse_dxvk_line(line: &str) -> Option<(LineLevel, &'static str, &str)> {
    let (prefix, body) = line.split_once(':')?;
    if !body.starts_with(' ') {
        return None;
    }
    let level = match prefix.to_ascii_lowercase().as_str() {
        "err" | "error" => LineLevel::Error,
        "warn" => LineLevel::Warning,
        "info" => LineLevel::Info,
        _ => return None,
    };
    let msg = body.trim_start();
    let module = if msg.to_ascii_lowercase().contains("vkd3d") {
        "vkd3d"
    } else {
        "dxvk"
    };
    Some((level, module, msg))
}

/// Decode bytes that may start mid-UTF-8 sequence, dropping a partial first
/// line when the read started mid-file.
pub fn decode_tail(bytes: &[u8], started_mid_file: bool) -> String {
    let skip = bytes
        .iter()
        .take(4)
        .take_while(|b| (**b & 0xC0) == 0x80)
        .count();
    let text = String::from_utf8_lossy(&bytes[skip..]);
    if !started_mid_file {
        return text.into_owned();
    }
    match text.find('\n') {
        Some(i) => text[i + 1..].to_string(),
        None => text.into_owned(),
    }
}

/// Split the tail of a log into lines, dropping a partial first line when
/// the read started mid-file, and keeping at most `max` lines.
pub fn parse_tail(text: &str, started_mid_file: bool, max: usize) -> LogTail {
    let mut lines: Vec<&str> = text.lines().collect();
    let mut truncated = started_mid_file;
    if started_mid_file && !lines.is_empty() {
        lines.remove(0);
    }
    if lines.len() > max {
        lines.drain(..lines.len() - max);
        truncated = true;
    }
    LogTail {
        lines: lines
            .into_iter()
            .map(|l| (LineLevel::of(l), SharedString::from(l.to_string())))
            .collect(),
        truncated,
    }
}

/// Parse the tail of a file into structured lines, keeping at most `max` lines.
pub fn parse_structured_tail(
    text: &str,
    file_size: u64,
    started_mid_file: bool,
    max: usize,
) -> ParsedTail {
    let all: Vec<&str> = text.lines().collect();
    let truncated = started_mid_file || all.len() > max;
    let start = all.len().saturating_sub(max);
    let lines = all[start..]
        .iter()
        .enumerate()
        .map(|(i, l)| parse_line(i, l))
        .collect();
    ParsedTail {
        lines,
        file_size,
        truncated,
    }
}

/// Friendly, localized source label for a technical log module (`irori_epic::extra` -> `Epic`,
/// `gpui_windows::direct...` -> `Interface`, `output` -> `Game`). Falls back to [`shorten_module`].
pub fn friendly_source(module: &str) -> SharedString {
    let m = module.trim();
    if m.is_empty() || m == "output" {
        return t("ui.logs.source.game");
    }
    if m == "irori" || m.starts_with("irori::") {
        return t("ui.logs.source.irori");
    }
    if m.starts_with("irori_epic") {
        return SharedString::new_static("Epic");
    }
    if m.starts_with("irori_gog") || m.starts_with("irori_comet") {
        return SharedString::new_static("GOG");
    }
    if m.starts_with("irori_steam") {
        return SharedString::new_static("Steam");
    }
    if m.starts_with("irori_amazon") {
        return SharedString::new_static("Amazon");
    }
    if m.starts_with("irori_itch") {
        return SharedString::new_static("itch.io");
    }
    if m.starts_with("irori_xbox") {
        return SharedString::new_static("Xbox");
    }
    if m.starts_with("irori_psn") {
        return SharedString::new_static("PlayStation");
    }
    if m.starts_with("irori_emulation") || m.starts_with("irori_engines") {
        return t("ui.logs.source.emulation");
    }
    if m.starts_with("gpui") || m.starts_with("irori_ui") {
        return t("ui.logs.source.interface");
    }
    if m.starts_with("irori_runtime") || m.starts_with("wine:") {
        return SharedString::new_static("Wine");
    }
    if m == "dxvk" || m == "vkd3d" {
        return t("ui.logs.source.graphics");
    }
    if m.starts_with("irori_services::ffmpeg") {
        return t("ui.logs.source.media");
    }
    if m.starts_with("irori_services") || m.starts_with("irori_core") {
        return t("ui.logs.source.irori");
    }
    SharedString::from(shorten_module(m))
}

/// If `line` is a well-known benign warning/error (e.g. Epic catalog 404 or
/// failed cover art fetch), returns the i18n key of its one-sentence
/// explanation. Harmless entries are rendered neutrally and excluded from the
/// session verdict and the "Problems" filter.
pub fn known_harmless(line: &ParsedLine) -> Option<&'static str> {
    if line.level == LineLevel::Info {
        return None;
    }
    let m = line.module.as_ref();
    let msg = line.message.as_ref();
    if m.starts_with("irori_epic") && msg.contains("404 Not Found") {
        return Some("ui.logs.harmless.epic_404");
    }
    if m.starts_with("gpui::asset_cache") && msg.contains("Failed to load asset") {
        return Some("ui.logs.harmless.image_load");
    }
    if (m.starts_with("irori_extras")
        || m.starts_with("irori_epic::extra")
        || m.starts_with("irori_gog::extra"))
        && (msg.contains("dns error")
            || msg.contains("error sending request")
            || msg.contains("timed out"))
    {
        return Some("ui.logs.harmless.metadata_offline");
    }
    if msg.contains("radv is not a conformant Vulkan implementation") {
        return Some("ui.logs.harmless.radv_nonconformant");
    }
    if msg.contains("ProtonFixes") && msg.contains("Skipping fix execution") {
        return Some("ui.logs.harmless.protonfixes_skip");
    }
    if msg.contains("Services\\winebth") || msg.contains("Services\\\\winebth") {
        return Some("ui.logs.harmless.wine_bluetooth");
    }
    if msg.contains("OpenXR: Unable to get required Vulkan") {
        return Some("ui.logs.harmless.openxr_vulkan");
    }
    None
}

/// High-level summary of real issues in a log (excluding launch headers, Wine
/// `fixme:` noise, and [`known_harmless`] entries).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Verdict {
    pub errors: usize,
    pub warnings: usize,
    pub harmless: usize,
}

impl Verdict {
    pub fn problems(self) -> usize {
        self.errors + self.warnings
    }
}

/// Compute the [`Verdict`] for `lines` starting at `output_start`.
pub fn verdict(lines: &[ParsedLine], output_start: usize) -> Verdict {
    let mut out = Verdict::default();
    for line in lines.iter().skip(output_start) {
        if is_wine_noise(line) {
            continue;
        }
        if known_harmless(line).is_some() {
            out.harmless += 1;
            continue;
        }
        match line.level {
            LineLevel::Error => out.errors += 1,
            LineLevel::Warning => out.warnings += 1,
            LineLevel::Info => {}
        }
    }
    out
}

/// Filter structured lines (always hiding the launch header and Wine `fixme:`
/// noise and always collapsing consecutive duplicates). When `only_problems` is
/// true, keeps only non-harmless warnings and errors.
pub fn build_rows(
    lines: &[ParsedLine],
    output_start: usize,
    only_problems: bool,
    query: &str,
) -> Vec<DisplayRow> {
    let q = query.trim().to_lowercase();
    let mut out: Vec<DisplayRow> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        if idx < output_start || is_wine_noise(line) {
            continue;
        }
        if only_problems && (line.level == LineLevel::Info || known_harmless(line).is_some()) {
            continue;
        }
        if !q.is_empty() && !line.raw.to_lowercase().contains(&q) {
            continue;
        }
        if let Some(prev) = out.last_mut()
            && lines[prev.entry_idx].dedupe_key == line.dedupe_key
        {
            prev.count += 1;
            prev.last_idx = idx;
            continue;
        }
        out.push(DisplayRow {
            entry_idx: idx,
            last_idx: idx,
            count: 1,
        });
    }
    out
}

/// Filter structured lines by [`LevelFilter`] (`All`, `Errors`, `Warnings`),
/// optionally hiding [`known_harmless`] entries and collapsing consecutive duplicates.
pub fn build_rows_filtered(
    lines: &[ParsedLine],
    output_start: usize,
    filter: LevelFilter,
    hide_harmless: bool,
    query: &str,
) -> Vec<DisplayRow> {
    let q = query.trim().to_lowercase();
    let mut out: Vec<DisplayRow> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        if idx < output_start || is_wine_noise(line) {
            continue;
        }
        let harmless = known_harmless(line).is_some();
        match filter {
            LevelFilter::All => {
                if hide_harmless && harmless {
                    continue;
                }
            }
            LevelFilter::Errors => {
                if line.level != LineLevel::Error || harmless {
                    continue;
                }
            }
            LevelFilter::Warnings => {
                if line.level != LineLevel::Warning || (hide_harmless && harmless) {
                    continue;
                }
            }
        }
        if !q.is_empty() && !line.raw.to_lowercase().contains(&q) {
            continue;
        }
        if let Some(prev) = out.last_mut()
            && lines[prev.entry_idx].dedupe_key == line.dedupe_key
        {
            prev.count += 1;
            prev.last_idx = idx;
            continue;
        }
        out.push(DisplayRow {
            entry_idx: idx,
            last_idx: idx,
            count: 1,
        });
    }
    out
}

/// Returns `true` if at least one visible row carries a parsed timestamp.
pub fn has_any_timestamp(lines: &[ParsedLine], rows: &[DisplayRow]) -> bool {
    rows.iter()
        .any(|r| lines.get(r.entry_idx).is_some_and(|l| l.ts_short.is_some()))
}

/// Concise summary extracted from Irori's game log header (before `Launch command:`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchSummary {
    /// Index of the first line after `Launch command:`, or `0` if none.
    pub output_start: usize,
    /// Runtime/Proton name parsed from the header, when present.
    pub runtime: Option<SharedString>,
    /// Launch command line, when present.
    pub command: Option<SharedString>,
    /// Number of raw header lines hidden in Easy mode.
    pub header_lines: usize,
}

/// Extract a concise [`LaunchSummary`] from structured log lines.
pub fn extract_launch_summary(lines: &[ParsedLine]) -> LaunchSummary {
    let output_start = lines
        .iter()
        .enumerate()
        .rfind(|(_, l)| l.raw.starts_with("Launch command:"))
        .map_or(0, |(i, _)| i + 1);
    if output_start == 0 {
        return LaunchSummary::default();
    }
    let command = lines
        .get(output_start.saturating_sub(1))
        .map(|l| {
            SharedString::from(
                l.raw
                    .trim_start_matches("Launch command:")
                    .trim()
                    .to_string(),
            )
        })
        .filter(|s| !s.is_empty());
    let runtime = lines[..output_start].iter().find_map(|l| {
        let raw = l.raw.as_ref();
        if let Some(rest) = raw
            .strip_prefix("Wine version:")
            .or_else(|| raw.strip_prefix("Proton:"))
        {
            let v = rest.trim();
            return (!v.is_empty()).then(|| SharedString::from(v.to_string()));
        }
        if let Some(at) = raw.find("\"wineVersion\"") {
            let tail = &raw[at..];
            if let Some(n_at) = tail.find("\"name\":\"") {
                let after = &tail[n_at + 8..];
                if let Some(end) = after.find('"') {
                    let name = after[..end].trim();
                    if !name.is_empty() {
                        return Some(SharedString::from(name.to_string()));
                    }
                }
            }
        }
        None
    });
    LaunchSummary {
        output_start,
        runtime,
        command,
        header_lines: output_start,
    }
}

/// Whether `line` is noisy Wine `fixme:` or verbose internal startup output
/// that Easy mode suppresses while preserving warnings, errors, and high-level events.
pub fn is_wine_noise(line: &ParsedLine) -> bool {
    if line.module.starts_with("wine:") && line.message.starts_with("fixme:") {
        return true;
    }
    if line.level == LineLevel::Info {
        let m = line.module.as_ref();
        let msg = line.message.trim();
        if msg.is_empty()
            || msg == "Caused by:"
            || msg == "No HttpClient available)"
            || m.starts_with("wgpu_hal::")
            || m.starts_with("gpui_linux::")
            || m.starts_with("gpui_component::")
            || (m.starts_with("gpui_wgpu::") && !msg.starts_with("Selected GPU"))
        {
            return true;
        }
    }
    false
}

mod io;
#[cfg(test)]
mod tests;

pub use io::*;

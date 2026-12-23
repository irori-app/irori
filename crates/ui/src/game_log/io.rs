use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui_kit::SharedString;
use irori_core::fs_watch::{self, EventKind, RecursiveMode, WatchGuard};

use super::{
    DisplayRow, LineLevel, LogTail, ParsedLine, ParsedTail, TAIL_BYTES, decode_tail,
    extract_launch_summary, parse_line, parse_structured_tail, parse_tail, verdict,
};

/// Build a sanitized, paste-ready bug report bundle containing host OS,
/// optional game title, diagnostic findings, and the relevant tail lines with
/// home paths always redacted.
pub fn build_issue_bundle(
    title: Option<&str>,
    runtime: Option<&str>,
    findings_summary: &[String],
    lines: &[ParsedLine],
    rows: &[DisplayRow],
    home_dir: Option<&Path>,
) -> String {
    let mut out = String::new();
    out.push_str("### Irori diagnostic report\n");
    out.push_str(&format!("- OS: {}\n", std::env::consts::OS));
    if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("- Game: {t}\n"));
    }
    if let Some(rt) = runtime.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("- Runtime: {rt}\n"));
    }
    if !findings_summary.is_empty() {
        out.push_str("- Detected issues:\n");
        for item in findings_summary {
            out.push_str(&format!("  - {item}\n"));
        }
    }
    out.push_str("\n```text\n");
    let start = rows.len().saturating_sub(80);
    for row in &rows[start..] {
        if let Some(line) = lines.get(row.entry_idx) {
            let text = irori_core::crash::redact_home_paths(&line.raw, home_dir);
            out.push_str(&text);
            if row.count > 1 {
                out.push_str(&format!(" (x{})", row.count));
            }
            out.push('\n');
        }
    }
    out.push_str("```\n");
    out
}

/// Case-insensitive UTF-8 byte ranges in `text` matching `query` for
/// [`gpui_kit::StyledText::with_highlights`].
pub fn find_highlight_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let q = query.trim().to_lowercase();
    if q.is_empty() || text.is_empty() {
        return Vec::new();
    }
    // Map lowercase character offsets safely only when byte lengths match
    // (ASCII case folding covers nearly all log identifiers; skip highlighting
    // safely if Unicode folding shifts byte offsets).
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut start = 0;
    while let Some(pos) = lower.get(start..).and_then(|s| s.find(&q)) {
        let from = start + pos;
        let to = from + q.len();
        if text.is_char_boundary(from) && text.is_char_boundary(to) {
            ranges.push(from..to);
        }
        start = to.max(from + 1);
    }
    ranges
}

/// Human-readable file size (`0 B`, `2.4 KB`, `1.0 MiB`).
pub fn format_file_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / KIB)
    } else {
        format!("{:.1} MiB", bytes as f64 / MIB)
    }
}

/// Indices of the lines to show: warnings and errors only when
/// `errors_only`, then those containing `query` (ignoring case), or with
/// `hide_matching` those that don't. An empty query keeps every line.
pub fn visible_lines(
    lines: &[(LineLevel, SharedString)],
    errors_only: bool,
    query: &str,
    hide_matching: bool,
) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    lines
        .iter()
        .enumerate()
        .filter(|(_, (level, _))| !errors_only || *level != LineLevel::Info)
        .filter(|(_, (_, text))| {
            query.is_empty() || text.to_lowercase().contains(&query) != hide_matching
        })
        .map(|(ix, _)| ix)
        .collect()
}

/// The last [`TAIL_BYTES`] of the log at `path`, as at most `max` lines;
/// `None` when there is no log yet. Runs on the backend runtime.
pub async fn read_tail(path: &Path, max: usize) -> std::io::Result<Option<LogTail>> {
    use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
    let mut file = match tokio::fs::File::open(path).await {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let len = file.metadata().await?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    file.seek(std::io::SeekFrom::Start(start)).await?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    file.read_to_end(&mut buf).await?;
    let text = String::from_utf8_lossy(&buf);
    Ok(Some(parse_tail(&text, start > 0, max)))
}

/// Read the last [`TAIL_BYTES`] of `path` as structured lines unless `previous`
/// stamp matches. Returns `Ok(None)` when unchanged, `Ok(Some((stamp, None)))`
/// when the file does not exist yet.
pub async fn read_structured_tail(
    path: &Path,
    previous: Option<LogStamp>,
    max: usize,
) -> std::io::Result<Option<(LogStamp, Option<ParsedTail>)>> {
    use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
    let meta = match tokio::fs::metadata(path).await {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let stamp = (0, None);
            return Ok((previous != Some(stamp)).then_some((stamp, None)));
        }
        Err(e) => return Err(e),
    };
    let len = meta.len();
    let stamp = (len, meta.modified().ok());
    if previous == Some(stamp) {
        return Ok(None);
    }
    let mut file = tokio::fs::File::open(path).await?;
    let start = len.saturating_sub(TAIL_BYTES);
    file.seek(std::io::SeekFrom::Start(start)).await?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    file.read_to_end(&mut buf).await?;
    let text = decode_tail(&buf, start > 0);
    Ok(Some((
        stamp,
        Some(parse_structured_tail(&text, len, start > 0, max)),
    )))
}

/// A log file's size and modification time, which change when the game or app
/// writes to it.
pub type LogStamp = (u64, Option<SystemTime>);

/// The stamp of the log at `path`; `None` when there is none. Runs on the
/// backend runtime.
pub async fn stamp(path: &Path) -> Option<LogStamp> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// Handle keeping a `WatchHub` filesystem watcher alive for one log file.
/// Dropping the handle stops OS watching cleanly with zero idle CPU.
pub struct LogWatcher {
    _watcher: WatchGuard,
}

/// Watch `path`'s parent directory with OS notifications and signal `tx`
/// whenever `path` is created, modified or renamed.
pub fn watch_log_file(
    path: &Path,
) -> Option<(LogWatcher, tokio::sync::mpsc::UnboundedReceiver<()>)> {
    let dir = path.parent()?.to_path_buf();
    if !dir.exists() {
        return None;
    }
    let target_name = path.file_name()?.to_os_string();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut watcher = fs_watch::subscribe(move |ev| {
        if matches!(
            ev.kind,
            EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)
        ) && (ev.paths.is_empty()
            || ev
                .paths
                .iter()
                .any(|p| p.file_name() == Some(target_name.as_os_str())))
        {
            let _ = tx.send(());
        }
    })
    .ok()?;
    watcher.watch(&dir, RecursiveMode::NonRecursive).ok()?;
    Some((LogWatcher { _watcher: watcher }, rx))
}

/// Quick severity tally for sidebar source badges without keeping full lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LogSeveritySummary {
    pub lines: usize,
    pub warnings: usize,
    pub errors: usize,
}

/// Count real lines, warnings and errors in the tail of `path` (ignoring
/// launch headers, Wine `fixme:` noise, and [`super::known_harmless`] lines so
/// sidebar badges match the top verdict).
pub async fn summarize_log_file(path: &Path) -> LogSeveritySummary {
    use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _, SeekFrom};
    let Ok(mut file) = tokio::fs::File::open(path).await else {
        return LogSeveritySummary::default();
    };
    let Ok(meta) = file.metadata().await else {
        return LogSeveritySummary::default();
    };
    let start = meta.len().saturating_sub(TAIL_BYTES);
    if file.seek(SeekFrom::Start(start)).await.is_err() {
        return LogSeveritySummary::default();
    }
    let mut buf = Vec::with_capacity((meta.len() - start).min(TAIL_BYTES) as usize);
    if file.read_to_end(&mut buf).await.is_err() {
        return LogSeveritySummary::default();
    }
    let text = decode_tail(&buf, start > 0);
    let parsed: Vec<ParsedLine> = text
        .lines()
        .enumerate()
        .map(|(i, l)| parse_line(i, l))
        .collect();
    let output_start = extract_launch_summary(&parsed).output_start;
    let v = verdict(&parsed, output_start);
    LogSeveritySummary {
        lines: parsed.len().saturating_sub(output_start),
        warnings: v.warnings,
        errors: v.errors,
    }
}

/// Resolve the sibling `.old` rotated log file path (`irori.log` -> `irori.log.old`).
pub fn rotated_log_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    path.with_file_name(name)
}

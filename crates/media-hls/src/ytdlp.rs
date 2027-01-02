//! Resolve direct HTTPS stream URLs for YouTube videos on demand using
//! `yt-dlp`, so News can play YouTube videos inline through Irori's existing
//! native `ffmpeg` trailer pipeline.
//!
//! Invoked strictly on explicit user click (never in the background) and
//! bounded by a 15-second timeout with clean process cancellation on drop.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use anyhow::Result;
use irori_core::{
    Paths,
    cmd_spec::{CancellationToken, CommandSpec},
};
use irori_core_io::{
    host,
    process::{self, RunOptions},
};
use parking_lot::Mutex;

/// Maximum time to wait for `yt-dlp` to resolve a stream URL.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(15);
/// Keep resolved stream URLs cached in memory so pause/resume or mute toggles
/// do not re-spawn `yt-dlp`.
const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
/// Cap the in-memory stream URL cache.
const MAX_CACHE_ENTRIES: usize = 32;
/// Prefer HLS (`m3u8`) H.264 video up to 1080p + HLS audio, which routes
/// through Irori's loopback HLS proxy with 2-segment lookahead and avoids
/// YouTube's single-file DASH 403/connection-reset throttling in ffmpeg while
/// working strictly over `https,tls,tcp,crypto`.
const FORMAT_SELECTOR: &str = "bestvideo[protocol^=m3u8][vcodec^=avc1][height<=1080]+bestaudio[protocol^=m3u8]/\
    bestvideo[protocol^=m3u8][height<=1080]+bestaudio[protocol^=m3u8]/\
    bestvideo[protocol=https][vcodec^=avc1][height<=1080]+bestaudio[protocol=https][ext=m4a]/\
    bestvideo[protocol=https][height<=1080]+bestaudio[protocol=https]/\
    best[height<=1080]/best";

/// Resolved HTTPS media stream(s) returned by `yt-dlp --print`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedStream {
    pub duration: Option<Duration>,
    pub height: Option<u32>,
    pub available_heights: Vec<u32>,
    pub video_url: String,
    pub audio_url: Option<String>,
}

/// Typed errors surfaced to the News video player so it can offer an exact
/// plain-language message, 1-click installer, and browser fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YtDlpError {
    NotInstalled,
    InvalidVideoId,
    ResolveFailed(String),
}

impl fmt::Display for YtDlpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("yt-dlp is not installed on this computer"),
            Self::InvalidVideoId => f.write_str("Invalid YouTube video ID"),
            Self::ResolveFailed(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for YtDlpError {}

static STREAM_CACHE: LazyLock<Mutex<HashMap<String, (ResolvedStream, Instant)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Where Irori stores a user-installed managed `yt-dlp` binary.
pub fn managed_dir() -> PathBuf {
    Paths::get().tools_dir().join("yt-dlp")
}

/// Platform executable name for `yt-dlp`.
pub fn program_name() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

/// Validate a YouTube video identifier (6 to 20 URL-safe characters).
pub fn is_valid_video_id(id: &str) -> bool {
    (6..=20).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// Extract validated `https://` video (and optional separate DASH audio) URLs
/// from `yt-dlp --print` stdout.
pub fn parse_resolved_stream(stdout: &str) -> Option<ResolvedStream> {
    let field = |name: &str| stdout.lines().find_map(|l| l.trim().strip_prefix(name));
    let duration = field("duration=")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| *v > 0. && *v <= 604_800.)
        .map(Duration::from_secs_f64);
    let height = field("height=")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| *v > 0);
    let mut available_heights = field("heights=")
        .and_then(|list| serde_json::from_str::<Vec<Option<u32>>>(list).ok())
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .chain(height)
        .filter(|h| matches!(h, 720 | 1080))
        .collect::<Vec<_>>();
    available_heights.sort_unstable();
    available_heights.dedup();
    let mut urls = stdout.lines().map(str::trim).filter(|line| {
        !line.is_empty()
            && !line.starts_with("duration=")
            && !line.starts_with("height=")
            && !line.starts_with("heights=")
    });
    let video_url = urls.next()?;
    if !video_url.starts_with("https://") || video_url.contains(char::is_whitespace) {
        return None;
    }
    let audio_url = urls.next().and_then(|line| {
        (line.starts_with("https://") && !line.contains(char::is_whitespace))
            .then(|| line.to_string())
    });
    Some(ResolvedStream {
        duration,
        height,
        available_heights,
        video_url: video_url.to_string(),
        audio_url,
    })
}

fn extra_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        dirs.push(PathBuf::from(home).join(".local/bin"));
    }
    if cfg!(target_os = "macos") {
        dirs.extend(
            ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"]
                .into_iter()
                .map(PathBuf::from),
        );
    }
    dirs
}

fn is_program(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

async fn locate() -> Option<(PathBuf, bool)> {
    let managed = managed_dir().join(program_name());
    let local = is_program(&managed)
        .then_some(managed)
        .or_else(|| which::which("yt-dlp").ok())
        .or_else(|| {
            extra_dirs()
                .into_iter()
                .map(|d| d.join(program_name()))
                .find(|p| is_program(p))
        });
    match local {
        Some(path) => Some((path, false)),
        None if host::is_flatpak() => host::find_program("yt-dlp").await.map(|p| (p, true)),
        None => None,
    }
}

fn cached_stream(key: &str) -> Option<ResolvedStream> {
    let now = Instant::now();
    let guard = STREAM_CACHE.lock();
    guard
        .get(key)
        .filter(|(_, at)| now.duration_since(*at) < CACHE_TTL)
        .map(|(stream, _)| stream.clone())
}

fn store_cached_stream(key: &str, stream: ResolvedStream) {
    let now = Instant::now();
    let mut guard = STREAM_CACHE.lock();
    if guard.len() >= MAX_CACHE_ENTRIES {
        guard.retain(|_, (_, at)| now.duration_since(*at) < CACHE_TTL);
        if guard.len() >= MAX_CACHE_ENTRIES
            && let Some(oldest) = guard
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest);
        }
    }
    guard.insert(key.to_string(), (stream, now));
}

/// Drop any cached stream URLs for `video_id` (used on manual retry after a
/// 403 or expired signature).
pub fn invalidate_cache(video_id: &str) {
    STREAM_CACHE
        .lock()
        .retain(|key, _| key.split(':').next() != Some(video_id));
}

/// Drop cached resolved stream URLs and shrink map capacity when idle.
pub(crate) fn clear_cache() {
    let mut guard = STREAM_CACHE.lock();
    if !guard.is_empty() {
        guard.clear();
        guard.shrink_to_fit();
    }
}

async fn run_ytdlp(
    program: &Path,
    on_host: bool,
    watch_url: &str,
    force_ipv4: bool,
    quality: u32,
) -> Result<process::ExecResult, YtDlpError> {
    let format = match quality {
        720 | 1080 => FORMAT_SELECTOR
            .replace("<=1080", &format!("={quality}"))
            .replace("/best[height=720]/best", "/best[height=720]")
            .replace("/best[height=1080]/best", "/best[height=1080]"),
        _ => FORMAT_SELECTOR.to_string(),
    };
    let mut args: Vec<&str> = Vec::with_capacity(20);
    if force_ipv4 {
        args.push("-4");
    }
    args.extend([
        "--no-playlist",
        "--no-warnings",
        "-f",
        &format,
        "--ignore-config",
        "--print",
        "duration=%(duration)s",
        "--print",
        "height=%(height)s",
        "--print",
        "heights=%(formats.:.height)j",
        "--print",
        "%(requested_formats.0.url,url)s",
        "--print",
        "%(requested_formats.1.url)s",
        "--",
        watch_url,
    ]);
    let spec = CommandSpec::new(program).args(args);
    let spec = if on_host {
        host::tied_command(spec)
    } else {
        spec
    };

    let cancel = CancellationToken::new();
    let opts = RunOptions {
        cancel: Some(cancel.clone()),
        capture_limit: Some(32 * 1024),
        ..RunOptions::default()
    };

    match tokio::time::timeout(RESOLVE_TIMEOUT, process::run(&spec, opts)).await {
        Ok(Ok(res)) => Ok(res),
        Ok(Err(e)) => Err(YtDlpError::ResolveFailed(format!("{e:#}"))),
        Err(_) => {
            cancel.cancel();
            Err(YtDlpError::ResolveFailed("yt-dlp timed out".into()))
        }
    }
}

/// Resolve direct `https://` video (and optional audio) stream URLs for
/// `video_id` using `yt-dlp`.
pub async fn resolve_youtube_stream(video_id: &str) -> Result<ResolvedStream> {
    resolve_quality(video_id, 0).await
}

/// Resolve direct `https://` video (and optional audio) stream URLs for
/// `video_id` at a requested target height (`0` for default auto up to 1080p,
/// or `720` / `1080`).
pub async fn resolve_quality(video_id: &str, quality: u32) -> Result<ResolvedStream> {
    let key = format!("{video_id}:{quality}");

    if !is_valid_video_id(video_id) {
        return Err(YtDlpError::InvalidVideoId.into());
    }
    if let Some(hit) = cached_stream(&key) {
        return Ok(hit);
    }

    let Some((program, on_host)) = locate().await else {
        return Err(YtDlpError::NotInstalled.into());
    };

    let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
    // Prefer IPv4 so YouTube's IP-bound URL matches ffmpeg; fall back cleanly
    // on IPv6-only networks if `-4` fails.
    let mut output = run_ytdlp(&program, on_host, &watch_url, true, quality).await?;
    if !output.success() {
        let retry = run_ytdlp(&program, on_host, &watch_url, false, quality).await?;
        if retry.success() {
            output = retry;
        }
    }

    if !output.success() {
        let reason = output
            .stderr
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("yt-dlp could not resolve this video")
            .trim()
            .to_string();
        return Err(YtDlpError::ResolveFailed(reason).into());
    }

    let Some(stream) = parse_resolved_stream(&output.stdout) else {
        return Err(
            YtDlpError::ResolveFailed("No direct HTTPS stream returned by yt-dlp".into()).into(),
        );
    };

    store_cached_stream(&key, stream.clone());
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_youtube_video_ids() {
        assert!(is_valid_video_id("Uqe7hMyuiVs"));
        assert!(is_valid_video_id("dQw4w9WgXcQ"));
        assert!(!is_valid_video_id(""));
        assert!(!is_valid_video_id("short"));
        assert!(!is_valid_video_id("bad id/../../x"));
        assert!(!is_valid_video_id("-leading_bad_very_long_identifier_999"));
    }

    #[test]
    fn parses_only_https_stream_urls() {
        let meta = parse_resolved_stream(
            "duration=122.5\nheight=1080\nheights=[1080,720,720,null,480]\nhttps://media.example/a\nhttps://media.example/b",
        )
        .unwrap();
        assert_eq!(meta.available_heights, vec![720, 1080]);
        assert_eq!(meta.height, Some(1080));
        assert_eq!(meta.duration, Some(Duration::from_millis(122_500)));
        assert_eq!(meta.audio_url.as_deref(), Some("https://media.example/b"));
        assert_eq!(
            parse_resolved_stream(
                "https://rr1.googlevideo.com/videoplayback?id=1\n\
                 https://rr1.googlevideo.com/videoplayback?id=2\n"
            ),
            Some(ResolvedStream {
                duration: None,
                height: None,
                available_heights: Vec::new(),
                video_url: "https://rr1.googlevideo.com/videoplayback?id=1".into(),
                audio_url: Some("https://rr1.googlevideo.com/videoplayback?id=2".into()),
            })
        );
        assert_eq!(
            parse_resolved_stream("https://rr1.googlevideo.com/muxed.mp4\n"),
            Some(ResolvedStream {
                duration: None,
                height: None,
                available_heights: Vec::new(),
                video_url: "https://rr1.googlevideo.com/muxed.mp4".into(),
                audio_url: None,
            })
        );
        assert_eq!(
            parse_resolved_stream("http://insecure.example/v.mp4\n"),
            None
        );
        assert_eq!(parse_resolved_stream("file:///etc/passwd\n"), None);
    }
}

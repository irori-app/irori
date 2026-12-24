//! Resolve direct HTTPS stream URLs for YouTube videos on demand using
//! `yt-dlp`, so News can play YouTube videos inline through Irori's existing
//! native `ffmpeg` trailer pipeline.
//!
//! Invoked strictly on explicit user click (never in the background) and
//! bounded by a 15-second timeout with clean process cancellation on drop.
//! When `yt-dlp` is not installed yet, the user can trigger a 1-click download
//! of the official GitHub release binary verified against `SHA2-256SUMS` into
//! [`managed_dir`].

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use irori_core::install::ignore_progress;
use irori_core::process::{self, CancellationToken, CommandSpec, RunOptions};
use irori_core::{Paths, host};
use irori_runtime::download::{self, DigestKind};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

/// Official yt-dlp latest GitHub release download base (stable asset names +
/// `SHA2-256SUMS`, no GitHub API call needed).
pub const RELEASE_BASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";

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

/// Resolved HTTPS media stream(s) returned by `yt-dlp -g`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedStream {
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

static STREAM_CACHE: Lazy<Mutex<HashMap<String, (ResolvedStream, Instant)>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// Where Irori stores a user-installed managed `yt-dlp` binary.
pub(crate) fn managed_dir() -> PathBuf {
    Paths::get().tools_dir().join("yt-dlp")
}

/// Official `yt-dlp` standalone release asset name for `(os, arch)`.
fn asset_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Some("yt-dlp_linux"),
        ("linux", "aarch64") => Some("yt-dlp_linux_aarch64"),
        ("macos", _) => Some("yt-dlp_macos"),
        ("windows", "x86_64") => Some("yt-dlp.exe"),
        ("windows", "aarch64") => Some("yt-dlp_arm64.exe"),
        ("windows", "x86") => Some("yt-dlp_x86.exe"),
        _ => None,
    }
}

/// Validate a YouTube video identifier (6 to 20 URL-safe characters).
fn is_valid_video_id(id: &str) -> bool {
    (6..=20).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// Extract validated `https://` video (and optional separate DASH audio) URLs
/// from `yt-dlp -g` stdout.
fn parse_resolved_stream(stdout: &str) -> Option<ResolvedStream> {
    let mut urls = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let video_url = urls.next()?;
    if !video_url.starts_with("https://") || video_url.contains(char::is_whitespace) {
        return None;
    }
    let audio_url = urls.next().and_then(|line| {
        (line.starts_with("https://") && !line.contains(char::is_whitespace))
            .then(|| line.to_string())
    });
    Some(ResolvedStream {
        video_url: video_url.to_string(),
        audio_url,
    })
}

fn program_name() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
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

/// Download `asset` from `base`, verify it against `SHA2-256SUMS`, and save it
/// atomically as `dest/<yt-dlp>`. Leaves nothing behind on error or mismatch.
async fn install_from(
    base: &str,
    asset: &str,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    let base = base.trim_end_matches('/');
    let sums = download::get_text(&format!("{base}/SHA2-256SUMS"))
        .await
        .context("Couldn't read yt-dlp checksums")?;
    let Some(expected) = download::parse_checksum(&sums, asset, DigestKind::Sha256) else {
        bail!("yt-dlp checksums don't list {asset}");
    };

    let stage_dir = dest.join(".download");
    let staged = stage_dir.join(asset);
    let got = download::download_hashed(
        &format!("{base}/{asset}"),
        &staged,
        &ignore_progress(),
        cancel,
        DigestKind::Sha256,
    )
    .await
    .context("Couldn't download yt-dlp")?;

    let program = dest.join(program_name());
    let result = if download::checksum_matches(&expected, &got.digest) {
        let (staged, program) = (staged.clone(), program.clone());
        irori_core::task::spawn_blocking(move || finalize_binary(&staged, &program)).await?
    } else {
        Err(anyhow::anyhow!(
            "Downloaded yt-dlp didn't match its SHA-256 checksum, so it wasn't kept"
        ))
    };

    let _ = irori_core::fs_guard::remove_dir_all_async(&stage_dir).await;
    result.map(|()| program)
}

fn finalize_binary(staged: &Path, program: &Path) -> Result<()> {
    if let Some(dir) = program.parent() {
        std::fs::create_dir_all(dir)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(staged, std::fs::Permissions::from_mode(0o755))
            .context("Couldn't mark yt-dlp as executable")?;
    }
    std::fs::rename(staged, program).context("Couldn't save yt-dlp")?;
    Ok(())
}

/// Download and verify the official `yt-dlp` binary for this system into
/// [`managed_dir`].
pub(crate) async fn install_managed(cancel: &CancellationToken) -> Result<PathBuf> {
    let asset = asset_name(std::env::consts::OS, std::env::consts::ARCH)
        .context("No standalone yt-dlp release is available for this platform")?;
    install_from(RELEASE_BASE, asset, &managed_dir(), cancel).await
}

fn cached_stream(video_id: &str) -> Option<ResolvedStream> {
    let now = Instant::now();
    let guard = STREAM_CACHE.lock();
    guard
        .get(video_id)
        .filter(|(_, at)| now.duration_since(*at) < CACHE_TTL)
        .map(|(stream, _)| stream.clone())
}

fn store_cached_stream(video_id: &str, stream: ResolvedStream) {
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
    guard.insert(video_id.to_string(), (stream, now));
}

/// Drop any cached stream URLs for `video_id` (used on manual retry after a
/// 403 or expired signature).
pub(crate) fn invalidate_cache(video_id: &str) {
    STREAM_CACHE.lock().remove(video_id);
}

async fn run_ytdlp(
    program: &Path,
    on_host: bool,
    watch_url: &str,
    force_ipv4: bool,
) -> Result<process::ExecResult, YtDlpError> {
    let mut args: Vec<&str> = Vec::with_capacity(9);
    if force_ipv4 {
        args.push("-4");
    }
    args.extend([
        "--no-playlist",
        "--no-warnings",
        "-f",
        FORMAT_SELECTOR,
        "-g",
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
pub(crate) async fn resolve_youtube_stream(video_id: &str) -> Result<ResolvedStream> {
    if !is_valid_video_id(video_id) {
        return Err(YtDlpError::InvalidVideoId.into());
    }
    if let Some(hit) = cached_stream(video_id) {
        return Ok(hit);
    }

    let Some((program, on_host)) = locate().await else {
        return Err(YtDlpError::NotInstalled.into());
    };

    let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
    // Prefer IPv4 so YouTube's IP-bound URL matches ffmpeg; fall back cleanly
    // on IPv6-only networks if `-4` fails.
    let mut output = run_ytdlp(&program, on_host, &watch_url, true).await?;
    if !output.success() {
        let retry = run_ytdlp(&program, on_host, &watch_url, false).await?;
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

    store_cached_stream(video_id, stream.clone());
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_depot::test_server::{Resp, TestServer};
    use sha2::{Digest as _, Sha256};

    #[test]
    fn validates_youtube_video_ids() {
        assert!(is_valid_video_id("Uqe7hMyuiVs"));
        assert!(is_valid_video_id("dQw4w9WgXcQ"));
        assert!(is_valid_video_id("a_b-1234"));
        assert!(!is_valid_video_id("short"));
        assert!(!is_valid_video_id("--exec=bad"));
        assert!(!is_valid_video_id("https://youtu.be/abc"));
    }

    #[test]
    fn parses_only_https_stream_urls() {
        assert_eq!(
            parse_resolved_stream(
                "https://rr1.googlevideo.com/videoplayback?id=1\n\
                 https://rr1.googlevideo.com/videoplayback?id=2\n"
            ),
            Some(ResolvedStream {
                video_url: "https://rr1.googlevideo.com/videoplayback?id=1".into(),
                audio_url: Some("https://rr1.googlevideo.com/videoplayback?id=2".into()),
            })
        );
        assert_eq!(
            parse_resolved_stream("https://rr1.googlevideo.com/muxed.mp4\n"),
            Some(ResolvedStream {
                video_url: "https://rr1.googlevideo.com/muxed.mp4".into(),
                audio_url: None,
            })
        );
        assert_eq!(parse_resolved_stream("file:///etc/passwd\n"), None);
        assert_eq!(
            parse_resolved_stream("http://insecure.example/v.mp4\n"),
            None
        );
        assert_eq!(parse_resolved_stream("https://example.com/a b.mp4\n"), None);
    }

    #[test]
    fn maps_platform_assets() {
        assert_eq!(asset_name("linux", "x86_64"), Some("yt-dlp_linux"));
        assert_eq!(asset_name("linux", "aarch64"), Some("yt-dlp_linux_aarch64"));
        assert_eq!(asset_name("macos", "aarch64"), Some("yt-dlp_macos"));
        assert_eq!(asset_name("windows", "x86_64"), Some("yt-dlp.exe"));
        assert_eq!(asset_name("freebsd", "x86_64"), None);
    }

    #[tokio::test]
    async fn installs_verified_binary_and_rejects_bad_checksum() {
        let payload = b"#!/bin/sh\necho ok\n".to_vec();
        let good_sum = hex::encode(Sha256::digest(&payload));
        let good_sums = format!("{good_sum}  yt-dlp_linux\n");
        let bad_sums = format!("{}  yt-dlp_linux\n", "0".repeat(64));

        let bin_ok = payload.clone();
        let good_bytes = good_sums.into_bytes();
        let srv_ok = TestServer::start(move |req| match req.path.as_str() {
            "/SHA2-256SUMS" => Resp {
                status: 200,
                body: good_bytes.clone(),
                ..Default::default()
            },
            "/yt-dlp_linux" => Resp {
                status: 200,
                body: bin_ok.clone(),
                ..Default::default()
            },
            _ => Resp::status(404),
        });
        let tmp = tempfile::tempdir().unwrap();
        let installed = install_from(
            &srv_ok.base(),
            "yt-dlp_linux",
            tmp.path(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(is_program(&installed));
        assert_eq!(std::fs::read(&installed).unwrap(), payload);
        assert!(!tmp.path().join(".download").exists());

        let bad_bytes = bad_sums.into_bytes();
        let srv_bad = TestServer::start(move |req| match req.path.as_str() {
            "/SHA2-256SUMS" => Resp {
                status: 200,
                body: bad_bytes.clone(),
                ..Default::default()
            },
            "/yt-dlp_linux" => Resp {
                status: 200,
                body: payload.clone(),
                ..Default::default()
            },
            _ => Resp::status(404),
        });
        let tmp_bad = tempfile::tempdir().unwrap();
        let err = install_from(
            &srv_bad.base(),
            "yt-dlp_linux",
            tmp_bad.path(),
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("checksum"));
        assert!(!tmp_bad.path().join(program_name()).exists());
    }
}

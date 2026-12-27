//! Streaming downloads with progress, cancellation and SHA-512 or SHA-256
//! hashing, and archive extraction (tar.gz / tar.xz / tar.zst / plain tar)
//! in Rust.

use std::fmt;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::archive::{self, ArchiveFormat, ExtractOptions, ExtractOutcome};
use anyhow::{Context as _, Result, bail};
use irori_core::InstallProgress;
use irori_core::github_releases;
use irori_core::install::ProgressSink;
use irori_core::process::CancellationToken;
use sha2::{Digest, Sha256, Sha512};
use tokio::io::AsyncWriteExt;

/// Error returned when an operation was cancelled by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Whether `err` (or its cause chain) is a cancellation.
pub fn is_cancelled(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.is::<Cancelled>())
}

/// Client for large transfers: no overall timeout (Proton builds are hundreds
/// of MiB), but stalled connections fail after 60 s without data.
fn download_client() -> reqwest::Client {
    irori_core::http::download_client()
}

/// How long a small API request may take: 20 s, or the user's longer
/// `iroriNetworkTimeout`.
fn api_timeout() -> Duration {
    irori_core::net::timeout_or(Duration::from_secs(20))
}

/// GET a JSON document with a short timeout.
pub async fn get_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T> {
    let resp = api_get(url).await?;
    if github_releases::is_github(url) && resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(anyhow::Error::new(github_releases::InvalidToken));
    }
    resp.error_for_status()
        .with_context(|| format!("request to {} failed", host_of(url)))?
        .json()
        .await
        .with_context(|| format!("unexpected response from {}", host_of(url)))
}

/// GET an API address with a short timeout, leaving the status and headers
/// to the caller (rate limits are read from them).
pub async fn api_get(url: &str) -> Result<reqwest::Response> {
    let req = irori_core::http::client()
        .get(url)
        .timeout(api_timeout())
        .header("Accept", "application/json");
    github_releases::attach_github_auth(req, url)
        .send()
        .await
        .with_context(|| format!("could not reach {}", host_of(url)))
}

/// GET a small text document with a short timeout.
pub async fn get_text(url: &str) -> Result<String> {
    irori_core::http::client()
        .get(url)
        .timeout(api_timeout())
        .send()
        .await
        .with_context(|| format!("could not reach {}", host_of(url)))?
        .error_for_status()
        .with_context(|| format!("request to {} failed", host_of(url)))?
        .text()
        .await
        .with_context(|| format!("unexpected response from {}", host_of(url)))
}

fn host_of(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .unwrap_or(url)
}

/// The digest a release publishes beside its archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DigestKind {
    /// `.sha512sum` files (GE-Proton, Proton-CachyOS and most others).
    #[default]
    Sha512,
    /// `.sha256sum` files (Proton-EM).
    Sha256,
}

impl DigestKind {
    /// The kind a checksum file's name says, by its extension.
    pub fn of_checksum_file(name: &str) -> Option<Self> {
        let name = name.split(['?', '#']).next().unwrap_or(name);
        if name.ends_with(".sha512sum") || name.ends_with(".sha512") {
            Some(Self::Sha512)
        } else if name.ends_with(".sha256sum") || name.ends_with(".sha256") {
            Some(Self::Sha256)
        } else {
            None
        }
    }

    /// Hex characters in a digest of this kind.
    fn hex_len(self) -> usize {
        match self {
            Self::Sha512 => 128,
            Self::Sha256 => 64,
        }
    }
}

/// A running hash of one [`DigestKind`].
enum Hasher {
    Sha512(Sha512),
    Sha256(Sha256),
}

impl Hasher {
    fn new(kind: DigestKind) -> Self {
        match kind {
            DigestKind::Sha512 => Self::Sha512(Sha512::new()),
            DigestKind::Sha256 => Self::Sha256(Sha256::new()),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha512(h) => h.update(bytes),
            Self::Sha256(h) => h.update(bytes),
        }
    }

    fn hex(self) -> String {
        match self {
            Self::Sha512(h) => hex::encode(h.finalize()),
            Self::Sha256(h) => hex::encode(h.finalize()),
        }
    }
}

/// Result of a completed download.
#[derive(Debug, Clone)]
pub struct Downloaded {
    pub path: PathBuf,
    pub bytes: u64,
    /// Lower-case hex digest of the file, of [`Downloaded::digest_kind`].
    pub digest: String,
    pub digest_kind: DigestKind,
}

/// Download `url` to `dest`, reporting progress and hashing (SHA-512) on the
/// fly. Data goes to `<dest>.part` first and is renamed on success, so an
/// interrupted download never leaves a truncated file at `dest`.
pub async fn download(
    url: &str,
    dest: &Path,
    progress: &ProgressSink,
    cancel: &CancellationToken,
) -> Result<Downloaded> {
    download_hashed(url, dest, progress, cancel, DigestKind::Sha512).await
}

/// [`download`], hashing with `kind`: only the digest the source publishes is
/// computed, so a large build isn't hashed twice.
pub async fn download_hashed(
    url: &str,
    dest: &Path,
    progress: &ProgressSink,
    cancel: &CancellationToken,
    kind: DigestKind,
) -> Result<Downloaded> {
    if let Some(dir) = dest.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .with_context(|| format!("creating {}", dir.display()))?;
    }
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let result = download_inner(url, &part, progress, cancel, kind).await;
    match result {
        Ok((bytes, digest)) => {
            irori_core::fs_part::finalize_part_async(&part, dest)
                .await
                .with_context(|| format!("saving {}", dest.display()))?;
            Ok(Downloaded {
                path: dest.to_path_buf(),
                bytes,
                digest,
                digest_kind: kind,
            })
        }
        Err(e) => {
            if let Err(error) = tokio::fs::remove_file(&part).await
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::debug!(%error, "could not remove incomplete download");
            }
            Err(e)
        }
    }
}

async fn download_inner(
    url: &str,
    part: &Path,
    progress: &ProgressSink,
    cancel: &CancellationToken,
    kind: DigestKind,
) -> Result<(u64, String)> {
    let request = download_client().get(url).send();
    let response = tokio::select! {
        r = request => r.with_context(|| format!("could not reach {}", host_of(url)))?,
        _ = cancel.cancelled() => return Err(Cancelled.into()),
    };
    let mut response = response
        .error_for_status()
        .with_context(|| format!("download from {} failed", host_of(url)))?;
    let total = response.content_length();
    let mut file = tokio::fs::File::create(part)
        .await
        .with_context(|| format!("creating {}", part.display()))?;
    let mut hasher = Hasher::new(kind);
    let mut done = 0u64;
    let started = Instant::now();
    let mut last_report = Instant::now() - Duration::from_secs(1);
    loop {
        let chunk = tokio::select! {
            c = response.chunk() => c.with_context(|| format!("download from {} was interrupted", host_of(url)))?,
            _ = cancel.cancelled() => return Err(Cancelled.into()),
        };
        let Some(chunk) = chunk else { break };
        hasher.update(&chunk);
        file.write_all(&chunk)
            .await
            .with_context(|| format!("writing {}", part.display()))?;
        done += chunk.len() as u64;
        if last_report.elapsed() >= Duration::from_millis(500) {
            last_report = Instant::now();
            progress(transfer_progress(done, total, started.elapsed()));
        }
    }
    file.flush().await?;
    drop(file);
    if let Some(t) = total
        && done < t
    {
        bail!(
            "download from {} ended early ({done} of {t} bytes)",
            host_of(url)
        );
    }
    progress(transfer_progress(
        done,
        total.or(Some(done)),
        started.elapsed(),
    ));
    Ok((done, hasher.hex()))
}

/// Progress values for a transfer of `done` of `total` bytes after `elapsed`.
pub fn transfer_progress(done: u64, total: Option<u64>, elapsed: Duration) -> InstallProgress {
    let secs = elapsed.as_secs_f64().max(0.001);
    let speed = (done as f64 / secs) as u64;
    InstallProgress {
        percent: total
            .filter(|t| *t > 0)
            .map(|t| (done as f64 * 100.0 / t as f64).min(100.0) as f32),
        bytes_done: Some(done),
        bytes_total: total,
        eta_secs: total
            .filter(|_| speed > 0)
            .map(|t| t.saturating_sub(done) / speed),
        download_speed: Some(speed),
        ..Default::default()
    }
}

/// SHA-512 of a file, hex encoded (blocking; run in `spawn_blocking`).
pub fn sha512_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = Sha512::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Extract the expected SHA-512 for `file_name` from a `.sha512sum` document
/// (`<hex>  <name>`, `<hex> *<name>`, or a lone hex digest).
pub fn parse_sha512sum(text: &str, file_name: &str) -> Option<String> {
    parse_checksum(text, file_name, DigestKind::Sha512)
}

/// Extract the expected digest of `kind` for `file_name` from a checksum
/// document in `sha512sum`/`sha256sum` format. A digest of the other length
/// never matches, so a mislabelled file fails verification instead of
/// passing it.
pub fn parse_checksum(text: &str, file_name: &str, kind: DigestKind) -> Option<String> {
    let is_digest = |s: &str| s.len() == kind.hex_len() && s.chars().all(|c| c.is_ascii_hexdigit());
    let mut lone = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(digest) = parts.next().filter(|d| is_digest(d)) else {
            continue;
        };
        match parts.next() {
            Some(name) => {
                let name = name.trim_start_matches('*');
                let base = name.rsplit('/').next().unwrap_or(name);
                if base == file_name {
                    return Some(digest.to_ascii_lowercase());
                }
                lone.push(digest);
            }
            None => lone.push(digest),
        }
    }
    (lone.len() == 1).then(|| lone[0].to_ascii_lowercase())
}

/// Compare a computed digest with an expected one: exact, case-insensitive.
pub fn checksum_matches(expected: &str, actual: &str) -> bool {
    expected.trim().eq_ignore_ascii_case(actual.trim())
}

#[cfg(test)]
use crate::archive::strip_components;
pub use crate::archive::{Compression, detect_compression};

/// Extract a (compressed) tarball into `dest`, dropping the first `strip`
/// path components of every entry (like `tar --strip-components`). Blocking:
/// call from `spawn_blocking`.
///
/// Nothing in the archive can create or change anything outside `dest`:
/// entries with absolute or `..` paths, links whose target resolves outside
/// `dest`, and entries that would be written through a symbolic link fail
/// the extraction.
pub fn extract_tar(
    archive: &Path,
    dest: &Path,
    strip: usize,
    progress: ProgressSink,
    cancel: &CancellationToken,
) -> Result<()> {
    let mut header = [0u8; 6];
    let n = {
        use std::io::Read as _;
        let mut f = std::fs::File::open(archive)
            .with_context(|| format!("opening {}", archive.display()))?;
        f.read(&mut header)?
    };
    let compression = detect_compression(header.get(..n).unwrap_or_default());
    let started = Instant::now();
    let mut last = Instant::now();
    let mut on_progress = |done: u64, total: u64| {
        if last.elapsed() >= Duration::from_millis(500) {
            last = Instant::now();
            let mut p = transfer_progress(done, Some(total), started.elapsed());
            p.disk_speed = p.download_speed.take();
            (progress)(p);
        }
    };
    let opts = ExtractOptions {
        strip_components: strip,
        skip_symlink: Some(is_skippable_system_config_symlink),
        require_non_empty: true,
        normalize_unix_modes: false,
        progress: Some(&mut on_progress),
        ..Default::default()
    };
    match archive::extract(
        archive,
        Some(ArchiveFormat::Tar(compression)),
        dest,
        opts,
        cancel,
    )? {
        ExtractOutcome::Done => Ok(()),
        ExtractOutcome::Cancelled => Err(Cancelled.into()),
    }
}

/// Proton builds that bundle Mesa's `drirc.d` directory (such as
/// Proton-Wineland) ship a read-only fallback symlink
/// `files/share/mesa/drirc.d/99-system.conf -> /etc/drirc`. Skip it without
/// creating a link outside `dest` while keeping `archive_guard` strict for
/// every other external link.
fn is_skippable_system_config_symlink(rel: &Path, link: &Path) -> bool {
    link == Path::new("/etc/drirc")
        && rel.parent() == Some(Path::new("files/share/mesa/drirc.d"))
        && rel.file_name().is_some()
}

/// Total size in bytes of a directory tree (blocking).
pub fn dir_size(path: &Path) -> u64 {
    irori_core::store_helpers::dir_size(path)
}

#[cfg(test)]
mod tests;

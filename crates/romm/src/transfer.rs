//! Streaming ROM downloads with HTTP `Range` resume and origin-scoped cover
//! fetching.

use std::io::SeekFrom;
use std::path::Path;

use futures::StreamExt as _;
use reqwest::StatusCode;
use reqwest::header::{AUTHORIZATION, CONTENT_DISPOSITION, CONTENT_RANGE, CONTENT_TYPE};
use tokio::fs::OpenOptions;
use tokio::io::{AsyncSeekExt as _, AsyncWriteExt as _};

use crate::client::Client;
use crate::error::RommError;

/// Maximum cover image payload accepted by [`Client::fetch_cover`] (10 MiB).
pub const MAX_COVER_BYTES: usize = 10 * 1024 * 1024;

/// Progress snapshot reported during [`Client::download_file`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

/// Summary returned when [`Client::download_file`] completes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadOutcome {
    pub bytes_written: u64,
    pub total_bytes: Option<u64>,
    pub resumed: bool,
    /// File name from the response's `Content-Disposition`, without any
    /// folder part. RomM puts the served file's real name there, which can
    /// differ from `fs_name` (a folder holding one file). `None` when no
    /// request was needed or the header is missing.
    pub file_name: Option<String>,
}

/// Cover image payload returned by [`Client::fetch_cover`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedCover {
    pub bytes: Vec<u8>,
    pub content_type: Option<String>,
    pub extension: &'static str,
}

impl Client {
    /// Stream a ROM file from `api_path` into `dest_part`, optionally resuming
    /// with an HTTP `Range` header when `resume` is true and a partial file
    /// already exists.
    pub async fn download_file(
        &self,
        api_path: &str,
        dest_part: &Path,
        expected_bytes: u64,
        resume: bool,
        on_progress: impl Fn(DownloadProgress),
        is_cancelled: impl Fn() -> bool,
    ) -> Result<DownloadOutcome, RommError> {
        if is_cancelled() {
            return Err(RommError::Cancelled);
        }

        let url = self.server_url().api_url(api_path)?;
        let mut resume_offset = if resume {
            match tokio::fs::metadata(dest_part).await {
                Ok(meta) if meta.is_file() => {
                    let len = meta.len();
                    if expected_bytes > 0 && len == expected_bytes {
                        on_progress(DownloadProgress {
                            downloaded_bytes: len,
                            total_bytes: Some(expected_bytes),
                        });
                        return Ok(DownloadOutcome {
                            bytes_written: len,
                            total_bytes: Some(expected_bytes),
                            resumed: true,
                            file_name: None,
                        });
                    }
                    if expected_bytes > 0 && len > expected_bytes {
                        0
                    } else {
                        len
                    }
                }
                _ => 0,
            }
        } else {
            0
        };

        let mut response = self
            .send_download_request(url.clone(), resume_offset)
            .await?;

        if is_cancelled() {
            return Err(RommError::Cancelled);
        }

        let status = response.status();
        if status == StatusCode::RANGE_NOT_SATISFIABLE && resume_offset > 0 {
            let remote_total = parse_content_range_total(response.headers());
            if remote_total == Some(resume_offset)
                || (remote_total.is_none() && expected_bytes > 0 && expected_bytes == resume_offset)
            {
                let total = remote_total.or(Some(resume_offset));
                on_progress(DownloadProgress {
                    downloaded_bytes: resume_offset,
                    total_bytes: total,
                });
                return Ok(DownloadOutcome {
                    bytes_written: resume_offset,
                    total_bytes: total,
                    resumed: true,
                    file_name: content_disposition_file_name(response.headers()),
                });
            }
            // Partial file does not match server length; restart cleanly from 0.
            resume_offset = 0;
            response = self.send_download_request(url.clone(), 0).await?;
        } else if status == StatusCode::PARTIAL_CONTENT
            && resume_offset > 0
            && let Some(range_start) = parse_content_range_start(response.headers())
            && range_start != resume_offset
        {
            // Server returned an unexpected range start; restart from 0.
            resume_offset = 0;
            response = self.send_download_request(url.clone(), 0).await?;
        }

        let response = self.check_status(response).await?;
        let status = response.status();
        let resumed = status == StatusCode::PARTIAL_CONTENT && resume_offset > 0;
        let file_name = content_disposition_file_name(response.headers());

        let total_bytes = if resumed {
            parse_content_range_total(response.headers())
                .or_else(|| {
                    response
                        .content_length()
                        .map(|len| resume_offset.saturating_add(len))
                })
                .or_else(|| (expected_bytes > 0).then_some(expected_bytes))
        } else {
            response
                .content_length()
                .or_else(|| (expected_bytes > 0).then_some(expected_bytes))
        };

        if let Some(parent) = dest_part.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent).await?;
        }

        let mut file = if resumed {
            let mut f = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(dest_part)
                .await?;
            f.set_len(resume_offset).await?;
            f.seek(SeekFrom::Start(resume_offset)).await?;
            f
        } else {
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(dest_part)
                .await?
        };

        let mut downloaded = if resumed { resume_offset } else { 0 };
        if resumed {
            on_progress(DownloadProgress {
                downloaded_bytes: downloaded,
                total_bytes,
            });
        }

        let mut stream = response.bytes_stream();
        while let Some(next_chunk) = stream.next().await {
            if is_cancelled() {
                if let Err(err) = file.flush().await {
                    tracing::warn!("Failed to flush cancelled RomM partial download: {err}");
                }
                return Err(RommError::Cancelled);
            }
            let chunk = next_chunk.map_err(|err| self.map_reqwest_error(err))?;
            if !chunk.is_empty() {
                file.write_all(&chunk).await?;
                downloaded = downloaded.saturating_add(chunk.len() as u64);
                on_progress(DownloadProgress {
                    downloaded_bytes: downloaded,
                    total_bytes,
                });
            }
            if is_cancelled() {
                if let Err(err) = file.flush().await {
                    tracing::warn!("Failed to flush cancelled RomM partial download: {err}");
                }
                return Err(RommError::Cancelled);
            }
        }

        file.flush().await?;

        Ok(DownloadOutcome {
            bytes_written: downloaded,
            total_bytes,
            resumed,
            file_name,
        })
    }

    /// Download a cover image referenced by a relative RomM path or external
    /// URL.
    ///
    /// `Authorization: Bearer` is attached **only** when the resolved URL has
    /// the exact same origin (scheme, host, and port) as the configured RomM
    /// server. Non-same-origin covers are fetched over a separate system-TLS
    /// client so RomM TOFU pinning never blocks external CDNs or pollutes
    /// [`Client::observed_cert_sha256`]. Payloads larger than
    /// [`MAX_COVER_BYTES`] (10 MiB) are rejected.
    pub async fn fetch_cover(&self, cover: &str) -> Result<FetchedCover, RommError> {
        let resolved = self.server_url().resolve_cover_url(cover)?;
        let same_origin = self.server_url().same_origin(&resolved);
        let mut req = if same_origin {
            self.http_client().get(resolved.clone())
        } else {
            self.external_http_client().get(resolved.clone())
        };
        if same_origin && let Some(auth) = self.auth_header() {
            req = req.header(AUTHORIZATION, auth.clone());
        }

        let response = req.send().await.map_err(|err| {
            if same_origin {
                self.map_reqwest_error(err)
            } else {
                Self::map_external_reqwest_error(err)
            }
        })?;
        let response = self.check_status(response).await?;

        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        let bytes = self
            .read_bounded_bytes(response, MAX_COVER_BYTES, same_origin, |limit| {
                RommError::CoverTooLarge { limit }
            })
            .await?;

        let extension = detect_image_extension(content_type.as_deref(), &bytes, resolved.path());

        Ok(FetchedCover {
            bytes,
            content_type,
            extension,
        })
    }
}

/// File name from a `Content-Disposition` header, preferring the RFC 6266
/// `filename*=UTF-8''…` form. Percent-escapes are decoded in both forms
/// because RomM percent-encodes `filename` too. Any folder part is dropped.
pub(crate) fn content_disposition_file_name(
    headers: &reqwest::header::HeaderMap,
) -> Option<String> {
    let raw = headers.get(CONTENT_DISPOSITION)?.to_str().ok()?;
    let mut plain = None;
    let mut extended = None;
    for param in raw.split(';').map(str::trim) {
        let Some((key, value)) = param.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                extended = value
                    .split_once("''")
                    .filter(|(charset, _)| charset.eq_ignore_ascii_case("utf-8"))
                    .map(|(_, encoded)| encoded);
            }
            "filename" => plain = Some(value.trim_matches('"')),
            _ => {}
        }
    }
    let decoded = percent_decode(extended.or(plain)?);
    let name = decoded.rsplit(['/', '\\']).next()?.trim();
    (!name.is_empty() && name != "." && name != "..").then(|| name.to_string())
}

/// Decode `%XX` escapes as UTF-8, leaving malformed escapes as they are.
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = bytes
            .get(i + 1..i + 3)
            .filter(|h| h.iter().all(u8::is_ascii_hexdigit))
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b, hex) {
            (b'%', Some(value)) => {
                out.push(value);
                i += 3;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_content_range_start(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let raw = headers.get(CONTENT_RANGE)?.to_str().ok()?.trim();
    let rest = raw.strip_prefix("bytes ")?;
    let (range_part, _) = rest.split_once('/')?;
    let (start_str, _) = range_part.split_once('-')?;
    start_str.trim().parse::<u64>().ok()
}

fn parse_content_range_total(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let raw = headers.get(CONTENT_RANGE)?.to_str().ok()?.trim();
    let rest = raw.strip_prefix("bytes ")?;
    let (_, total_str) = rest.split_once('/')?;
    let total_str = total_str.trim();
    if total_str == "*" {
        return None;
    }
    total_str.parse::<u64>().ok()
}

fn detect_image_extension(
    content_type: Option<&str>,
    bytes: &[u8],
    url_path: &str,
) -> &'static str {
    if let Some(ct) = content_type {
        let mime = ct
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        match mime.as_str() {
            "image/png" => return "png",
            "image/webp" => return "webp",
            "image/gif" => return "gif",
            "image/jpeg" | "image/jpg" => return "jpg",
            _ => {}
        }
    }

    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "png";
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return "webp";
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return "gif";
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "jpg";
    }

    if let Some((_, ext)) = url_path.rsplit_once('.') {
        match ext.to_ascii_lowercase().as_str() {
            "png" => return "png",
            "webp" => return "webp",
            "gif" => return "gif",
            "jpg" | "jpeg" => return "jpg",
            _ => {}
        }
    }

    "jpg"
}

#[cfg(test)]
mod disposition_tests {
    use reqwest::header::{CONTENT_DISPOSITION, HeaderMap, HeaderValue};

    use super::content_disposition_file_name;

    fn name(value: &str) -> Option<String> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_DISPOSITION, HeaderValue::from_str(value).unwrap());
        content_disposition_file_name(&headers)
    }

    #[test]
    fn reads_romm_and_plain_content_disposition_names() {
        // RomM's own format: both forms, both percent-encoded.
        assert_eq!(
            name("attachment; filename=\"Mario%20Kart%20World.nup\"; filename*=UTF-8''Mario%20Kart%20World.nup")
                .as_deref(),
            Some("Mario Kart World.nup")
        );
        assert_eq!(
            name("attachment; filename*=UTF-8''Pok%C3%A9mon%20(100%25).nsp").as_deref(),
            Some("Pokémon (100%).nsp")
        );
        assert_eq!(
            name("attachment; filename=\"game.sfc\"").as_deref(),
            Some("game.sfc")
        );
        assert_eq!(
            name("attachment; filename=\"50%+1.bin\"").as_deref(),
            Some("50%+1.bin")
        );
        assert_eq!(
            name("attachment; filename=\"../../evil.exe\"").as_deref(),
            Some("evil.exe")
        );
        assert_eq!(name("attachment; filename=\"..\""), None);
        assert_eq!(name("attachment"), None);
        assert_eq!(content_disposition_file_name(&HeaderMap::new()), None);
    }
}

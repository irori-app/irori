//! Real-Debrid REST API v1.0 adapter (`https://api.real-debrid.com/rest/1.0`).

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_settings_schema::DebridProvider;
use serde::Deserialize;

use super::{
    DebridAccountInfo, DebridRemoteStatus, DebridResolvedFile, DebridSource, MAX_RESOLVED_FILES,
    RemoteNotFound, days_until_rfc3339, read_capped_bytes, read_capped_json,
    sanitize_relative_path, send_cancellable,
};

pub(super) const DEFAULT_BASE_URL: &str = "https://api.real-debrid.com/rest/1.0";

#[derive(Deserialize)]
struct RdErrorBody {
    error: Option<String>,
    error_code: Option<i64>,
}

#[derive(Deserialize)]
struct RdUser {
    username: Option<String>,
    #[serde(rename = "type")]
    account_type: Option<String>,
    /// Remaining premium seconds (`0` for free accounts).
    #[serde(default)]
    premium: u64,
    expiration: Option<String>,
}

#[derive(Deserialize)]
struct RdAddResponse {
    id: String,
}

#[derive(Deserialize)]
struct RdTorrentFile {
    id: usize,
    path: String,
    #[serde(default)]
    bytes: u64,
    #[serde(default)]
    selected: u8,
}

#[derive(Deserialize)]
struct RdTorrentInfo {
    #[serde(default)]
    filename: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    progress: f32,
    speed: Option<u64>,
    #[serde(default)]
    files: Vec<RdTorrentFile>,
    #[serde(default)]
    links: Vec<String>,
}

#[derive(Deserialize)]
struct RdUnrestrict {
    #[serde(default)]
    filename: String,
    #[serde(default)]
    filesize: u64,
    download: String,
}

async fn check_status(
    resp: reqwest::Response,
    cancel: &CancellationToken,
    label: &str,
) -> Result<reqwest::Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(anyhow::Error::new(RemoteNotFound));
    }
    let body = read_capped_bytes(resp, cancel, label)
        .await
        .unwrap_or_default();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        bail!("Real-Debrid rejected this API key (HTTP 401)");
    }
    if status == reqwest::StatusCode::FORBIDDEN {
        let detail = serde_json::from_slice::<RdErrorBody>(&body)
            .ok()
            .and_then(|e| e.error)
            .filter(|s| !s.trim().is_empty());
        if let Some(msg) = detail {
            bail!("Real-Debrid refused the request: {msg}");
        }
        bail!("Real-Debrid refused the request (HTTP 403, premium account may be required)");
    }
    if let Ok(parsed) = serde_json::from_slice::<RdErrorBody>(&body)
        && let Some(msg) = parsed.error.filter(|s| !s.trim().is_empty())
    {
        if parsed.error_code == Some(7) {
            return Err(anyhow::Error::new(RemoteNotFound));
        }
        bail!("Real-Debrid error (HTTP {}): {msg}", status.as_u16());
    }
    bail!("Real-Debrid returned HTTP {}", status.as_u16());
}

pub(super) async fn verify_account(
    base_url: &str,
    api_key: &str,
    cancel: &CancellationToken,
) -> Result<DebridAccountInfo> {
    let url = format!("{base_url}/user");
    let req = irori_core_io::http::client().get(&url).bearer_auth(api_key);
    let resp = send_cancellable(req, cancel, "Real-Debrid").await?;
    let resp = check_status(resp, cancel, "Real-Debrid").await?;
    let user: RdUser = read_capped_json(resp, cancel, "Real-Debrid").await?;

    let is_premium = user
        .account_type
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("premium"))
        || user.premium > 0;
    let days_remaining = if user.premium > 0 {
        Some((user.premium / 86_400) as u32)
    } else {
        user.expiration.as_deref().and_then(days_until_rfc3339)
    };
    Ok(DebridAccountInfo {
        provider: DebridProvider::RealDebrid,
        username: user.username.filter(|s| !s.trim().is_empty()),
        is_premium,
        days_remaining,
        plan_label: None,
    })
}

pub(super) async fn submit_source(
    base_url: &str,
    api_key: &str,
    source: DebridSource<'_>,
    cancel: &CancellationToken,
) -> Result<String> {
    let client = irori_core_io::http::client();
    let req = match source {
        DebridSource::Magnet(uri) => {
            let url = format!("{base_url}/torrents/addMagnet");
            client
                .post(&url)
                .bearer_auth(api_key)
                .form(&[("magnet", uri)])
        }
        DebridSource::TorrentBytes { bytes, .. } => {
            let url = format!("{base_url}/torrents/addTorrent");
            client
                .put(&url)
                .bearer_auth(api_key)
                .header(reqwest::header::CONTENT_TYPE, "application/x-bittorrent")
                .body(bytes.to_vec())
        }
    };
    let resp = send_cancellable(req, cancel, "Real-Debrid").await?;
    let resp = check_status(resp, cancel, "Real-Debrid").await?;
    let added: RdAddResponse = read_capped_json(resp, cancel, "Real-Debrid").await?;
    if added.id.trim().is_empty() {
        bail!("Real-Debrid returned an empty torrent ID");
    }
    Ok(added.id)
}

pub(super) async fn poll_status(
    base_url: &str,
    api_key: &str,
    remote_id: &str,
    selected_files: &[usize],
    cancel: &CancellationToken,
) -> Result<DebridRemoteStatus> {
    let url = format!("{base_url}/torrents/info/{remote_id}");
    let req = irori_core_io::http::client().get(&url).bearer_auth(api_key);
    let resp = send_cancellable(req, cancel, "Real-Debrid").await?;
    let resp = check_status(resp, cancel, "Real-Debrid").await?;
    let info: RdTorrentInfo = read_capped_json(resp, cancel, "Real-Debrid").await?;

    let title_opt = (!info.filename.trim().is_empty()).then(|| info.filename.clone());

    match info.status.as_str() {
        "waiting_files_selection" => {
            let files_arg = build_files_selection(&info.files, selected_files);
            let select_url = format!("{base_url}/torrents/selectFiles/{remote_id}");
            let select_req = irori_core_io::http::client()
                .post(&select_url)
                .bearer_auth(api_key)
                .form(&[("files", files_arg.as_str())]);
            let select_resp = send_cancellable(select_req, cancel, "Real-Debrid").await?;
            let _ = check_status(select_resp, cancel, "Real-Debrid").await?;
            Ok(DebridRemoteStatus::Resolving { title: title_opt })
        }
        "magnet_conversion" | "queued" => Ok(DebridRemoteStatus::Resolving { title: title_opt }),
        "downloading" | "compressing" | "uploading" => Ok(DebridRemoteStatus::Caching {
            title: title_opt,
            progress_pct: info.progress.clamp(0.0, 100.0),
            speed_bytes_per_sec: info.speed,
        }),
        "downloaded" => {
            if info.links.len() > MAX_RESOLVED_FILES {
                bail!(
                    "Real-Debrid torrent contains too many files ({})",
                    info.links.len()
                );
            }
            let selected_meta: Vec<&RdTorrentFile> =
                info.files.iter().filter(|f| f.selected == 1).collect();
            let pair_paths = selected_meta.len() == info.links.len() && !selected_meta.is_empty();

            let mut resolved = Vec::with_capacity(info.links.len());
            for (ix, link) in info.links.iter().enumerate() {
                let unrestrict = unrestrict_link(base_url, api_key, link, cancel).await?;
                let relative_path = if pair_paths {
                    selected_meta
                        .get(ix)
                        .and_then(|f| sanitize_relative_path(&f.path))
                        .or_else(|| sanitize_relative_path(&unrestrict.filename))
                } else {
                    sanitize_relative_path(&unrestrict.filename)
                }
                .unwrap_or_else(|| format!("file-{}", ix + 1));
                let size_bytes = if unrestrict.filesize > 0 {
                    unrestrict.filesize
                } else if pair_paths {
                    selected_meta.get(ix).map_or(0, |f| f.bytes)
                } else {
                    0
                };
                resolved.push(DebridResolvedFile {
                    relative_path,
                    download_url: unrestrict.download,
                    size_bytes,
                });
            }
            let title = title_opt.unwrap_or_else(|| {
                resolved
                    .first()
                    .map(|f| f.relative_path.clone())
                    .unwrap_or_else(|| "Download".to_string())
            });
            Ok(DebridRemoteStatus::Ready {
                title,
                files: resolved,
            })
        }
        "magnet_error" | "error" | "virus" | "dead" => Ok(DebridRemoteStatus::Failed(format!(
            "Real-Debrid could not process this torrent ({})",
            info.status
        ))),
        other => Ok(DebridRemoteStatus::Resolving {
            title: title_opt.or_else(|| Some(other.to_string())),
        }),
    }
}

async fn unrestrict_link(
    base_url: &str,
    api_key: &str,
    link: &str,
    cancel: &CancellationToken,
) -> Result<RdUnrestrict> {
    let url = format!("{base_url}/unrestrict/link");
    let req = irori_core_io::http::client()
        .post(&url)
        .bearer_auth(api_key)
        .form(&[("link", link)]);
    let resp = send_cancellable(req, cancel, "Real-Debrid").await?;
    let resp = check_status(resp, cancel, "Real-Debrid").await?;
    let parsed: RdUnrestrict = read_capped_json(resp, cancel, "Real-Debrid").await?;
    if parsed.download.trim().is_empty() {
        bail!("Real-Debrid returned an empty download URL");
    }
    Ok(parsed)
}

pub(super) async fn delete_remote(
    base_url: &str,
    api_key: &str,
    remote_id: &str,
    cancel: &CancellationToken,
) -> Result<()> {
    let url = format!("{base_url}/torrents/delete/{remote_id}");
    let req = irori_core_io::http::client()
        .delete(&url)
        .bearer_auth(api_key);
    let resp = send_cancellable(req, cancel, "Real-Debrid")
        .await
        .context("deleting remote Real-Debrid torrent")?;
    if resp.status().is_success() || resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(());
    }
    bail!(
        "Real-Debrid returned HTTP {} while removing cloud slot",
        resp.status().as_u16()
    );
}

fn build_files_selection(files: &[RdTorrentFile], selected_files: &[usize]) -> String {
    if selected_files.is_empty() || files.is_empty() {
        return "all".to_string();
    }
    let matched: Vec<String> = files
        .iter()
        .filter(|f| selected_files.contains(&f.id))
        .map(|f| f.id.to_string())
        .collect();
    if matched.is_empty() {
        "all".to_string()
    } else {
        matched.join(",")
    }
}

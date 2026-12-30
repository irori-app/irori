//! AllDebrid REST API v4.1 adapter (`https://api.alldebrid.com/v4.1`).

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_settings_schema::DebridProvider;
use serde::Deserialize;
use serde_json::Value;

use super::{
    DebridAccountInfo, DebridRemoteStatus, DebridResolvedFile, DebridSource, MAX_RESOLVED_FILES,
    MultipartBuilder, RemoteNotFound, days_until_unix, read_capped_bytes, read_capped_json,
    sanitize_relative_path, send_cancellable,
};

pub(super) const DEFAULT_BASE_URL: &str = "https://api.alldebrid.com/v4.1";
const AGENT_NAME: &str = "Irori";

#[derive(Deserialize)]
struct AdError {
    code: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct AdEnvelope<T> {
    #[serde(default)]
    status: String,
    data: Option<T>,
    error: Option<AdError>,
}

#[derive(Deserialize)]
struct AdUserData {
    user: AdUser,
}

#[derive(Deserialize)]
struct AdUser {
    username: Option<String>,
    #[serde(default, rename = "isPremium")]
    is_premium: bool,
    #[serde(default, rename = "premiumUntil")]
    premium_until: i64,
}

#[derive(Deserialize)]
struct AdUploadItem {
    id: Option<u64>,
    error: Option<AdError>,
}

#[derive(Deserialize)]
struct AdUploadMagnetData {
    #[serde(default)]
    magnets: Vec<AdUploadItem>,
}

#[derive(Deserialize)]
struct AdUploadFileData {
    #[serde(default)]
    files: Vec<AdUploadItem>,
}

#[derive(Deserialize)]
struct AdStatusData {
    magnets: Value,
}

#[derive(Deserialize)]
struct AdFileNode {
    #[serde(default)]
    n: String,
    #[serde(default)]
    s: u64,
    l: Option<String>,
    #[serde(default)]
    e: Vec<AdFileNode>,
}

#[derive(Deserialize)]
struct AdLegacyLink {
    link: String,
    #[serde(default)]
    filename: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct AdMagnetStatus {
    #[serde(default)]
    filename: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    status: String,
    #[serde(default, rename = "statusCode")]
    status_code: i64,
    #[serde(default)]
    downloaded: u64,
    #[serde(rename = "downloadSpeed")]
    download_speed: Option<u64>,
    #[serde(default)]
    files: Vec<AdFileNode>,
    #[serde(default)]
    links: Vec<AdLegacyLink>,
}

#[derive(Deserialize)]
struct AdUnlockData {
    link: String,
    #[serde(default)]
    filename: String,
    #[serde(default)]
    filesize: u64,
}

async fn check_http_status(
    resp: reqwest::Response,
    cancel: &CancellationToken,
) -> Result<reqwest::Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    if status == reqwest::StatusCode::UNAUTHORIZED {
        bail!("AllDebrid rejected this API key (HTTP 401)");
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(anyhow::Error::new(RemoteNotFound));
    }
    let body = read_capped_bytes(resp, cancel, "AllDebrid")
        .await
        .unwrap_or_default();
    if let Ok(env) = serde_json::from_slice::<AdEnvelope<Value>>(&body)
        && let Some(err) = env.error
    {
        return Err(map_ad_error(err));
    }
    bail!("AllDebrid returned HTTP {}", status.as_u16());
}

fn map_ad_error(err: AdError) -> anyhow::Error {
    let code = err.code.as_deref().unwrap_or("");
    let msg = err
        .message
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "request failed".to_string());
    if code == "MAGNET_INVALID_ID" {
        return anyhow::Error::new(RemoteNotFound);
    }
    if code.starts_with("AUTH_") {
        return anyhow::anyhow!("AllDebrid rejected this API key: {msg}");
    }
    anyhow::anyhow!("AllDebrid error: {msg}")
}

fn unwrap_envelope<T>(env: AdEnvelope<T>, context: &str) -> Result<T> {
    if !env.status.eq_ignore_ascii_case("success") {
        if let Some(err) = env.error {
            return Err(map_ad_error(err));
        }
        bail!("AllDebrid {context} failed");
    }
    env.data
        .with_context(|| format!("AllDebrid returned no data for {context}"))
}

pub(super) async fn verify_account(
    base_url: &str,
    api_key: &str,
    cancel: &CancellationToken,
) -> Result<DebridAccountInfo> {
    let url = format!("{base_url}/user");
    let req = irori_core_io::http::client()
        .get(&url)
        .bearer_auth(api_key)
        .query(&[("agent", AGENT_NAME)]);
    let resp = send_cancellable(req, cancel, "AllDebrid").await?;
    let resp = check_http_status(resp, cancel).await?;
    let env: AdEnvelope<AdUserData> = read_capped_json(resp, cancel, "AllDebrid").await?;
    let data = unwrap_envelope(env, "account check")?;
    let days_remaining = if data.user.is_premium && data.user.premium_until > 0 {
        days_until_unix(data.user.premium_until)
    } else {
        None
    };

    Ok(DebridAccountInfo {
        provider: DebridProvider::AllDebrid,
        username: data.user.username.filter(|s| !s.trim().is_empty()),
        is_premium: data.user.is_premium,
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
    let item = match source {
        DebridSource::Magnet(uri) => {
            let url = format!("{base_url}/magnet/upload");
            let req = client
                .post(&url)
                .bearer_auth(api_key)
                .query(&[("agent", AGENT_NAME)])
                .form(&[("magnets[]", uri)]);
            let resp = send_cancellable(req, cancel, "AllDebrid").await?;
            let resp = check_http_status(resp, cancel).await?;
            let env: AdEnvelope<AdUploadMagnetData> =
                read_capped_json(resp, cancel, "AllDebrid").await?;
            let data = unwrap_envelope(env, "magnet upload")?;
            data.magnets
                .into_iter()
                .next()
                .context("AllDebrid returned no magnet entry")?
        }
        DebridSource::TorrentBytes { filename, bytes } => {
            let url = format!("{base_url}/magnet/upload/file");
            let mut form = MultipartBuilder::new();
            form.add_file("files[]", filename, "application/x-bittorrent", bytes);
            let (content_type, body) = form.finish();
            let req = client
                .post(&url)
                .bearer_auth(api_key)
                .query(&[("agent", AGENT_NAME)])
                .header(reqwest::header::CONTENT_TYPE, content_type)
                .body(body);
            let resp = send_cancellable(req, cancel, "AllDebrid").await?;
            let resp = check_http_status(resp, cancel).await?;
            let env: AdEnvelope<AdUploadFileData> =
                read_capped_json(resp, cancel, "AllDebrid").await?;
            let data = unwrap_envelope(env, "torrent upload")?;
            data.files
                .into_iter()
                .next()
                .context("AllDebrid returned no torrent entry")?
        }
    };
    if let Some(err) = item.error {
        return Err(map_ad_error(err));
    }
    let id = item.id.context("AllDebrid did not return a magnet ID")?;
    Ok(id.to_string())
}

pub(super) async fn poll_status(
    base_url: &str,
    api_key: &str,
    remote_id: &str,
    selected_files: &[usize],
    cancel: &CancellationToken,
) -> Result<DebridRemoteStatus> {
    let url = format!("{base_url}/magnet/status");
    let req = irori_core_io::http::client()
        .post(&url)
        .bearer_auth(api_key)
        .query(&[("agent", AGENT_NAME)])
        .form(&[("id", remote_id)]);
    let resp = send_cancellable(req, cancel, "AllDebrid").await?;
    let resp = check_http_status(resp, cancel).await?;
    let env: AdEnvelope<AdStatusData> = read_capped_json(resp, cancel, "AllDebrid").await?;
    let data = unwrap_envelope(env, "magnet status")?;

    let magnet_val = match data.magnets {
        Value::Null => return Err(anyhow::Error::new(RemoteNotFound)),
        Value::Array(mut arr) => {
            if arr.is_empty() {
                return Err(anyhow::Error::new(RemoteNotFound));
            }
            arr.remove(0)
        }
        other => other,
    };
    let info: AdMagnetStatus =
        serde_json::from_value(magnet_val).context("Invalid magnet status from AllDebrid")?;
    let title_opt = (!info.filename.trim().is_empty()).then(|| info.filename.clone());

    match info.status_code {
        0 => Ok(DebridRemoteStatus::Resolving { title: title_opt }),
        1..=3 => {
            let pct = if info.size > 0 {
                ((info.downloaded as f64 / info.size as f64) * 100.0).clamp(0.0, 100.0) as f32
            } else {
                0.0
            };
            Ok(DebridRemoteStatus::Caching {
                title: title_opt,
                progress_pct: pct,
                speed_bytes_per_sec: info.download_speed,
            })
        }
        4 => {
            let mut entries: Vec<(String, String, u64)> = Vec::new();
            if !info.files.is_empty() {
                collect_tree_files(&info.files, "", &mut entries);
            } else {
                for l in &info.links {
                    if entries.len() >= MAX_RESOLVED_FILES {
                        break;
                    }
                    entries.push((l.filename.clone(), l.link.clone(), l.size));
                }
            }

            let chosen: Vec<&(String, String, u64)> = if selected_files.is_empty() {
                entries.iter().collect()
            } else {
                let filtered: Vec<&(String, String, u64)> = entries
                    .iter()
                    .enumerate()
                    .filter(|(ix, _)| selected_files.contains(&(ix + 1)))
                    .map(|(_, item)| item)
                    .collect();
                if filtered.is_empty() {
                    entries.iter().collect()
                } else {
                    filtered
                }
            };

            let mut resolved = Vec::with_capacity(chosen.len());
            for (ix, (path_raw, locked_url, size)) in chosen.iter().enumerate() {
                let unlocked = unlock_link(base_url, api_key, locked_url, cancel).await?;
                let relative_path = sanitize_relative_path(path_raw)
                    .or_else(|| sanitize_relative_path(&unlocked.filename))
                    .unwrap_or_else(|| format!("file-{}", ix + 1));
                let size_bytes = if unlocked.filesize > 0 {
                    unlocked.filesize
                } else {
                    *size
                };
                resolved.push(DebridResolvedFile {
                    relative_path,
                    download_url: unlocked.link,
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
        _ => {
            let reason = if !info.status.trim().is_empty() {
                format!("AllDebrid torrent failed ({})", info.status)
            } else {
                format!("AllDebrid torrent failed (code {})", info.status_code)
            };
            Ok(DebridRemoteStatus::Failed(reason))
        }
    }
}

fn collect_tree_files(nodes: &[AdFileNode], prefix: &str, out: &mut Vec<(String, String, u64)>) {
    for node in nodes {
        if out.len() >= MAX_RESOLVED_FILES {
            return;
        }
        let path = if prefix.is_empty() {
            node.n.clone()
        } else if node.n.is_empty() {
            prefix.to_string()
        } else {
            format!("{prefix}/{}", node.n)
        };
        if let Some(link) = &node.l
            && !link.trim().is_empty()
        {
            out.push((path.clone(), link.clone(), node.s));
        }
        if !node.e.is_empty() {
            collect_tree_files(&node.e, &path, out);
        }
    }
}

async fn unlock_link(
    base_url: &str,
    api_key: &str,
    locked: &str,
    cancel: &CancellationToken,
) -> Result<AdUnlockData> {
    let url = format!("{base_url}/link/unlock");
    let req = irori_core_io::http::client()
        .post(&url)
        .bearer_auth(api_key)
        .query(&[("agent", AGENT_NAME)])
        .form(&[("link", locked)]);
    let resp = send_cancellable(req, cancel, "AllDebrid").await?;
    let resp = check_http_status(resp, cancel).await?;
    let env: AdEnvelope<AdUnlockData> = read_capped_json(resp, cancel, "AllDebrid").await?;
    let unlocked = unwrap_envelope(env, "link unlock")?;
    if unlocked.link.trim().is_empty() {
        bail!("AllDebrid returned an empty download URL");
    }
    Ok(unlocked)
}

pub(super) async fn delete_remote(
    base_url: &str,
    api_key: &str,
    remote_id: &str,
    cancel: &CancellationToken,
) -> Result<()> {
    let url = format!("{base_url}/magnet/delete");
    let req = irori_core_io::http::client()
        .post(&url)
        .bearer_auth(api_key)
        .query(&[("agent", AGENT_NAME)])
        .form(&[("id", remote_id)]);
    let resp = send_cancellable(req, cancel, "AllDebrid")
        .await
        .context("deleting remote AllDebrid magnet")?;
    if resp.status().is_success() || resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(());
    }
    bail!(
        "AllDebrid returned HTTP {} while removing cloud slot",
        resp.status().as_u16()
    );
}

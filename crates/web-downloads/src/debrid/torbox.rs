//! TorBox REST API v1 adapter (`https://api.torbox.app/v1/api`).

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_settings_schema::DebridProvider;
use serde::Deserialize;
use serde_json::Value;

use super::{
    DebridAccountInfo, DebridRemoteStatus, DebridResolvedFile, DebridSource, MAX_RESOLVED_FILES,
    MultipartBuilder, RemoteNotFound, days_until_rfc3339, read_capped_bytes, read_capped_json,
    sanitize_relative_path, send_cancellable,
};

pub(super) const DEFAULT_BASE_URL: &str = "https://api.torbox.app/v1/api";

#[derive(Deserialize)]
struct TbEnvelope<T> {
    #[serde(default)]
    success: bool,
    detail: Option<String>,
    error: Option<String>,
    data: Option<T>,
}

#[derive(Deserialize)]
struct TbUser {
    email: Option<String>,
    #[serde(default)]
    plan: u8,
    #[serde(default)]
    is_subscribed: bool,
    premium_expires_at: Option<String>,
}

#[derive(Deserialize)]
struct TbCreateData {
    torrent_id: Option<u64>,
}

#[derive(Deserialize)]
struct TbFile {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    short_name: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct TbTorrent {
    #[serde(default)]
    name: String,
    #[serde(default)]
    progress: f32,
    download_speed: Option<u64>,
    #[serde(default)]
    download_state: String,
    #[serde(default)]
    download_present: bool,
    #[serde(default)]
    download_finished: bool,
    #[serde(default)]
    files: Vec<TbFile>,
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
        bail!("TorBox rejected this API key (HTTP 401)");
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(anyhow::Error::new(RemoteNotFound));
    }
    let body = read_capped_bytes(resp, cancel, "TorBox")
        .await
        .unwrap_or_default();
    if let Ok(env) = serde_json::from_slice::<TbEnvelope<Value>>(&body)
        && let Some(msg) = env.detail.or(env.error).filter(|s| !s.trim().is_empty())
    {
        bail!("TorBox error (HTTP {}): {msg}", status.as_u16());
    }
    bail!("TorBox returned HTTP {}", status.as_u16());
}

fn unwrap_envelope<T>(env: TbEnvelope<T>, context: &str) -> Result<T> {
    if !env.success {
        let msg = env
            .detail
            .or(env.error)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{context} failed"));
        if msg.to_ascii_lowercase().contains("auth") {
            bail!("TorBox rejected this API key: {msg}");
        }
        bail!("TorBox error: {msg}");
    }
    env.data
        .with_context(|| format!("TorBox returned no data for {context}"))
}

pub(super) async fn verify_account(
    base_url: &str,
    api_key: &str,
    cancel: &CancellationToken,
) -> Result<DebridAccountInfo> {
    let url = format!("{base_url}/user/me");
    let req = irori_core_io::http::client().get(&url).bearer_auth(api_key);
    let resp = send_cancellable(req, cancel, "TorBox").await?;
    let resp = check_http_status(resp, cancel).await?;
    let env: TbEnvelope<TbUser> = read_capped_json(resp, cancel, "TorBox").await?;
    let user = unwrap_envelope(env, "account check")?;

    let (is_premium, plan_label) = match user.plan {
        1 => (true, Some("Essential".to_string())),
        2 => (true, Some("Pro".to_string())),
        3 => (true, Some("Standard".to_string())),
        _ => (user.is_subscribed, Some("Free".to_string())),
    };
    let days_remaining = user
        .premium_expires_at
        .as_deref()
        .and_then(days_until_rfc3339);

    Ok(DebridAccountInfo {
        provider: DebridProvider::TorBox,
        username: user.email.filter(|s| !s.trim().is_empty()),
        is_premium,
        days_remaining,
        plan_label,
    })
}

pub(super) async fn submit_source(
    base_url: &str,
    api_key: &str,
    source: DebridSource<'_>,
    cancel: &CancellationToken,
) -> Result<String> {
    let url = format!("{base_url}/torrents/createtorrent");
    let mut form = MultipartBuilder::new();
    // `seed = 3` instructs TorBox not to seed after caching.
    form.add_text("seed", "3");
    form.add_text("allow_zip", "false");
    match source {
        DebridSource::Magnet(uri) => form.add_text("magnet", uri),
        DebridSource::TorrentBytes { filename, bytes } => {
            form.add_file("file", filename, "application/x-bittorrent", bytes);
        }
    }
    let (content_type, body) = form.finish();
    let req = irori_core_io::http::client()
        .post(&url)
        .bearer_auth(api_key)
        .header(reqwest::header::CONTENT_TYPE, content_type)
        .body(body);
    let resp = send_cancellable(req, cancel, "TorBox").await?;
    let resp = check_http_status(resp, cancel).await?;
    let env: TbEnvelope<TbCreateData> = read_capped_json(resp, cancel, "TorBox").await?;
    let data = unwrap_envelope(env, "create torrent")?;
    let id = data
        .torrent_id
        .context("TorBox did not return a torrent ID")?;
    Ok(id.to_string())
}

pub(super) async fn poll_status(
    base_url: &str,
    api_key: &str,
    remote_id: &str,
    selected_files: &[usize],
    cancel: &CancellationToken,
) -> Result<DebridRemoteStatus> {
    let url = format!("{base_url}/torrents/mylist");
    let req = irori_core_io::http::client()
        .get(&url)
        .bearer_auth(api_key)
        .query(&[("id", remote_id), ("bypass_cache", "true")]);
    let resp = send_cancellable(req, cancel, "TorBox").await?;
    let resp = check_http_status(resp, cancel).await?;
    let env: TbEnvelope<Value> = read_capped_json(resp, cancel, "TorBox").await?;
    let raw_data = unwrap_envelope(env, "torrent status")?;

    let torrent_val = match raw_data {
        Value::Null => return Err(anyhow::Error::new(RemoteNotFound)),
        Value::Array(mut arr) => {
            if arr.is_empty() {
                return Err(anyhow::Error::new(RemoteNotFound));
            }
            arr.remove(0)
        }
        other => other,
    };
    let info: TbTorrent =
        serde_json::from_value(torrent_val).context("Invalid torrent entry from TorBox")?;

    let title_opt = (!info.name.trim().is_empty()).then(|| info.name.clone());
    let state_lower = info.download_state.to_ascii_lowercase();

    if state_lower.contains("error")
        || state_lower.contains("failed")
        || state_lower.contains("dead")
    {
        return Ok(DebridRemoteStatus::Failed(format!(
            "TorBox torrent failed ({})",
            info.download_state
        )));
    }

    let ready = info.download_present
        || info.download_finished
        || (info.progress >= 1.0 && !info.files.is_empty());
    if ready {
        if info.files.len() > MAX_RESOLVED_FILES {
            bail!(
                "TorBox torrent contains too many files ({})",
                info.files.len()
            );
        }
        let chosen: Vec<&TbFile> = if selected_files.is_empty() {
            info.files.iter().collect()
        } else {
            let filtered: Vec<&TbFile> = info
                .files
                .iter()
                .enumerate()
                .filter(|(ix, _)| selected_files.contains(&(ix + 1)))
                .map(|(_, f)| f)
                .collect();
            if filtered.is_empty() {
                info.files.iter().collect()
            } else {
                filtered
            }
        };

        let mut resolved = Vec::with_capacity(chosen.len());
        for (ix, file) in chosen.iter().enumerate() {
            let dl_url =
                request_download_link(base_url, api_key, remote_id, file.id, cancel).await?;
            let path_source = if !file.name.trim().is_empty() {
                file.name.as_str()
            } else {
                file.short_name.as_str()
            };
            let relative_path =
                sanitize_relative_path(path_source).unwrap_or_else(|| format!("file-{}", ix + 1));
            resolved.push(DebridResolvedFile {
                relative_path,
                download_url: dl_url,
                size_bytes: file.size,
            });
        }
        let title = title_opt.unwrap_or_else(|| {
            resolved
                .first()
                .map(|f| f.relative_path.clone())
                .unwrap_or_else(|| "Download".to_string())
        });
        return Ok(DebridRemoteStatus::Ready {
            title,
            files: resolved,
        });
    }

    let pct = if info.progress <= 1.0 {
        (info.progress * 100.0).clamp(0.0, 100.0)
    } else {
        info.progress.clamp(0.0, 100.0)
    };
    if state_lower.contains("meta") || (pct <= 0.0 && info.download_speed.unwrap_or(0) == 0) {
        Ok(DebridRemoteStatus::Resolving { title: title_opt })
    } else {
        Ok(DebridRemoteStatus::Caching {
            title: title_opt,
            progress_pct: pct,
            speed_bytes_per_sec: info.download_speed,
        })
    }
}

async fn request_download_link(
    base_url: &str,
    api_key: &str,
    remote_id: &str,
    file_id: u64,
    cancel: &CancellationToken,
) -> Result<String> {
    let url = format!("{base_url}/torrents/requestdl");
    let file_id_str = file_id.to_string();
    let req = irori_core_io::http::client()
        .get(&url)
        .bearer_auth(api_key)
        .query(&[
            ("token", api_key),
            ("torrent_id", remote_id),
            ("file_id", file_id_str.as_str()),
            ("zip_link", "false"),
        ]);
    let resp = send_cancellable(req, cancel, "TorBox").await?;
    let resp = check_http_status(resp, cancel).await?;
    let env: TbEnvelope<String> = read_capped_json(resp, cancel, "TorBox").await?;
    let dl = unwrap_envelope(env, "download link")?;
    if dl.trim().is_empty() {
        bail!("TorBox returned an empty download URL");
    }
    Ok(dl)
}

pub(super) async fn delete_remote(
    base_url: &str,
    api_key: &str,
    remote_id: &str,
    cancel: &CancellationToken,
) -> Result<()> {
    let id_num: u64 = remote_id
        .trim()
        .parse()
        .context("invalid TorBox torrent ID")?;
    let url = format!("{base_url}/torrents/controltorrent");
    let body = serde_json::json!({
        "torrent_id": id_num,
        "operation": "delete",
    });
    let req = irori_core_io::http::client()
        .post(&url)
        .bearer_auth(api_key)
        .json(&body);
    let resp = send_cancellable(req, cancel, "TorBox")
        .await
        .context("deleting remote TorBox torrent")?;
    if resp.status().is_success() || resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(());
    }
    bail!(
        "TorBox returned HTTP {} while removing cloud slot",
        resp.status().as_u16()
    );
}

//! Mode 1 (`ExtensionDownloadPlan` -> `irori-depot`) download, redirect/SSRF
//! enforcement, strict budget controls, and bidirectional `fs_guard` checks.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{InstallProgress, Paths};
use irori_core_io::{archive_guard, fs_guard, store_helpers};
use irori_depot::{
    Algorithm, Chunk, Codec, Digest, FileEntry, Finished, Job, Options, Part, Progress, ProgressFn,
    download, path as depot_path,
};
use irori_settings_schema::{AppSettings, OpContext};
use reqwest::header::{AUTHORIZATION, COOKIE, HeaderMap, HeaderName, PROXY_AUTHORIZATION};
use reqwest::redirect::Policy;
use url::{Host, Url};

use crate::records::{ExtensionDownloadCodec, ExtensionDownloadFile, ExtensionDownloadPlan};

/// Maximum redirect hops permitted for extension download requests.
pub const MAX_REDIRECT_HOPS: usize = 5;

/// Validate that `raw_url` uses `https://`, contains no embedded credentials,
/// does not target a non-global literal IP, and matches an entry in
/// `allowed_hosts` (exact host case-insensitively + effective port).
pub fn validate_allowed_url(allowed_hosts: &[String], raw_url: &str) -> Result<Url> {
    validate_url_with_mode(allowed_hosts, raw_url, false)
}

/// Validate a single HTTP redirect hop from `previous` to `next` against
/// `MAX_REDIRECT_HOPS`, `https://`, global-IP-only literal check, and
/// `allowed_hosts`.
pub fn validate_redirect_hop(previous: &[Url], next: &Url, allowed_hosts: &[String]) -> Result<()> {
    validate_redirect_hop_with_mode(previous, next, allowed_hosts, false)
}

/// Returns `true` when `from` and `to` differ in scheme, ASCII-lowercased
/// host, or effective port.
pub fn is_cross_origin(from: &Url, to: &Url) -> bool {
    let same_scheme = from.scheme().eq_ignore_ascii_case(to.scheme());
    let same_host = match (from.host_str(), to.host_str()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    };
    let same_port = from.port_or_known_default() == to.port_or_known_default();
    !(same_scheme && same_host && same_port)
}

/// Strip `Authorization`, `Proxy-Authorization`, `Cookie`, and `Cookie2` when
/// redirecting across origins.
pub fn strip_sensitive_headers_if_cross_origin(from: &Url, to: &Url, headers: &mut HeaderMap) {
    if is_cross_origin(from, to) {
        headers.remove(AUTHORIZATION);
        headers.remove(PROXY_AUTHORIZATION);
        headers.remove(COOKIE);
        headers.remove(HeaderName::from_static("cookie2"));
    }
}

/// Build the hardened `reqwest::Client` for extension downloads:
/// - Global-IP DNS resolver (`irori_core_io::http::global_ip_resolver()`) blocking
///   loopback, `127.0.0.1:6800`, link-local, RFC1918, ULA, and offline traffic.
/// - Hop-by-hop redirect policy: max 5 hops, `https://` only, host+port in
///   `allowed_hosts`, no userinfo, no non-global literal IPs. (`reqwest`
///   additionally strips `Authorization`/`Proxy-Authorization`/`Cookie` on
///   cross-origin hops.)
/// - Zero ambient cookie store (`cookie_store(false)`), raw undecoded body.
pub fn ext_download_client(allowed_hosts: &[String]) -> Result<reqwest::Client> {
    build_download_client(allowed_hosts, false)
}

#[cfg(test)]
pub(crate) fn ext_download_client_for_tests(
    allowed_hosts: &[String],
    allow_http_loopback: bool,
) -> Result<reqwest::Client> {
    build_download_client(allowed_hosts, allow_http_loopback)
}

fn build_download_client(
    allowed_hosts: &[String],
    allow_http_loopback: bool,
) -> Result<reqwest::Client> {
    let policy = build_redirect_policy(allowed_hosts.to_vec(), allow_http_loopback);
    let mut b = irori_core_io::http::download_builder()
        .cookie_store(false)
        .redirect(policy);
    if !allow_http_loopback {
        b = b.dns_resolver(irori_core_io::http::global_ip_resolver());
    }
    b.build().map_err(|e| {
        anyhow::anyhow!(
            "building extension download client failed: {}",
            e.without_url()
        )
    })
}

fn build_redirect_policy(allowed_hosts: Vec<String>, allow_http_loopback: bool) -> Policy {
    Policy::custom(move |attempt| {
        if let Err(err) = validate_redirect_hop_with_mode(
            attempt.previous(),
            attempt.url(),
            &allowed_hosts,
            allow_http_loopback,
        ) {
            return attempt.error(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                err.to_string(),
            ));
        }
        attempt.follow()
    })
}

fn validate_redirect_hop_with_mode(
    previous: &[Url],
    next: &Url,
    allowed_hosts: &[String],
    allow_http_loopback: bool,
) -> Result<()> {
    if previous.len() > MAX_REDIRECT_HOPS {
        bail!("extension download exceeded maximum of {MAX_REDIRECT_HOPS} redirect hops");
    }
    validate_parsed_url(allowed_hosts, next, allow_http_loopback)
}

fn validate_url_with_mode(
    allowed_hosts: &[String],
    raw_url: &str,
    allow_http_loopback: bool,
) -> Result<Url> {
    let parsed = Url::parse(raw_url).map_err(|_| anyhow::anyhow!("malformed download URL"))?;
    validate_parsed_url(allowed_hosts, &parsed, allow_http_loopback)?;
    Ok(parsed)
}

fn validate_parsed_url(
    allowed_hosts: &[String],
    parsed: &Url,
    allow_http_loopback: bool,
) -> Result<()> {
    let scheme_ok = if allow_http_loopback {
        matches!(parsed.scheme(), "https" | "http")
    } else {
        parsed.scheme() == "https"
    };
    if !scheme_ok {
        bail!(
            "extension download URL must use https:// (rejected scheme `{}`)",
            parsed.scheme()
        );
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("extension download URL must not contain embedded credentials");
    }
    let Some(host_parsed) = parsed.host() else {
        bail!("extension download URL is missing a host");
    };
    if !allow_http_loopback {
        match host_parsed {
            Host::Ipv4(v4) if !irori_core_io::http::is_global_ip(IpAddr::V4(v4)) => {
                bail!("extension download URL targets non-global IP address");
            }
            Host::Ipv6(v6) if !irori_core_io::http::is_global_ip(IpAddr::V6(v6)) => {
                bail!("extension download URL targets non-global IP address");
            }
            _ => {}
        }
    }
    let Some(req_host) = parsed.host_str() else {
        bail!("extension download URL is missing a host");
    };
    let req_port = parsed.port_or_known_default();
    let allowed = allowed_hosts.iter().any(|entry| {
        Url::parse(entry).ok().is_some_and(|u| {
            let entry_scheme_ok = if allow_http_loopback {
                matches!(u.scheme(), "https" | "http")
            } else {
                u.scheme() == "https"
            };
            entry_scheme_ok
                && u.username().is_empty()
                && u.password().is_none()
                && u.host_str()
                    .is_some_and(|h| h.eq_ignore_ascii_case(req_host))
                && u.port_or_known_default() == req_port
        })
    });
    if !allowed {
        bail!("extension download host `{req_host}` is not in the granted allowlist");
    }
    Ok(())
}

/// Enforce bidirectional `fs_guard` protection against Irori's `config`,
/// `data`, `cache`, and `state` directories.
pub fn validate_extension_dir(dir: &Path, paths: &Paths) -> Result<()> {
    fs_guard::check_outside_paths(dir, paths)
}

/// Convert a validated [`ExtensionDownloadPlan`] into `irori-depot` [`FileEntry`] items.
pub fn build_file_entries(
    plan: &ExtensionDownloadPlan,
    allowed_hosts: &[String],
) -> Result<Vec<FileEntry>> {
    build_file_entries_with_mode(plan, allowed_hosts, false)
}

fn build_file_entries_with_mode(
    plan: &ExtensionDownloadPlan,
    allowed_hosts: &[String],
    allow_http_loopback: bool,
) -> Result<Vec<FileEntry>> {
    let mut out = Vec::with_capacity(plan.files.len());
    for file in &plan.files {
        out.push(convert_file_entry(
            file,
            allowed_hosts,
            allow_http_loopback,
        )?);
    }
    Ok(out)
}

fn convert_file_entry(
    file: &ExtensionDownloadFile,
    allowed_hosts: &[String],
    allow_http_loopback: bool,
) -> Result<FileEntry> {
    let normalized = depot_path::normalize(&file.path)
        .with_context(|| format!("invalid download file path `{}`", file.path))?;
    let hash = parse_sha256(file.sha256.as_deref())?;

    if file.chunks.is_empty() {
        if file.size > 0 && file.urls.is_empty() {
            bail!("download file `{normalized}` has no URLs");
        }
        for url in &file.urls {
            validate_url_with_mode(allowed_hosts, url, allow_http_loopback)?;
        }
        let mut entry = FileEntry::whole(normalized, file.size, hash, file.urls.clone());
        entry.executable = file.executable;
        return Ok(entry);
    }

    let mut parts = Vec::with_capacity(file.chunks.len());
    for chunk in &file.chunks {
        if chunk.urls.is_empty() {
            bail!(
                "download chunk `{}` for `{normalized}` has no URLs",
                chunk.key
            );
        }
        for url in &chunk.urls {
            validate_url_with_mode(allowed_hosts, url, allow_http_loopback)?;
        }
        let chunk_hash = parse_sha256(chunk.sha256.as_deref())?;
        let codec = match chunk.codec {
            ExtensionDownloadCodec::Raw => Codec::Raw,
            ExtensionDownloadCodec::Zlib => Codec::Zlib,
            ExtensionDownloadCodec::Deflate => Codec::Deflate,
        };
        let built = Arc::new(Chunk {
            key: if chunk.key.is_empty() {
                format!("{normalized}@{}", chunk.offset)
            } else {
                chunk.key.clone()
            },
            urls: chunk.urls.clone(),
            download_size: if chunk.download_size == 0 {
                chunk.size
            } else {
                chunk.download_size
            },
            size: chunk.size,
            hash: chunk_hash,
            codec,
            range: chunk.range,
        });
        let part_size = chunk.part_size.unwrap_or(chunk.size);
        parts.push(Part::new(built, chunk.offset, part_size));
    }

    Ok(FileEntry {
        path: normalized,
        size: file.size,
        hash,
        parts,
        executable: file.executable,
    })
}

fn parse_sha256(raw: Option<&str>) -> Result<Option<Digest>> {
    let Some(hex_str) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let bytes = hex::decode(hex_str).context("invalid sha256 hex digest in download plan")?;
    if bytes.len() != 32 {
        bail!("sha256 digest must be 32 bytes (got {})", bytes.len());
    }
    Ok(Some(Digest::new(Algorithm::Sha256, bytes)))
}

/// Parameters for executing a Mode 1 [`ExtensionDownloadPlan`] via `irori-depot`.
pub struct DownloadExecution<'a> {
    pub install_path: &'a Path,
    pub job_root: &'a Path,
    pub plan: &'a ExtensionDownloadPlan,
    pub allowed_hosts: &'a [String],
    pub journal_path: Option<PathBuf>,
    pub paths: &'a Paths,
    pub app: &'a AppSettings,
    pub ctx: &'a OpContext,
}

/// Execute `plan` via `irori-depot` with `strict_budget = true`, bidirectional
/// `fs_guard` enforcement on both `install_path` and `job_root`, symlink checks
/// on writes and removals, and `ext_download_client(allowed_hosts)`.
pub async fn execute_download_plan(exec: DownloadExecution<'_>) -> Result<Finished> {
    execute_download_plan_with_mode(exec, false).await
}

#[cfg(test)]
pub(crate) async fn execute_download_plan_for_tests(
    exec: DownloadExecution<'_>,
    allow_http_loopback: bool,
) -> Result<Finished> {
    execute_download_plan_with_mode(exec, allow_http_loopback).await
}

async fn execute_download_plan_with_mode(
    exec: DownloadExecution<'_>,
    allow_http_loopback: bool,
) -> Result<Finished> {
    // Enforce bidirectional fs_guard on BOTH install_path and job.root.
    validate_extension_dir(exec.install_path, exec.paths)?;
    validate_extension_dir(exec.job_root, exec.paths)?;

    let files = build_file_entries_with_mode(exec.plan, exec.allowed_hosts, allow_http_loopback)?;
    let mut remove = Vec::with_capacity(exec.plan.remove.len());
    for raw in &exec.plan.remove {
        let norm = depot_path::normalize(raw)
            .with_context(|| format!("invalid removal path `{raw}` in download plan"))?;
        if exec.job_root.exists() {
            let root = exec.job_root.to_path_buf();
            let check = PathBuf::from(&norm);
            store_helpers::blocking_try(move || archive_guard::ensure_no_symlinks(&root, &check))
                .await?;
        }
        remove.push(norm);
    }

    let client = build_download_client(exec.allowed_hosts, allow_http_loopback)?;
    let opts = Options {
        workers: exec.app.max_workers as usize,
        max_bytes_per_sec: u64::from(exec.app.max_download_speed).saturating_mul(1024),
        journal: exec.journal_path,
        retries: if allow_http_loopback { 1 } else { 5 },
        rate_limiter: exec
            .ctx
            .rate_limiter
            .clone()
            .map(irori_depot::SharedRateLimiter::from_hook),
        allow_unknown_size: false,
        strict_budget: true,
        ..Default::default()
    };
    let job = Job {
        root: exec.job_root,
        files: &files,
        remove: &remove,
    };
    let sink = exec.ctx.progress.clone();
    let progress: ProgressFn = Arc::new(move |p: Progress| {
        sink(InstallProgress {
            percent: Some(p.percent),
            bytes_done: Some(p.bytes_done),
            bytes_total: Some(p.bytes_total),
            eta_secs: p.eta_secs,
            download_speed: Some(p.download_speed),
            disk_speed: Some(p.disk_speed),
            bottleneck: p.bottleneck,
            preparing: p.preparing,
        });
    });

    download(&client, job, &opts, progress, &exec.ctx.cancel).await
}

/// Remove an extension game's install directory after verifying BOTH
/// bidirectional `fs_guard::check_outside_paths` and `store_helpers::remove_dir_protected`.
pub async fn remove_installed_dir(
    install_path: PathBuf,
    paths: Arc<Paths>,
    app: Arc<AppSettings>,
) -> Result<()> {
    store_helpers::blocking_try(move || {
        fs_guard::check_outside_paths(&install_path, &paths)?;
        store_helpers::remove_dir_protected(&install_path, &app)
    })
    .await
}

//! Mode 1 (`ExtensionDownloadPlan` -> `irori-depot`) download, redirect/SSRF
//! enforcement, strict budget controls, and bidirectional `fs_guard` checks.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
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

use crate::records::{ExtensionDownloadCodec, ExtensionDownloadPlan};

pub const MAX_REDIRECT_HOPS: usize = 5;

pub fn validate_allowed_url(allowed: &[String], raw: &str) -> Result<Url> {
    validate_url(allowed, raw, false)
}
pub fn validate_redirect_hop(prev: &[Url], next: &Url, allowed: &[String]) -> Result<()> {
    validate_hop(prev, next, allowed, false)
}
pub fn is_cross_origin(a: &Url, b: &Url) -> bool {
    !(a.scheme().eq_ignore_ascii_case(b.scheme())
        && a.host_str()
            .zip(b.host_str())
            .is_some_and(|(x, y)| x.eq_ignore_ascii_case(y))
        && a.port_or_known_default() == b.port_or_known_default())
}

pub fn strip_sensitive_headers_if_cross_origin(from: &Url, to: &Url, headers: &mut HeaderMap) {
    if is_cross_origin(from, to) {
        for h in [
            AUTHORIZATION,
            PROXY_AUTHORIZATION,
            COOKIE,
            HeaderName::from_static("cookie2"),
        ] {
            headers.remove(h);
        }
    }
}

pub fn ext_download_client(allowed: &[String]) -> Result<reqwest::Client> {
    build_download_client(allowed, false)
}

#[cfg(test)]
pub(crate) fn ext_download_client_for_tests(
    allowed: &[String],
    loopback: bool,
) -> Result<reqwest::Client> {
    build_download_client(allowed, loopback)
}

fn build_download_client(allowed: &[String], loopback: bool) -> Result<reqwest::Client> {
    let hosts = allowed.to_vec();
    let policy =
        Policy::custom(
            move |a| match validate_hop(a.previous(), a.url(), &hosts, loopback) {
                Err(e) => a.error(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    e.to_string(),
                )),
                Ok(()) => a.follow(),
            },
        );
    let mut b = irori_core_io::http::download_builder()
        .cookie_store(false)
        .redirect(policy);
    if !loopback {
        b = b.dns_resolver(irori_core_io::http::global_ip_resolver());
    }
    b.build()
        .map_err(|e| anyhow::anyhow!("download client failed: {}", e.without_url()))
}

fn validate_hop(prev: &[Url], next: &Url, allowed: &[String], loopback: bool) -> Result<()> {
    ensure!(prev.len() <= MAX_REDIRECT_HOPS, "too many redirect hops");
    validate_parsed_url(allowed, next, loopback)
}

fn validate_url(allowed: &[String], raw: &str, loopback: bool) -> Result<Url> {
    let parsed = Url::parse(raw).map_err(|_| anyhow::anyhow!("malformed download URL"))?;
    validate_parsed_url(allowed, &parsed, loopback)?;
    Ok(parsed)
}

fn validate_parsed_url(allowed: &[String], u: &Url, loopback: bool) -> Result<()> {
    let ok_scheme = |s: &str| s == "https" || (loopback && s == "http");
    ensure!(ok_scheme(u.scheme()), "URL must use https://");
    ensure!(
        u.username().is_empty() && u.password().is_none(),
        "embedded credentials forbidden"
    );
    let host = u.host().context("missing host")?;
    if !loopback {
        let non_global = match host {
            Host::Ipv4(ip) => !irori_core_io::http::is_global_ip(IpAddr::V4(ip)),
            Host::Ipv6(ip) => !irori_core_io::http::is_global_ip(IpAddr::V6(ip)),
            Host::Domain(_) => false,
        };
        ensure!(!non_global, "non-global IP address forbidden");
    }
    let (rh, rp) = (
        u.host_str().context("missing host")?,
        u.port_or_known_default(),
    );
    let hit = allowed.iter().any(|e| {
        Url::parse(e).ok().is_some_and(|a| {
            ok_scheme(a.scheme())
                && a.username().is_empty()
                && a.password().is_none()
                && a.host_str().is_some_and(|h| h.eq_ignore_ascii_case(rh))
                && a.port_or_known_default() == rp
        })
    });
    ensure!(hit, "download host `{rh}` not in allowlist");
    Ok(())
}

pub fn validate_extension_dir(dir: &Path, paths: &Paths) -> Result<()> {
    fs_guard::check_outside_paths(dir, paths)
}

pub fn build_file_entries(
    plan: &ExtensionDownloadPlan,
    allowed: &[String],
) -> Result<Vec<FileEntry>> {
    build_entries(plan, allowed, false)
}

fn build_entries(
    plan: &ExtensionDownloadPlan,
    allowed: &[String],
    loopback: bool,
) -> Result<Vec<FileEntry>> {
    plan.files
        .iter()
        .map(|f| {
            let norm = depot_path::normalize(&f.path)
                .with_context(|| format!("invalid download path `{}`", f.path))?;
            let hash = parse_sha256(f.sha256.as_deref())?;
            if f.chunks.is_empty() {
                ensure!(
                    f.size == 0 || !f.urls.is_empty(),
                    "file `{norm}` has no URLs"
                );
                for u in &f.urls {
                    validate_url(allowed, u, loopback)?;
                }
                let mut e = FileEntry::whole(norm, f.size, hash, f.urls.clone());
                e.executable = f.executable;
                return Ok(e);
            }
            let mut parts = Vec::with_capacity(f.chunks.len());
            for c in &f.chunks {
                ensure!(!c.urls.is_empty(), "chunk `{}` has no URLs", c.key);
                for u in &c.urls {
                    validate_url(allowed, u, loopback)?;
                }
                let codec = match c.codec {
                    ExtensionDownloadCodec::Raw => Codec::Raw,
                    ExtensionDownloadCodec::Zlib => Codec::Zlib,
                    ExtensionDownloadCodec::Deflate => Codec::Deflate,
                };
                let chunk = Arc::new(Chunk {
                    key: if c.key.is_empty() {
                        format!("{norm}@{}", c.offset)
                    } else {
                        c.key.clone()
                    },
                    urls: c.urls.clone(),
                    download_size: if c.download_size == 0 {
                        c.size
                    } else {
                        c.download_size
                    },
                    size: c.size,
                    hash: parse_sha256(c.sha256.as_deref())?,
                    codec,
                    range: c.range,
                });
                parts.push(Part::new(chunk, c.offset, c.part_size.unwrap_or(c.size)));
            }
            Ok(FileEntry {
                path: norm,
                size: f.size,
                hash,
                parts,
                executable: f.executable,
            })
        })
        .collect()
}

fn parse_sha256(raw: Option<&str>) -> Result<Option<Digest>> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let bytes = hex::decode(s).context("invalid sha256 hex")?;
    ensure!(bytes.len() == 32, "sha256 must be 32 bytes");
    Ok(Some(Digest::new(Algorithm::Sha256, bytes)))
}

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

pub async fn execute_download_plan(exec: DownloadExecution<'_>) -> Result<Finished> {
    exec_plan(exec, false).await
}

#[cfg(test)]
pub(crate) async fn execute_download_plan_for_tests(
    exec: DownloadExecution<'_>,
    loopback: bool,
) -> Result<Finished> {
    exec_plan(exec, loopback).await
}

async fn exec_plan(exec: DownloadExecution<'_>, loopback: bool) -> Result<Finished> {
    validate_extension_dir(exec.install_path, exec.paths)?;
    validate_extension_dir(exec.job_root, exec.paths)?;
    let files = build_entries(exec.plan, exec.allowed_hosts, loopback)?;
    let mut remove = Vec::with_capacity(exec.plan.remove.len());
    for raw in &exec.plan.remove {
        let norm =
            depot_path::normalize(raw).with_context(|| format!("invalid removal path `{raw}`"))?;
        if exec.job_root.exists() {
            let (root, check) = (exec.job_root.to_path_buf(), PathBuf::from(&norm));
            store_helpers::blocking_try(move || archive_guard::ensure_no_symlinks(&root, &check))
                .await?;
        }
        remove.push(norm);
    }
    let client = build_download_client(exec.allowed_hosts, loopback)?;
    let opts = Options {
        workers: exec.app.max_workers as usize,
        max_bytes_per_sec: u64::from(exec.app.max_download_speed).saturating_mul(1024),
        journal: exec.journal_path,
        retries: if loopback { 1 } else { 5 },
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

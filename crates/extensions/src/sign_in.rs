//! Parent-side runner for `irori-sign-in --extension-auth` and startup
//! ephemeral directory orphan sweep (Pilar 1.3 & 2.4).
//!
//! Lifecycle:
//! 1. Creates `<cache_dir>/sign-in-ephemeral/<uuid>` with `0o700` permissions.
//! 2. Spawns `irori-sign-in` beside `current_exe()` passing
//!    `--extension-auth --data-dir <path> --allow-hosts ... --capture-url ...`.
//! 3. Deletes the ephemeral directory immediately after `child.wait()` using
//!    bounded retries (handling transient Windows WebView2 file locks).
//! 4. Exposes [`sweep_orphaned_signin_dirs`] for startup cleanup of any
//!    leftover folders from prior crashes.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core_io::fs_guard;
use url::{Host, Url};

use crate::host_api::kv::ensure_private_dir;

/// Subdirectory under `<cache>` holding ephemeral `--extension-auth` WebView
/// data directories.
pub const SIGN_IN_EPHEMERAL_SUBDIR: &str = "sign-in-ephemeral";

#[cfg(windows)]
const SIGN_IN_BIN_NAME: &str = "irori-sign-in.exe";
#[cfg(not(windows))]
const SIGN_IN_BIN_NAME: &str = "irori-sign-in";

const CLEANUP_MAX_ATTEMPTS: usize = 5;
const CLEANUP_BASE_DELAY_MS: u64 = 50;

/// Validated parameters for launching `irori-sign-in --extension-auth`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionAuthRequest {
    pub url: String,
    pub capture: String,
    pub capture_url: String,
    pub allow_hosts: Vec<String>,
    pub title: Option<String>,
    pub hint: Option<String>,
}

/// Output captured from a completed `irori-sign-in --extension-auth` session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionAuthResult {
    pub captured: String,
}

impl ExtensionAuthRequest {
    /// Validate `url`, `capture`, `capture_url`, and `allow_hosts` before
    /// spawning `irori-sign-in`.
    pub fn validate(&self) -> Result<Vec<String>> {
        if self.capture.trim().is_empty() {
            bail!("--capture pattern must not be empty");
        }
        if self.allow_hosts.is_empty() {
            bail!("--allow-hosts must contain at least one host");
        }
        let mut normalized_hosts = Vec::with_capacity(self.allow_hosts.len());
        for raw in &self.allow_hosts {
            let host = raw.trim().to_ascii_lowercase();
            if !is_valid_bare_host(&host) {
                bail!("invalid host in --allow-hosts: `{raw}`");
            }
            if !normalized_hosts.contains(&host) {
                normalized_hosts.push(host);
            }
        }
        validate_https_in_allowlist(&self.url, &normalized_hosts, "--url")?;
        validate_https_in_allowlist(&self.capture_url, &normalized_hosts, "--capture-url")?;
        Ok(normalized_hosts)
    }
}

/// Build the pure CLI argument list for `irori-sign-in --extension-auth`.
pub fn build_extension_auth_args(
    req: &ExtensionAuthRequest,
    data_dir: &Path,
) -> Result<Vec<String>> {
    let hosts = req.validate()?;
    let mut args = vec![
        "--extension-auth".to_string(),
        "--data-dir".to_string(),
        data_dir.to_string_lossy().into_owned(),
        "--url".to_string(),
        req.url.clone(),
        "--capture".to_string(),
        req.capture.clone(),
        "--capture-url".to_string(),
        req.capture_url.clone(),
        "--allow-hosts".to_string(),
        hosts.join(","),
    ];
    if let Some(title) = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--title".to_string());
        args.push(title.to_string());
    }
    if let Some(hint) = req.hint.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--hint".to_string());
        args.push(hint.to_string());
    }
    Ok(args)
}

/// Resolve `irori-sign-in` strictly beside `current_exe()`.
pub fn resolve_sign_in_binary() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("locate current executable")?;
    let dir = exe
        .parent()
        .context("current executable has no parent directory")?;
    Ok(dir.join(SIGN_IN_BIN_NAME))
}

/// Spawn `irori-sign-in --extension-auth` with a fresh `0o700` ephemeral
/// directory under `<cache_dir>/sign-in-ephemeral/<uuid>`, wait for completion,
/// and always delete the ephemeral directory afterward (with bounded retries
/// for Windows WebView2 file locks).
pub async fn run_extension_auth(
    cache_dir: &Path,
    req: &ExtensionAuthRequest,
    binary_override: Option<&Path>,
) -> Result<ExtensionAuthResult> {
    let binary = match binary_override {
        Some(p) => p.to_path_buf(),
        None => resolve_sign_in_binary()?,
    };
    let ephemeral_root = cache_dir.join(SIGN_IN_EPHEMERAL_SUBDIR);
    ensure_private_dir(&ephemeral_root)?;
    let data_dir = ephemeral_root.join(uuid::Uuid::new_v4().to_string());
    ensure_private_dir(&data_dir)?;

    let args = match build_extension_auth_args(req, &data_dir) {
        Ok(a) => a,
        Err(err) => {
            remove_ephemeral_dir_with_retry(&data_dir).await;
            return Err(err);
        }
    };

    let mut cmd = tokio::process::Command::new(&binary);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let spawn_res = irori_core_io::process::spawn_command(&mut cmd)
        .with_context(|| format!("spawn extension sign-in helper {}", binary.display()));
    let mut child = match spawn_res {
        Ok(c) => c,
        Err(err) => {
            remove_ephemeral_dir_with_retry(&data_dir).await;
            return Err(err);
        }
    };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_task = tokio::spawn(async move { read_bounded_pipe(stdout_pipe, 64 * 1024).await });
    let stderr_task = tokio::spawn(async move { read_bounded_pipe(stderr_pipe, 64 * 1024).await });

    let status_res = child.wait().await;
    // Always delete the ephemeral directory immediately after child exit,
    // regardless of exit status.
    remove_ephemeral_dir_with_retry(&data_dir).await;

    let status = status_res.context("wait for irori-sign-in helper")?;
    let stdout = stdout_task.await.unwrap_or_default();
    let stderr = stderr_task.await.unwrap_or_default();

    if !status.success() {
        let detail = stderr.trim();
        if detail.is_empty() {
            bail!("extension sign-in did not complete (status {status})");
        }
        bail!("extension sign-in failed ({status}): {detail}");
    }

    let captured = stdout.trim().to_string();
    if captured.is_empty() {
        bail!("extension sign-in exited without capturing credentials");
    }
    Ok(ExtensionAuthResult { captured })
}

/// Remove an ephemeral `--data-dir` with bounded exponential backoff retries
/// so transient Windows WebView2 file locks release cleanly.
pub async fn remove_ephemeral_dir_with_retry(dir: &Path) -> bool {
    for attempt in 0..CLEANUP_MAX_ATTEMPTS {
        match remove_ephemeral_entry_no_follow(dir) {
            Ok(()) => return true,
            Err(err) if attempt + 1 < CLEANUP_MAX_ATTEMPTS => {
                let delay = Duration::from_millis(CLEANUP_BASE_DELAY_MS << attempt);
                tracing::debug!(
                    path = %dir.display(),
                    attempt = attempt + 1,
                    "retrying ephemeral sign-in dir cleanup after lock: {err}"
                );
                tokio::time::sleep(delay).await;
            }
            Err(err) => {
                tracing::warn!(
                    path = %dir.display(),
                    "failed to remove ephemeral sign-in dir after {CLEANUP_MAX_ATTEMPTS} attempts: {err:#}"
                );
                return false;
            }
        }
    }
    false
}

/// Sweep orphaned `<cache_dir>/sign-in-ephemeral/*` directories left behind by
/// prior crashes on startup. Returns the number of entries removed.
pub fn sweep_orphaned_signin_dirs(cache_dir: &Path) -> Result<usize> {
    let root = cache_dir.join(SIGN_IN_EPHEMERAL_SUBDIR);
    let meta = match std::fs::symlink_metadata(&root) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e).with_context(|| format!("inspect {}", root.display())),
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        bail!(
            "refusing to sweep non-directory or symlink {}",
            root.display()
        );
    }
    let mut removed = 0usize;
    for entry in std::fs::read_dir(&root).with_context(|| format!("read {}", root.display()))? {
        let entry = entry?;
        let path = entry.path();
        match remove_ephemeral_entry_no_follow(&path) {
            Ok(()) => removed += 1,
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    "failed to sweep orphaned sign-in directory: {err:#}"
                );
            }
        }
    }
    Ok(removed)
}

fn remove_ephemeral_entry_no_follow(path: &Path) -> Result<()> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("stat {}", path.display())),
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        std::fs::remove_file(path).with_context(|| format!("remove {}", path.display()))?;
        return Ok(());
    }
    fs_guard::remove_dir_all(path).with_context(|| format!("remove dir {}", path.display()))
}

async fn read_bounded_pipe<R: tokio::io::AsyncRead + Unpin>(
    pipe: Option<R>,
    limit: usize,
) -> String {
    use tokio::io::AsyncReadExt as _;
    let Some(reader) = pipe else {
        return String::new();
    };
    let mut buf = Vec::new();
    if let Err(err) = reader.take(limit as u64).read_to_end(&mut buf).await {
        tracing::debug!("reading irori-sign-in output pipe ended with error: {err}");
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// Extract validated lowercase bare HTTPS (port 443, global IP) hosts from
/// extension `permissions.hosts` origin entries for `irori-sign-in --allow-hosts`.
pub fn extract_allow_hosts(origins: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in origins {
        let Ok(parsed) = Url::parse(raw.trim()) else {
            continue;
        };
        if parsed.scheme() != "https"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.port().is_some_and(|p| p != 443)
        {
            continue;
        }
        let Some(host) = parsed.host_str() else {
            continue;
        };
        let lower = host.to_ascii_lowercase();
        if !is_valid_bare_host(&lower) {
            continue;
        }
        if !out.contains(&lower) {
            out.push(lower);
        }
    }
    out
}

/// Validate an extension browser sign-in URL against `permissions.hosts` and
/// return `(allow_hosts, capture_url_origin)` suitable for `--extension-auth`.
pub fn validate_extension_sign_in_url(
    raw_url: &str,
    permission_hosts: &[String],
) -> Result<(Vec<String>, String)> {
    let allow_hosts = extract_allow_hosts(permission_hosts);
    if allow_hosts.is_empty() {
        bail!("extension has no valid https:// hosts in permissions.hosts");
    }
    validate_https_in_allowlist(raw_url, &allow_hosts, "--url")?;
    let parsed = Url::parse(raw_url).context("invalid extension sign-in URL")?;
    let host = parsed
        .host_str()
        .context("extension sign-in URL is missing a host")?;
    let capture_url = format!("https://{}/", host.to_ascii_lowercase());
    Ok((allow_hosts, capture_url))
}

/// Create a fresh `0o700` ephemeral `--data-dir` under
/// `<cache_dir>/sign-in-ephemeral/<uuid>`.
pub fn create_ephemeral_sign_in_dir(cache_dir: &Path) -> Result<PathBuf> {
    let ephemeral_root = cache_dir.join(SIGN_IN_EPHEMERAL_SUBDIR);
    ensure_private_dir(&ephemeral_root)?;
    let data_dir = ephemeral_root.join(uuid::Uuid::new_v4().to_string());
    ensure_private_dir(&data_dir)?;
    Ok(data_dir)
}

fn is_valid_bare_host(host: &str) -> bool {
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || host
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | ':' | '@' | '*' | '?' | '#'))
    {
        return false;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return irori_core_io::http::is_global_ip(ip);
    }
    true
}

fn validate_https_in_allowlist(raw_url: &str, allow_hosts: &[String], flag: &str) -> Result<()> {
    let parsed = Url::parse(raw_url).with_context(|| format!("invalid {flag} URL"))?;
    if parsed.scheme() != "https" {
        bail!("{flag} must use https://");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("{flag} must not contain credentials");
    }
    if parsed.port().is_some_and(|p| p != 443) {
        bail!("{flag} must use standard HTTPS port 443");
    }
    match parsed.host() {
        Some(Host::Ipv4(v4)) if !irori_core_io::http::is_global_ip(IpAddr::V4(v4)) => {
            bail!("{flag} host must be a globally routable IP");
        }
        Some(Host::Ipv6(v6)) if !irori_core_io::http::is_global_ip(IpAddr::V6(v6)) => {
            bail!("{flag} host must be a globally routable IP");
        }
        None => bail!("{flag} is missing a host"),
        _ => {}
    }
    let Some(host) = parsed.host_str() else {
        bail!("{flag} is missing a host");
    };
    if !allow_hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
        bail!("{flag} host `{host}` is not in --allow-hosts");
    }
    Ok(())
}

#[cfg(test)]
#[path = "sign_in_tests.rs"]
mod tests;

//! Parent-side runner for `irori-sign-in --extension-auth` and ephemeral directory cleanup.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core_io::fs_guard;
use url::{Host, Url};

use crate::host_api::kv::ensure_private_dir;

pub const SIGN_IN_EPHEMERAL_SUBDIR: &str = "sign-in-ephemeral";
#[cfg(windows)]
const SIGN_IN_BIN_NAME: &str = "irori-sign-in.exe";
#[cfg(not(windows))]
const SIGN_IN_BIN_NAME: &str = "irori-sign-in";
const CLEANUP_MAX_ATTEMPTS: usize = 5;
const CLEANUP_BASE_DELAY_MS: u64 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionAuthRequest {
    pub url: String,
    pub capture: String,
    pub capture_url: String,
    pub allow_hosts: Vec<String>,
    pub title: Option<String>,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionAuthResult {
    pub captured: String,
}

impl ExtensionAuthRequest {
    pub fn validate(&self) -> Result<Vec<String>> {
        if self.capture.trim().is_empty() {
            bail!("--capture pattern must not be empty");
        }
        if self.allow_hosts.is_empty() {
            bail!("--allow-hosts must contain at least one host");
        }
        let mut hosts = Vec::with_capacity(self.allow_hosts.len());
        for raw in &self.allow_hosts {
            let host = raw.trim().to_ascii_lowercase();
            if !is_valid_bare_host(&host) {
                bail!("invalid host in --allow-hosts: `{raw}`");
            }
            if !hosts.contains(&host) {
                hosts.push(host);
            }
        }
        validate_https_in_allowlist(&self.url, &hosts, "--url")?;
        validate_https_in_allowlist(&self.capture_url, &hosts, "--capture-url")?;
        Ok(hosts)
    }
}

pub fn build_extension_auth_args(
    req: &ExtensionAuthRequest,
    data_dir: &Path,
) -> Result<Vec<String>> {
    let hosts = req.validate()?;
    let mut args = vec![
        "--extension-auth".into(),
        "--data-dir".into(),
        data_dir.to_string_lossy().into_owned(),
        "--url".into(),
        req.url.clone(),
        "--capture".into(),
        req.capture.clone(),
        "--capture-url".into(),
        req.capture_url.clone(),
        "--allow-hosts".into(),
        hosts.join(","),
    ];
    for (flag, val) in [("--title", &req.title), ("--hint", &req.hint)] {
        if let Some(s) = val.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            args.extend([flag.into(), s.into()]);
        }
    }
    Ok(args)
}

pub fn resolve_sign_in_binary() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("locate current executable")?;
    Ok(exe
        .parent()
        .context("current executable has no parent directory")?
        .join(SIGN_IN_BIN_NAME))
}

pub async fn run_extension_auth(
    cache_dir: &Path,
    req: &ExtensionAuthRequest,
    binary_override: Option<&Path>,
) -> Result<ExtensionAuthResult> {
    let binary = match binary_override {
        Some(p) => p.to_path_buf(),
        None => resolve_sign_in_binary()?,
    };
    let data_dir = create_ephemeral_sign_in_dir(cache_dir)?;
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
    let mut child = match irori_core_io::process::spawn_command(&mut cmd)
        .with_context(|| format!("spawn extension sign-in helper {}", binary.display()))
    {
        Ok(c) => c,
        Err(err) => {
            remove_ephemeral_dir_with_retry(&data_dir).await;
            return Err(err);
        }
    };
    let (stdout_pipe, stderr_pipe) = (child.stdout.take(), child.stderr.take());
    let stdout_task = tokio::spawn(async move { read_bounded_pipe(stdout_pipe, 64 * 1024).await });
    let stderr_task = tokio::spawn(async move { read_bounded_pipe(stderr_pipe, 64 * 1024).await });
    let status_res = child.wait().await;
    remove_ephemeral_dir_with_retry(&data_dir).await;
    let status = status_res.context("wait for irori-sign-in helper")?;
    let (stdout, stderr) = (
        stdout_task.await.unwrap_or_default(),
        stderr_task.await.unwrap_or_default(),
    );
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

pub async fn remove_ephemeral_dir_with_retry(dir: &Path) -> bool {
    for attempt in 0..CLEANUP_MAX_ATTEMPTS {
        match remove_ephemeral_entry_no_follow(dir) {
            Ok(()) => return true,
            Err(err) if attempt + 1 < CLEANUP_MAX_ATTEMPTS => {
                tracing::debug!(path = %dir.display(), attempt = attempt + 1, "retrying ephemeral sign-in dir cleanup: {err}");
                tokio::time::sleep(Duration::from_millis(CLEANUP_BASE_DELAY_MS << attempt)).await;
            }
            Err(err) => {
                tracing::warn!(path = %dir.display(), "failed to remove ephemeral sign-in dir after {CLEANUP_MAX_ATTEMPTS} attempts: {err:#}");
                return false;
            }
        }
    }
    false
}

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
        let path = entry?.path();
        match remove_ephemeral_entry_no_follow(&path) {
            Ok(()) => removed += 1,
            Err(err) => {
                tracing::warn!(path = %path.display(), "failed to sweep orphaned sign-in dir: {err:#}")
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
        std::fs::remove_file(path).with_context(|| format!("remove {}", path.display()))
    } else {
        fs_guard::remove_dir_all(path).with_context(|| format!("remove dir {}", path.display()))
    }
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
        if is_valid_bare_host(&lower) && !out.contains(&lower) {
            out.push(lower);
        }
    }
    out
}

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
    Ok((
        allow_hosts,
        format!("https://{}/", host.to_ascii_lowercase()),
    ))
}

pub fn create_ephemeral_sign_in_dir(cache_dir: &Path) -> Result<PathBuf> {
    let root = cache_dir.join(SIGN_IN_EPHEMERAL_SUBDIR);
    ensure_private_dir(&root)?;
    let data_dir = root.join(uuid::Uuid::new_v4().to_string());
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
    host.parse::<IpAddr>()
        .map_or(true, irori_core_io::http::is_global_ip)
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
    let host = parsed
        .host_str()
        .with_context(|| format!("{flag} is missing a host"))?;
    if !allow_hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
        bail!("{flag} host `{host}` is not in --allow-hosts");
    }
    Ok(())
}

#[cfg(test)]
#[path = "sign_in_tests.rs"]
mod tests;

//! Aurelia binary discovery, SHA-256 verified GitHub release downloader, and
//! update checker (`Drackrath/Aurelia`).
//!
//! Discovery order:
//! 1. Custom path configured in `iroriAureliaPath`
//! 2. Irori managed tool binary under `<data>/tools/aurelia/`
//! 3. `aurelia` on `PATH` (or host `PATH` inside Flatpak)
//!
//! Downloads fail closed whenever `SHA256SUMS` is missing, malformed, or does
//! not match the downloaded binary's SHA-256 digest.

use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::Paths;
use irori_core::cmd_spec::{CancellationToken, CommandSpec};
use irori_core::install::ProgressSink;
use irori_core_io::github_releases::{CheckKind, GuardedFetch, fetch_guarded_json_with};
use irori_core_io::process::{self, RunOptions};
use irori_core_io::{host, http};
use irori_settings_schema::AppSettings;
use serde::Deserialize;

use crate::download::{self, DigestKind};

/// Latest release endpoint for Aurelia on GitHub.
pub const RELEASES_API: &str = "https://api.github.com/repos/Drackrath/Aurelia/releases/latest";

/// Trusted download URL prefix for official Aurelia release assets.
const TRUSTED_DOWNLOAD_PREFIX: &str = "https://github.com/Drackrath/Aurelia/releases/download/";

/// Sanity cap on the downloaded `aurelia` executable.
const MAX_BINARY_BYTES: u64 = 256 * 1024 * 1024;

/// Sanity cap on the `SHA256SUMS` manifest file.
const MAX_CHECKSUMS_BYTES: usize = 64 * 1024;

/// Maximum time allowed for `aurelia --json capabilities` during update checks.
const CAPABILITIES_TIMEOUT: Duration = Duration::from_secs(5);

/// Maximum stdout/stderr captured from `aurelia --json capabilities`.
const CAPABILITIES_CAPTURE_LIMIT: usize = 64 * 1024;

/// Maximum time allowed for `aurelia daemon stop` before replacing the binary.
const DAEMON_STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// Extra async retry delays (in ms) after stopping the daemon so an exiting
/// `aurelia.exe` process on Windows has time to release its image handle.
const DAEMON_EXIT_RETRY_DELAYS_MS: [u64; 5] = [200, 300, 500, 700, 1000];

/// Serializes concurrent downloads so staging directories never collide.
static INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Where an Aurelia executable was discovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AureliaSource {
    /// Custom path set by the user in `iroriAureliaPath`.
    Custom,
    /// Downloaded and verified by Irori under `<data>/tools/aurelia/`.
    Managed,
    /// Found on `PATH`.
    Path,
}

/// A located `aurelia` executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocatedAurelia {
    pub path: PathBuf,
    pub source: AureliaSource,
    /// Run on the host via `flatpak-spawn` when Irori runs inside a Flatpak
    /// and the binary lives on the host `PATH`.
    pub on_host: bool,
}

/// A newer official Aurelia release available for an active installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AureliaUpdate {
    pub installed: String,
    pub latest: String,
    pub notes_url: Option<String>,
    /// True when the active binary comes from `PATH` or `iroriAureliaPath`
    /// rather than Irori's managed tools directory (notify instead of overwriting).
    pub external: bool,
}

/// Directory holding Irori's managed Aurelia binary.
pub fn managed_dir() -> PathBuf {
    Paths::get().tools_dir().join("aurelia")
}

/// Executable file name on this platform.
pub fn program_name() -> &'static str {
    program_name_for(std::env::consts::OS)
}

#[doc(hidden)]
pub fn program_name_for(os: &str) -> &'static str {
    if os == "windows" {
        "aurelia.exe"
    } else {
        "aurelia"
    }
}

/// Full path to Irori's managed Aurelia binary.
pub fn managed_binary() -> PathBuf {
    managed_dir().join(program_name())
}

/// Official `Drackrath/Aurelia` release asset name for `(os, arch)` using
/// `std::env::consts` names.
pub fn asset_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Some("aurelia_linux_x86_64"),
        ("linux", "aarch64") => Some("aurelia_linux_arm64"),
        ("macos", "x86_64") => Some("aurelia_macos_x86_64"),
        ("macos", "aarch64") => Some("aurelia_macos_arm64"),
        ("windows", "x86_64") => Some("aurelia_windows_x86_64.exe"),
        ("windows", "aarch64") => Some("aurelia_windows_arm64.exe"),
        _ => None,
    }
}

/// Whether an official Aurelia binary is published for this machine.
pub fn offered() -> bool {
    asset_name(std::env::consts::OS, std::env::consts::ARCH).is_some()
}

/// Whether `path` exists as an executable regular file.
#[doc(hidden)]
pub fn is_executable(path: &Path) -> bool {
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

/// Locate `aurelia` synchronously: custom path -> managed tools dir -> `PATH`.
/// Call off the UI thread when invoked from GPUI.
pub fn locate_sync(custom_path: Option<&Path>) -> Option<LocatedAurelia> {
    let managed = managed_binary();
    locate_from(custom_path, Some(&managed), &|name| which::which(name).ok())
}

const SANDBOX_PRIVATE_PREFIXES: &[&str] = &[
    "/app", "/usr", "/tmp", "/var/tmp", "/etc", "/proc", "/sys", "/dev", "/bin", "/sbin", "/lib",
    "/lib64",
];

pub(crate) fn should_run_on_host(
    path: &Path,
    is_linux: bool,
    is_flatpak: bool,
    can_spawn_host: bool,
) -> bool {
    is_linux
        && is_flatpak
        && can_spawn_host
        && matches!(path.components().next(), Some(Component::RootDir))
        && !path.components().any(|c| c == Component::ParentDir)
        && !SANDBOX_PRIVATE_PREFIXES.iter().any(|p| path.starts_with(p))
        && (!path.starts_with("/run") || path.starts_with("/run/media"))
}

/// Build a [`LocatedAurelia`] with `on_host` resolved for the current Flatpak sandbox.
pub async fn located_for(path: PathBuf, source: AureliaSource) -> LocatedAurelia {
    let flatpak = cfg!(target_os = "linux") && host::is_flatpak();
    let on_host = flatpak && should_run_on_host(&path, true, true, host::can_spawn_host().await);
    LocatedAurelia {
        path,
        source,
        on_host,
    }
}

/// Locate `aurelia`, checking the host `PATH` inside a Linux Flatpak.
pub async fn locate(custom_path: Option<&Path>) -> Option<LocatedAurelia> {
    let custom = custom_path.map(Path::to_path_buf);
    let managed = managed_binary();
    if let Some(found) = locate_from(custom.as_deref(), Some(&managed), &|_| None) {
        return Some(located_for(found.path, found.source).await);
    }
    if cfg!(target_os = "linux") && host::is_flatpak() {
        let path = host::find_program("aurelia").await?;
        return Some(LocatedAurelia {
            path,
            source: AureliaSource::Path,
            on_host: true,
        });
    }
    irori_core::task::spawn_blocking(move || locate_from(None, None, &|n| which::which(n).ok()))
        .await
        .ok()
        .flatten()
}

#[doc(hidden)]
pub fn locate_from(
    custom_path: Option<&Path>,
    managed: Option<&Path>,
    on_path: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<LocatedAurelia> {
    if let Some(custom) = custom_path
        && !custom.as_os_str().is_empty()
    {
        let expanded = irori_core::paths::expand_home(&custom.to_string_lossy());
        if is_executable(&expanded) {
            return Some(LocatedAurelia {
                path: expanded,
                source: AureliaSource::Custom,
                on_host: false,
            });
        }
    }
    if let Some(managed) = managed
        && is_executable(managed)
    {
        return Some(LocatedAurelia {
            path: managed.to_path_buf(),
            source: AureliaSource::Managed,
            on_host: false,
        });
    }
    if let Some(found) = on_path("aurelia")
        && is_executable(&found)
    {
        return Some(LocatedAurelia {
            path: found,
            source: AureliaSource::Path,
            on_host: false,
        });
    }
    None
}

#[derive(Debug, Deserialize)]
struct Release {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct CapabilitiesVersion {
    #[serde(default)]
    version: String,
}

/// Normalize a version or tag (`v0.6.1` -> `0.6.1`).
pub fn normalize_version(raw: &str) -> &str {
    raw.trim()
        .strip_prefix('v')
        .or_else(|| raw.trim().strip_prefix('V'))
        .unwrap_or_else(|| raw.trim())
}

/// Compare two semver-like version strings (`0.10.0 > 0.5.0`, `0.6.0 > 0.6.0-rc.1`).
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    fn split(s: &str) -> (Vec<u64>, Option<&str>) {
        let norm = normalize_version(s);
        let (core, pre) = match norm.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (norm, None),
        };
        let nums = core
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect();
        (nums, pre)
    }
    let (a_nums, a_pre) = split(a);
    let (b_nums, b_pre) = split(b);
    let len = a_nums.len().max(b_nums.len());
    for i in 0..len {
        let av = a_nums.get(i).copied().unwrap_or(0);
        let bv = b_nums.get(i).copied().unwrap_or(0);
        match av.cmp(&bv) {
            Ordering::Equal => {}
            ord => return ord,
        }
    }
    match (a_pre, b_pre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(ap), Some(bp)) => ap.cmp(bp),
    }
}

/// Query `<aurelia> --json capabilities` for the installed binary's version.
pub async fn installed_version(located: &LocatedAurelia) -> Option<String> {
    let mut spec = CommandSpec::new(&located.path)
        .arg("--json")
        .arg("capabilities");
    if located.on_host {
        spec = host::flatpak_spawn(spec, true);
    }
    let opts = RunOptions {
        capture_limit: Some(CAPABILITIES_CAPTURE_LIMIT),
        ..Default::default()
    };
    let (output, timed_out) =
        match process::run_with_timeout(&spec, opts, CAPABILITIES_TIMEOUT).await {
            Ok(res) => res,
            Err(e) => {
                tracing::debug!("probing Aurelia version: {e:#}");
                return None;
            }
        };
    if timed_out || output.aborted || output.code != Some(0) {
        return None;
    }
    let parsed: CapabilitiesVersion =
        irori_core_io::json_store::from_str(output.stdout.trim()).ok()?;
    let norm = normalize_version(&parsed.version);
    (!norm.is_empty()).then(|| norm.to_string())
}

/// Check whether a newer official Aurelia release is available when Aurelia is
/// enabled in `app`. Performs zero network traffic when Aurelia is disabled or
/// not installed.
pub async fn check_update(app: &AppSettings, check: CheckKind) -> Result<Option<AureliaUpdate>> {
    if !app.steam_use_aurelia {
        return Ok(None);
    }
    let Some(asset) = asset_name(std::env::consts::OS, std::env::consts::ARCH) else {
        return Ok(None);
    };
    let Some(located) = locate(app.aurelia_path.as_deref()).await else {
        return Ok(None);
    };
    let Some(installed) = installed_version(&located).await else {
        return Ok(None);
    };
    let state_path = irori_core_io::github_releases::state_file();
    check_update_from_api(
        RELEASES_API,
        asset,
        &installed,
        located.source != AureliaSource::Managed,
        check,
        &state_path,
        true,
    )
    .await
}

fn release_cache_path(state_path: &Path) -> PathBuf {
    if state_path.file_name().and_then(|n| n.to_str()) == Some("github-release-checks.json") {
        state_path.with_file_name("aurelia-release-cache.json")
    } else {
        state_path.with_extension("aurelia-cache.json")
    }
}

#[doc(hidden)]
pub async fn check_update_from_api(
    api_url: &str,
    asset: &str,
    installed: &str,
    external: bool,
    check: CheckKind,
    state_path: &Path,
    verify_host: bool,
) -> Result<Option<AureliaUpdate>> {
    let cache_path = release_cache_path(state_path);
    let Some(body) =
        crate::release_checks::fetch_cached_json(crate::release_checks::CachedReleaseRequest {
            api_url,
            cache_key: "aurelia-release-check",
            cache_path: &cache_path,
            state_path,
            check,
            treat_as_github: verify_host,
            fresh_secs: crate::release_checks::RELEASE_CACHE_FRESH_SECS,
        })
        .await
        .context("Couldn't check the latest Aurelia release")?
    else {
        return Ok(None);
    };

    let release: Release = irori_core_io::json_store::from_str(&body)
        .context("Couldn't read the Aurelia release details")?;

    let latest = normalize_version(&release.tag_name);
    if latest.is_empty() || compare_versions(latest, installed) != Ordering::Greater {
        return Ok(None);
    }

    // Only advertise an in-place update when the release carries both this
    // platform's asset and its fail-closed SHA256SUMS manifest from trusted hosts.
    if !external {
        let Some(binary_asset) = release.assets.iter().find(|a| a.name == asset) else {
            return Ok(None);
        };
        let Some(sums_asset) = release.assets.iter().find(|a| a.name == "SHA256SUMS") else {
            return Ok(None);
        };
        if verify_host
            && (!binary_asset
                .browser_download_url
                .starts_with(TRUSTED_DOWNLOAD_PREFIX)
                || !sums_asset
                    .browser_download_url
                    .starts_with(TRUSTED_DOWNLOAD_PREFIX))
        {
            return Ok(None);
        }
    }

    let notes_url = (!release.html_url.trim().is_empty()).then_some(release.html_url);
    Ok(Some(AureliaUpdate {
        installed: normalize_version(installed).to_string(),
        latest: latest.to_string(),
        notes_url,
        external,
    }))
}

/// Parse a `SHA256SUMS` file and extract the 64-character hex SHA-256 digest
/// for `target_asset`. Returns `None` if absent or malformed.
#[doc(hidden)]
pub fn parse_sha256sums(contents: &str, target_asset: &str) -> Option<String> {
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hex) = parts.next() else { continue };
        let Some(raw_name) = parts.next() else {
            continue;
        };
        // Standard sha256sum prefixes binary mode with `*` or `./`.
        let name = raw_name
            .trim_start_matches('*')
            .trim_start_matches("./")
            .rsplit('/')
            .next()
            .unwrap_or(raw_name);
        if name == target_asset && hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hex.to_ascii_lowercase());
        }
    }
    None
}

#[doc(hidden)]
pub struct InstallTarget<'a> {
    pub api_url: &'a str,
    pub asset: &'a str,
    pub bin_name: &'a str,
    pub dest: &'a Path,
    pub state_path: &'a Path,
    pub verify_host: bool,
}

/// Download the latest official `Drackrath/Aurelia` release binary for this
/// platform into [`managed_dir`], verifying its SHA-256 digest against the
/// release's `SHA256SUMS` file (fail-closed).
pub async fn install(progress: &ProgressSink, cancel: &CancellationToken) -> Result<PathBuf> {
    let _guard = INSTALL_LOCK.lock().await;
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let asset = asset_name(os, arch)
        .context("No official Aurelia binary is available for this platform")?;
    let state_path = irori_core_io::github_releases::state_file();
    let dest = managed_dir();
    install_from_api(
        InstallTarget {
            api_url: RELEASES_API,
            asset,
            bin_name: program_name_for(os),
            dest: &dest,
            state_path: &state_path,
            verify_host: true,
        },
        progress,
        cancel,
    )
    .await
}

#[doc(hidden)]
pub async fn install_from_api(
    target: InstallTarget<'_>,
    progress: &ProgressSink,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    if cancel.is_cancelled() {
        return Err(download::Cancelled.into());
    }

    let body = match fetch_guarded_json_with(
        target.api_url,
        None,
        "aurelia-release",
        false,
        CheckKind::Manual,
        target.state_path,
        None,
        target.verify_host,
    )
    .await
    .context("Couldn't check the latest Aurelia release")?
    {
        GuardedFetch::Updated(body) => body,
        GuardedFetch::NotFound => bail!("No published Aurelia release was found"),
        GuardedFetch::Unchanged => bail!("Unexpected empty response from GitHub releases"),
    };

    let release: Release = irori_core_io::json_store::from_str(&body)
        .context("Couldn't read the Aurelia release details")?;

    let binary_asset = release
        .assets
        .iter()
        .find(|a| a.name == target.asset)
        .with_context(|| {
            format!(
                "Aurelia release {} has no asset named {}",
                release.tag_name, target.asset
            )
        })?;

    let sums_asset = release
        .assets
        .iter()
        .find(|a| a.name == "SHA256SUMS")
        .with_context(|| {
            format!(
                "Aurelia release {} is missing its SHA256SUMS file, refusing unverified download",
                release.tag_name
            )
        })?;

    if target.verify_host {
        for url in [
            &binary_asset.browser_download_url,
            &sums_asset.browser_download_url,
        ] {
            if !url.starts_with(TRUSTED_DOWNLOAD_PREFIX) {
                bail!("Refusing to download Aurelia from an unexpected address: {url}");
            }
        }
    }

    let sums_text = fetch_checksums_file(&sums_asset.browser_download_url, cancel).await?;
    let expected_sha256 = parse_sha256sums(&sums_text, target.asset).with_context(|| {
        format!(
            "SHA256SUMS in Aurelia release {} has no valid SHA-256 entry for {}",
            release.tag_name, target.asset
        )
    })?;

    let staging = target.dest.join(".download");
    let staged_file = staging.join(target.asset);
    let download_result = download::download_hashed(
        &binary_asset.browser_download_url,
        &staged_file,
        progress,
        cancel,
        DigestKind::Sha256,
    )
    .await
    .context("Couldn't download Aurelia");

    let program = target.dest.join(target.bin_name);
    let result = match download_result {
        Ok(got) => {
            if got.bytes == 0 {
                Err(anyhow::anyhow!("The downloaded Aurelia binary is empty"))
            } else if got.bytes > MAX_BINARY_BYTES {
                Err(anyhow::anyhow!(
                    "The downloaded Aurelia binary exceeds the maximum expected size"
                ))
            } else if !download::checksum_matches(&expected_sha256, &got.digest) {
                Err(anyhow::anyhow!(
                    "The downloaded Aurelia binary doesn't match SHA256SUMS, so it wasn't installed"
                ))
            } else {
                let replacing_existing = is_executable(&program);
                if replacing_existing {
                    stop_managed_daemon(&program).await;
                }
                finalize_binary_async(&staged_file, &program, replacing_existing).await
            }
        }
        Err(err) => Err(err),
    };

    if let Err(e) = irori_core_io::fs_guard::remove_dir_all_async(&staging).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("cleaning Aurelia staging dir {}: {e}", staging.display());
    }
    result.map(|()| program)
}

async fn fetch_checksums_file(url: &str, cancel: &CancellationToken) -> Result<String> {
    let mut resp = tokio::select! {
        _ = cancel.cancelled() => return Err(download::Cancelled.into()),
        res = http::client().get(url).send() => {
            res.map_err(|e| e.without_url())
                .context("Couldn't download Aurelia SHA256SUMS")?
        }
    };
    if !resp.status().is_success() {
        bail!(
            "Downloading Aurelia SHA256SUMS failed (HTTP {})",
            resp.status()
        );
    }
    if let Some(len) = resp.content_length()
        && len > MAX_CHECKSUMS_BYTES as u64
    {
        bail!("Aurelia SHA256SUMS file is unexpectedly large");
    }
    let mut buf = Vec::new();
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(download::Cancelled.into()),
            res = resp.chunk() => {
                res.map_err(|e| e.without_url())
                    .context("Couldn't read Aurelia SHA256SUMS")?
            }
        };
        let Some(chunk) = chunk else { break };
        if buf.len().saturating_add(chunk.len()) > MAX_CHECKSUMS_BYTES {
            bail!("Aurelia SHA256SUMS file is unexpectedly large");
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf).context("Aurelia SHA256SUMS is not valid UTF-8")
}

/// Stop an existing managed Aurelia daemon before replacing the binary in-place.
async fn stop_managed_daemon(program: &Path) {
    let mut spec = CommandSpec::new(program).arg("daemon").arg("stop");
    if located_for(program.to_path_buf(), AureliaSource::Managed)
        .await
        .on_host
    {
        spec = host::flatpak_spawn(spec, true);
    }
    let opts = RunOptions {
        capture_limit: Some(CAPABILITIES_CAPTURE_LIMIT),
        ..Default::default()
    };
    match process::run_with_timeout(&spec, opts, DAEMON_STOP_TIMEOUT).await {
        Ok((_, true)) => {
            tracing::warn!(path = %program.display(), "timed out waiting for `aurelia daemon stop` before update")
        }
        Ok((out, false)) if out.code != Some(0) => {
            tracing::debug!(path = %program.display(), code = ?out.code, stderr = %out.stderr.trim(), "aurelia daemon stop returned non-zero before update")
        }
        Ok(_) => {
            tracing::debug!(path = %program.display(), "stopped Aurelia background daemon before binary update")
        }
        Err(err) => {
            tracing::warn!(path = %program.display(), "failed to invoke `aurelia daemon stop` before update: {err:#}")
        }
    }
}

async fn cleanup_part_async(partial: &Path) {
    if let Err(e) = tokio::fs::remove_file(partial).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("cleaning Aurelia part file {}: {e}", partial.display());
    }
}

/// True when `err` indicates the destination executable is still locked by a
/// running process (Windows `ERROR_ACCESS_DENIED` 5, `ERROR_SHARING_VIOLATION`
/// 32, `ERROR_LOCK_VIOLATION` 33, or Unix `ETXTBSY` 26).
pub(crate) fn is_binary_locked_error(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::PermissionDenied {
        return true;
    }
    #[cfg(windows)]
    {
        matches!(err.raw_os_error(), Some(5 | 32 | 33))
    }
    #[cfg(unix)]
    {
        err.raw_os_error() == Some(26)
    }
    #[cfg(not(any(windows, unix)))]
    {
        false
    }
}

fn format_finalize_error(err: std::io::Error, replacing_existing: bool) -> anyhow::Error {
    if replacing_existing && is_binary_locked_error(&err) {
        anyhow::Error::new(err).context(
            "Aurelia daemon is still running and locked the binary; stop it with `aurelia daemon stop` and retry the update",
        )
    } else {
        anyhow::Error::new(err).context("Couldn't save Aurelia binary")
    }
}

async fn finalize_binary_async(
    staged: &Path,
    program: &Path,
    replacing_existing: bool,
) -> Result<()> {
    if let Some(dir) = program.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .with_context(|| format!("creating {}", dir.display()))?;
    }
    let mut part_name = program.as_os_str().to_os_string();
    part_name.push(".part");
    let partial = PathBuf::from(part_name);

    tokio::fs::copy(staged, &partial)
        .await
        .with_context(|| format!("copying Aurelia binary to {}", partial.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Err(err) =
            tokio::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755)).await
        {
            cleanup_part_async(&partial).await;
            return Err(err).context("Couldn't make Aurelia executable");
        }
    }

    let mut last_err = match irori_core_io::fs_part::finalize_part_async(&partial, program).await {
        Ok(()) => return Ok(()),
        Err(err) => err,
    };

    if replacing_existing && is_binary_locked_error(&last_err) {
        for (attempt, delay_ms) in DAEMON_EXIT_RETRY_DELAYS_MS.iter().copied().enumerate() {
            tracing::debug!(path = %program.display(), attempt = attempt + 1, delay_ms, "waiting for Aurelia daemon to release executable lock: {last_err}");
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            match irori_core_io::fs_part::finalize_part_async(&partial, program).await {
                Ok(()) => return Ok(()),
                Err(err) => {
                    last_err = err;
                    if !is_binary_locked_error(&last_err) {
                        break;
                    }
                }
            }
        }
    }

    cleanup_part_async(&partial).await;
    Err(format_finalize_error(last_err, replacing_existing))
}

#[cfg(test)]
mod tests;

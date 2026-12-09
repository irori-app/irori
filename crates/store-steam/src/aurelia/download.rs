//! Aurelia binary discovery and on-demand SHA-256 verified GitHub release
//! downloader (`Drackrath/Aurelia`).
//!
//! Discovery order:
//! 1. Custom path configured in `iroriAureliaPath`
//! 2. Irori managed tool binary under `<data>/tools/aurelia/`
//! 3. `aurelia` on `PATH` (or host `PATH` inside Flatpak)
//!
//! Downloads fail closed whenever `SHA256SUMS` is missing, malformed, or does
//! not match the downloaded binary's SHA-256 digest.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::github_releases::{CheckKind, GuardedFetch, fetch_guarded_json_with};
use irori_core::install::ProgressSink;
use irori_core::process::CancellationToken;
use irori_core::{Paths, host, http};
use irori_runtime::download::{self, DigestKind};
use serde::Deserialize;

/// Latest release endpoint for Aurelia on GitHub.
pub const RELEASES_API: &str = "https://api.github.com/repos/Drackrath/Aurelia/releases/latest";

/// Trusted download URL prefix for official Aurelia release assets.
const TRUSTED_DOWNLOAD_PREFIX: &str = "https://github.com/Drackrath/Aurelia/releases/download/";

/// Sanity cap on the downloaded `aurelia` executable.
const MAX_BINARY_BYTES: u64 = 256 * 1024 * 1024;

/// Sanity cap on the `SHA256SUMS` manifest file.
const MAX_CHECKSUMS_BYTES: usize = 64 * 1024;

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

/// Directory holding Irori's managed Aurelia binary.
pub fn managed_dir() -> PathBuf {
    Paths::get().tools_dir().join("aurelia")
}

/// Executable file name on this platform.
pub fn program_name() -> &'static str {
    program_name_for(std::env::consts::OS)
}

pub(crate) fn program_name_for(os: &str) -> &'static str {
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
pub(crate) fn is_executable(path: &Path) -> bool {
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

/// Locate `aurelia`, checking the host `PATH` inside a Linux Flatpak.
pub async fn locate(custom_path: Option<&Path>) -> Option<LocatedAurelia> {
    let custom = custom_path.map(Path::to_path_buf);
    let managed = managed_binary();
    if let Some(found) = locate_from(custom.as_deref(), Some(&managed), &|_| None) {
        return Some(found);
    }
    if cfg!(target_os = "linux") && host::is_flatpak() {
        if let Some(path) = host::find_program("aurelia").await {
            return Some(LocatedAurelia {
                path,
                source: AureliaSource::Path,
                on_host: true,
            });
        }
        return None;
    }
    irori_core::task::spawn_blocking(move || {
        locate_from(None, None, &|name| which::which(name).ok())
    })
    .await
    .ok()
    .flatten()
}

pub(crate) fn locate_from(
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
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

/// Parse a `SHA256SUMS` file and extract the 64-character hex SHA-256 digest
/// for `target_asset`. Returns `None` if absent or malformed.
pub(crate) fn parse_sha256sums(contents: &str, target_asset: &str) -> Option<String> {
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

pub(crate) struct InstallTarget<'a> {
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
    let state_path = irori_core::github_releases::state_file();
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

pub(crate) async fn install_from_api(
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

    let release: Release = irori_core::json_store::from_str(&body)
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
                let src = staged_file.clone();
                let dst = program.clone();
                irori_core::task::spawn_blocking(move || finalize_binary(&src, &dst))
                    .await
                    .context("Aurelia install task failed")?
            }
        }
        Err(err) => Err(err),
    };

    if let Err(e) = tokio::fs::remove_dir_all(&staging).await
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

fn finalize_binary(staged: &Path, program: &Path) -> Result<()> {
    if let Some(dir) = program.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let mut part_name = program.as_os_str().to_os_string();
    part_name.push(".part");
    let partial = PathBuf::from(part_name);

    std::fs::copy(staged, &partial)
        .with_context(|| format!("copying Aurelia binary to {}", partial.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Err(err) = std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755))
        {
            let _ = std::fs::remove_file(&partial);
            return Err(err).context("Couldn't make Aurelia executable");
        }
    }

    if let Err(err) = irori_core::fs_part::finalize_part(&partial, program) {
        let _ = std::fs::remove_file(&partial);
        return Err(err).context("Couldn't save Aurelia binary");
    }
    Ok(())
}

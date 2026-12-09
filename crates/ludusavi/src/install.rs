//! On-demand Ludusavi downloader for one-click installation.
//!
//! Fetches the latest release metadata from `mtkennerly/ludusavi` via Irori's
//! shared GitHub release-check guard, downloads the portable archive matching
//! this platform, verifies its SHA-256 digest when provided by GitHub, and
//! extracts only the `ludusavi` binary into `<data>/tools/ludusavi/`.

use std::io::{BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::Paths;
use irori_core::github_releases::{CheckKind, GuardedFetch, fetch_guarded_json_with};
use irori_core::install::ignore_progress;
use irori_core::process::CancellationToken;
use irori_runtime::download::{self, DigestKind};
use serde::Deserialize;

/// Latest release endpoint for Ludusavi on GitHub.
pub const RELEASES_API: &str = "https://api.github.com/repos/mtkennerly/ludusavi/releases/latest";

/// Trusted download URL prefix for official Ludusavi release assets.
const TRUSTED_DOWNLOAD_PREFIX: &str = "https://github.com/mtkennerly/ludusavi/releases/download/";

/// Sanity cap on the unpacked `ludusavi` executable (currently ~35 MiB).
const MAX_BINARY_BYTES: u64 = 256 * 1024 * 1024;

/// Serializes concurrent installs so staging directories never collide.
static INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Directory holding Irori's managed Ludusavi binary.
pub fn managed_dir() -> PathBuf {
    Paths::get().tools_dir().join("ludusavi")
}

/// Executable file name on this platform.
pub fn program_name() -> &'static str {
    program_name_for(std::env::consts::OS)
}

fn program_name_for(os: &str) -> &'static str {
    if os == "windows" {
        "ludusavi.exe"
    } else {
        "ludusavi"
    }
}

/// Full path to Irori's managed Ludusavi binary.
pub fn managed_binary() -> PathBuf {
    managed_dir().join(program_name())
}

/// Expected release archive suffix for `(os, arch)` using `std::env::consts`
/// names. Returns `None` where upstream does not publish a matching binary
/// (for example Linux ARM64 or Intel macOS).
pub fn asset_suffix(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Some("-linux.tar.gz"),
        ("macos", "aarch64") => Some("-mac.tar.gz"),
        ("windows", "x86_64" | "aarch64") => Some("-win64.zip"),
        ("windows", "x86") => Some("-win32.zip"),
        _ => None,
    }
}

/// Whether Irori offers one-click Ludusavi installation on this machine.
pub fn offered() -> bool {
    asset_suffix(std::env::consts::OS, std::env::consts::ARCH).is_some()
}

/// Whether `path` is an existing executable file.
pub(crate) fn is_program(path: &Path) -> bool {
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
    #[serde(default)]
    digest: Option<String>,
}

/// Extract a 64-char hex SHA-256 digest from GitHub's `"sha256:<hex>"` field.
fn parse_sha256_digest(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

fn select_asset<'a>(assets: &'a [ReleaseAsset], suffix: &str) -> Option<&'a ReleaseAsset> {
    assets.iter().find(|a| {
        let lower = a.name.to_ascii_lowercase();
        lower.starts_with("ludusavi-") && lower.ends_with(suffix)
    })
}

struct InstallTarget<'a> {
    api_url: &'a str,
    suffix: &'a str,
    bin_name: &'a str,
    dest: &'a Path,
    state_path: &'a Path,
    verify_host: bool,
}

/// Download and install the latest official Ludusavi binary into [`managed_dir`].
pub async fn install(cancel: &CancellationToken) -> Result<PathBuf> {
    let _guard = INSTALL_LOCK.lock().await;
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let suffix = asset_suffix(os, arch)
        .context("No official Ludusavi binary is available for this platform")?;
    let state_path = irori_core::github_releases::state_file();
    let dest = managed_dir();
    install_from_api(
        InstallTarget {
            api_url: RELEASES_API,
            suffix,
            bin_name: program_name_for(os),
            dest: &dest,
            state_path: &state_path,
            verify_host: true,
        },
        cancel,
    )
    .await
}

async fn install_from_api(
    target: InstallTarget<'_>,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    if cancel.is_cancelled() {
        return Err(download::Cancelled.into());
    }

    let body = match fetch_guarded_json_with(
        target.api_url,
        None,
        "ludusavi-release",
        false,
        CheckKind::Manual,
        target.state_path,
        None,
        target.verify_host,
    )
    .await
    .context("Couldn’t check the latest Ludusavi release")?
    {
        GuardedFetch::Updated(body) => body,
        GuardedFetch::NotFound => bail!("No published Ludusavi release was found"),
        GuardedFetch::Unchanged => bail!("Unexpected empty response from GitHub releases"),
    };

    let release: Release = irori_core::json_store::from_str(&body)
        .context("Couldn’t read the Ludusavi release details")?;
    let asset = select_asset(&release.assets, target.suffix).with_context(|| {
        format!(
            "Ludusavi release {} has no download matching *{}",
            release.tag_name, target.suffix
        )
    })?;

    if target.verify_host
        && !asset
            .browser_download_url
            .starts_with(TRUSTED_DOWNLOAD_PREFIX)
    {
        bail!(
            "Refusing to download Ludusavi from an unexpected address: {}",
            asset.browser_download_url
        );
    }

    let expected_sha256 = asset
        .digest
        .as_deref()
        .and_then(parse_sha256_digest)
        .map(str::to_string);
    if asset.digest.is_some() && expected_sha256.is_none() {
        tracing::warn!(
            asset = %asset.name,
            "ignoring unsupported Ludusavi asset digest format"
        );
    } else if expected_sha256.is_none() {
        tracing::warn!(
            asset = %asset.name,
            "Ludusavi release metadata did not include a SHA-256 digest"
        );
    }

    let staging = target.dest.join(".download");
    let archive = staging.join(&asset.name);
    let download_result = download::download_hashed(
        &asset.browser_download_url,
        &archive,
        &ignore_progress(),
        cancel,
        DigestKind::Sha256,
    )
    .await
    .context("Couldn’t download Ludusavi");

    let program = target.dest.join(target.bin_name);
    let result = match download_result {
        Ok(got) => {
            if let Some(expected) = expected_sha256.as_deref()
                && !download::checksum_matches(expected, &got.digest)
            {
                Err(anyhow::anyhow!(
                    "The downloaded Ludusavi archive doesn’t match its SHA-256 checksum, so it wasn’t used"
                ))
            } else {
                let archive_path = archive.clone();
                let target_path = program.clone();
                let bin_owned = target.bin_name.to_string();
                let is_zip = target.suffix.ends_with(".zip");
                irori_core::task::spawn_blocking(move || -> Result<()> {
                    if is_zip {
                        extract_zip(&archive_path, &target_path, &bin_owned)
                    } else {
                        extract_tar_gz(&archive_path, &target_path, &bin_owned)
                    }
                })
                .await
                .context("Ludusavi extraction task failed")?
            }
        }
        Err(err) => Err(err),
    };

    if let Err(e) = tokio::fs::remove_dir_all(&staging).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("cleaning Ludusavi staging dir {}: {e}", staging.display());
    }
    result.map(|()| program)
}

fn entry_matches(raw_path: &str, bin_name: &str) -> bool {
    let normalized = raw_path.replace('\\', "/");
    normalized
        .rsplit('/')
        .next()
        .is_some_and(|base| base.eq_ignore_ascii_case(bin_name))
}

fn write_extracted_binary(mut reader: impl std::io::Read, program: &Path) -> Result<()> {
    if let Some(dir) = program.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let partial = part_path(program);
    let copied = (|| -> Result<()> {
        let mut out = std::fs::File::create(&partial)
            .with_context(|| format!("creating {}", partial.display()))?;
        let mut limited = (&mut reader).take(MAX_BINARY_BYTES + 1);
        let mut buf = vec![0u8; 64 * 1024];
        let mut written = 0u64;
        loop {
            let n = limited.read(&mut buf)?;
            if n == 0 {
                break;
            }
            written += n as u64;
            if written > MAX_BINARY_BYTES {
                bail!("Ludusavi binary exceeds the maximum expected size");
            }
            out.write_all(&buf[..n])?;
        }
        if written == 0 {
            bail!("Ludusavi binary in the archive is empty");
        }
        out.sync_all()?;
        Ok(())
    })();

    if let Err(err) = copied {
        let _ = std::fs::remove_file(&partial);
        return Err(err).context("Couldn’t unpack Ludusavi");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Err(err) = std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755))
        {
            let _ = std::fs::remove_file(&partial);
            return Err(err).context("Couldn’t make Ludusavi executable");
        }
    }

    if let Err(err) = irori_core::fs_part::finalize_part(&partial, program) {
        let _ = std::fs::remove_file(&partial);
        return Err(err).context("Couldn’t save Ludusavi");
    }
    Ok(())
}

fn part_path(program: &Path) -> PathBuf {
    let mut name = program.as_os_str().to_os_string();
    name.push(".part");
    PathBuf::from(name)
}

/// Extract only `bin_name` from a `.tar.gz` archive into `program`.
/// Archive entry paths never control the output location.
fn extract_tar_gz(archive: &Path, program: &Path, bin_name: &str) -> Result<()> {
    let file =
        std::fs::File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(BufReader::new(file)));
    for entry in tar.entries().context("The Ludusavi download is damaged")? {
        let entry = entry.context("The Ludusavi download is damaged")?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().context("The Ludusavi download is damaged")?;
        if entry_matches(&path.to_string_lossy(), bin_name) {
            return write_extracted_binary(entry, program);
        }
    }
    bail!("The Ludusavi download doesn’t contain {bin_name}")
}

/// Extract only `bin_name` from a `.zip` archive into `program`.
/// Archive entry paths never control the output location.
fn extract_zip(archive: &Path, program: &Path, bin_name: &str) -> Result<()> {
    let file =
        std::fs::File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut zip =
        zip::ZipArchive::new(BufReader::new(file)).context("The Ludusavi download is damaged")?;
    let index = (0..zip.len())
        .find(|&i| {
            zip.by_index(i)
                .is_ok_and(|e| e.is_file() && e.name().is_ok_and(|n| entry_matches(&n, bin_name)))
        })
        .with_context(|| format!("The Ludusavi download doesn’t contain {bin_name}"))?;
    let entry = zip
        .by_index(index)
        .context("The Ludusavi download is damaged")?;
    write_extracted_binary(entry, program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_depot::test_server::{Resp, TestServer};
    use sha2::{Digest as _, Sha256};

    fn tar_gz_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let gz = flate2::write::GzEncoder::new(&mut out, flate2::Compression::default());
            let mut tar = tar::Builder::new(gz);
            for (name, data) in entries {
                let mut header = tar::Header::new_gnu();
                header.set_size(data.len() as u64);
                header.set_mode(0o755);
                header.set_cksum();
                tar.append_data(&mut header, *name, *data).unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap();
        }
        out
    }

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            for (name, data) in entries {
                let options = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated);
                zip.start_file(*name, options).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    #[test]
    fn picks_asset_suffix_per_platform() {
        assert_eq!(asset_suffix("linux", "x86_64"), Some("-linux.tar.gz"));
        assert_eq!(asset_suffix("linux", "aarch64"), None);
        assert_eq!(asset_suffix("macos", "aarch64"), Some("-mac.tar.gz"));
        assert_eq!(asset_suffix("macos", "x86_64"), None);
        assert_eq!(asset_suffix("windows", "x86_64"), Some("-win64.zip"));
        assert_eq!(asset_suffix("windows", "aarch64"), Some("-win64.zip"));
        assert_eq!(asset_suffix("windows", "x86"), Some("-win32.zip"));
    }

    #[test]
    fn parses_github_sha256_digest() {
        let good = format!("sha256:{}", "a".repeat(64));
        assert_eq!(parse_sha256_digest(&good), Some("a".repeat(64).as_str()));
        assert_eq!(parse_sha256_digest("sha256:short"), None);
        assert_eq!(parse_sha256_digest("md5:1234"), None);
    }

    #[tokio::test]
    async fn installs_from_tar_gz_and_verifies_sha256() {
        let archive = tar_gz_bytes(&[("ludusavi", b"#!/bin/sh\necho ludusavi 0.31.0\n")]);
        let good_sha = hex::encode(Sha256::digest(&archive));
        let bad_sha = "0".repeat(64);
        let server = {
            let archive = archive.clone();
            TestServer::start(move |req| {
                let host = req.header("host").unwrap_or("127.0.0.1");
                match req.path.as_str() {
                    "/good" => {
                        let body = serde_json::json!({
                            "tag_name": "v0.31.0",
                            "assets": [
                                {
                                    "name": "ludusavi-v0.31.0-legal.zip",
                                    "browser_download_url": format!("http://{host}/legal.zip"),
                                    "digest": format!("sha256:{bad_sha}"),
                                },
                                {
                                    "name": "ludusavi-v0.31.0-linux.tar.gz",
                                    "browser_download_url": format!("http://{host}/ludusavi-v0.31.0-linux.tar.gz"),
                                    "digest": format!("sha256:{good_sha}"),
                                }
                            ]
                        });
                        Resp::json(body)
                    }
                    "/bad" => {
                        let body = serde_json::json!({
                            "tag_name": "v0.31.0",
                            "assets": [
                                {
                                    "name": "ludusavi-v0.31.0-linux.tar.gz",
                                    "browser_download_url": format!("http://{host}/ludusavi-v0.31.0-linux.tar.gz"),
                                    "digest": format!("sha256:{bad_sha}"),
                                }
                            ]
                        });
                        Resp::json(body)
                    }
                    "/ludusavi-v0.31.0-linux.tar.gz" => Resp {
                        status: 200,
                        body: archive.clone(),
                        ..Default::default()
                    },
                    _ => Resp::status(404),
                }
            })
        };

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let dest = dir.path().join("ludusavi");
        let cancel = CancellationToken::new();

        let err = install_from_api(
            InstallTarget {
                api_url: &server.url("/bad"),
                suffix: "-linux.tar.gz",
                bin_name: "ludusavi",
                dest: &dest,
                state_path: &state,
                verify_host: false,
            },
            &cancel,
        )
        .await
        .unwrap_err();
        assert!(format!("{err:#}").contains("checksum"));
        assert!(!dest.join("ludusavi").exists());
        assert!(!dest.join(".download").exists());

        let program = install_from_api(
            InstallTarget {
                api_url: &server.url("/good"),
                suffix: "-linux.tar.gz",
                bin_name: "ludusavi",
                dest: &dest,
                state_path: &state,
                verify_host: false,
            },
            &cancel,
        )
        .await
        .unwrap();
        assert_eq!(program, dest.join("ludusavi"));
        assert_eq!(
            std::fs::read(&program).unwrap(),
            b"#!/bin/sh\necho ludusavi 0.31.0\n"
        );
        assert!(is_program(&program));
        assert!(!dest.join(".download").exists());
    }

    #[tokio::test]
    async fn installs_from_zip_and_ignores_unrelated_entries() {
        let archive = zip_bytes(&[
            ("README.txt", b"readme"),
            ("../../evil.exe", b"nope"),
            ("ludusavi.exe", b"MZ ludusavi"),
        ]);
        let good_sha = hex::encode(Sha256::digest(&archive));
        let server = {
            let archive = archive.clone();
            TestServer::start(move |req| {
                let host = req.header("host").unwrap_or("127.0.0.1");
                match req.path.as_str() {
                    "/latest" => {
                        let body = serde_json::json!({
                            "tag_name": "v0.31.0",
                            "assets": [
                                {
                                    "name": "ludusavi-v0.31.0-win64.zip",
                                    "browser_download_url": format!("http://{host}/ludusavi-v0.31.0-win64.zip"),
                                    "digest": format!("sha256:{good_sha}"),
                                }
                            ]
                        });
                        Resp::json(body)
                    }
                    "/ludusavi-v0.31.0-win64.zip" => Resp {
                        status: 200,
                        body: archive.clone(),
                        ..Default::default()
                    },
                    _ => Resp::status(404),
                }
            })
        };

        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let dest = dir.path().join("ludusavi");
        let cancel = CancellationToken::new();

        let program = install_from_api(
            InstallTarget {
                api_url: &server.url("/latest"),
                suffix: "-win64.zip",
                bin_name: "ludusavi.exe",
                dest: &dest,
                state_path: &state,
                verify_host: false,
            },
            &cancel,
        )
        .await
        .unwrap();
        assert_eq!(program, dest.join("ludusavi.exe"));
        assert_eq!(std::fs::read(&program).unwrap(), b"MZ ludusavi");
        assert!(!dir.path().join("evil.exe").exists());
        let left: Vec<_> = std::fs::read_dir(&dest)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["ludusavi.exe"]);
    }

    #[tokio::test]
    async fn rejects_untrusted_download_url_when_verifying_host() {
        let server = TestServer::start(|_| {
            let body = serde_json::json!({
                "tag_name": "v0.31.0",
                "assets": [
                    {
                        "name": "ludusavi-v0.31.0-linux.tar.gz",
                        "browser_download_url": "https://evil.example/ludusavi-v0.31.0-linux.tar.gz",
                    }
                ]
            });
            Resp::json(body)
        });
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        let dest = dir.path().join("ludusavi");
        let cancel = CancellationToken::new();

        let err = install_from_api(
            InstallTarget {
                api_url: &server.url("/latest"),
                suffix: "-linux.tar.gz",
                bin_name: "ludusavi",
                dest: &dest,
                state_path: &state,
                verify_host: true,
            },
            &cancel,
        )
        .await
        .unwrap_err();
        assert!(format!("{err:#}").contains("unexpected address"));
    }
}

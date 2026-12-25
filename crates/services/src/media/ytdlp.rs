//! Managed `yt-dlp` binary downloader verified against `SHA2-256SUMS`.
//! Stream resolution and caching live in [`irori_media_hls::ytdlp`].

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::install::ignore_progress;
use irori_core::process::CancellationToken;
use irori_media_hls::ytdlp::{managed_dir, program_name};
use irori_runtime::download::{self, DigestKind};

/// Official yt-dlp latest GitHub release download base (stable asset names +
/// `SHA2-256SUMS`, no GitHub API call needed).
pub const RELEASE_BASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";

/// Official `yt-dlp` standalone release asset name for `(os, arch)`.
fn asset_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Some("yt-dlp_linux"),
        ("linux", "aarch64") => Some("yt-dlp_linux_aarch64"),
        ("macos", _) => Some("yt-dlp_macos"),
        ("windows", "x86_64") => Some("yt-dlp.exe"),
        ("windows", "aarch64") => Some("yt-dlp_arm64.exe"),
        ("windows", "x86") => Some("yt-dlp_x86.exe"),
        _ => None,
    }
}

/// Download `asset` from `base`, verify it against `SHA2-256SUMS`, and save it
/// atomically as `dest/<yt-dlp>`. Leaves nothing behind on error or mismatch.
async fn install_from(
    base: &str,
    asset: &str,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    let base = base.trim_end_matches('/');
    let sums = download::get_text(&format!("{base}/SHA2-256SUMS"))
        .await
        .context("Couldn't read yt-dlp checksums")?;
    let Some(expected) = download::parse_checksum(&sums, asset, DigestKind::Sha256) else {
        bail!("yt-dlp checksums don't list {asset}");
    };

    let stage_dir = dest.join(".download");
    let staged = stage_dir.join(asset);
    let got = download::download_hashed(
        &format!("{base}/{asset}"),
        &staged,
        &ignore_progress(),
        cancel,
        DigestKind::Sha256,
    )
    .await
    .context("Couldn't download yt-dlp")?;

    let program = dest.join(program_name());
    let result = if download::checksum_matches(&expected, &got.digest) {
        let (staged, program) = (staged.clone(), program.clone());
        irori_core::task::spawn_blocking(move || finalize_binary(&staged, &program)).await?
    } else {
        Err(anyhow::anyhow!(
            "Downloaded yt-dlp didn't match its SHA-256 checksum, so it wasn't kept"
        ))
    };

    let _ = irori_core::fs_guard::remove_dir_all_async(&stage_dir).await;
    result.map(|()| program)
}

fn finalize_binary(staged: &Path, program: &Path) -> Result<()> {
    if let Some(dir) = program.parent() {
        std::fs::create_dir_all(dir)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(staged, std::fs::Permissions::from_mode(0o755))
            .context("Couldn't mark yt-dlp as executable")?;
    }
    std::fs::rename(staged, program).context("Couldn't save yt-dlp")?;
    Ok(())
}

/// Download and verify the official `yt-dlp` binary for this system into
/// `managed_dir()`.
pub(crate) async fn install_managed(cancel: &CancellationToken) -> Result<PathBuf> {
    let asset = asset_name(std::env::consts::OS, std::env::consts::ARCH)
        .context("No standalone yt-dlp release is available for this platform")?;
    install_from(RELEASE_BASE, asset, &managed_dir(), cancel).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_depot::test_server::{Resp, TestServer};
    use sha2::{Digest as _, Sha256};

    fn is_program(path: &Path) -> bool {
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

    #[test]
    fn maps_platform_assets() {
        assert_eq!(asset_name("linux", "x86_64"), Some("yt-dlp_linux"));
        assert_eq!(asset_name("linux", "aarch64"), Some("yt-dlp_linux_aarch64"));
        assert_eq!(asset_name("macos", "aarch64"), Some("yt-dlp_macos"));
        assert_eq!(asset_name("windows", "x86_64"), Some("yt-dlp.exe"));
        assert_eq!(asset_name("freebsd", "x86_64"), None);
    }

    #[tokio::test]
    async fn installs_verified_binary_and_rejects_bad_checksum() {
        let payload = b"#!/bin/sh\necho ok\n".to_vec();
        let good_sum = hex::encode(Sha256::digest(&payload));
        let good_sums = format!("{good_sum}  yt-dlp_linux\n");
        let bad_sums = format!("{}  yt-dlp_linux\n", "0".repeat(64));

        let bin_ok = payload.clone();
        let good_bytes = good_sums.into_bytes();
        let srv_ok = TestServer::start(move |req| match req.path.as_str() {
            "/SHA2-256SUMS" => Resp {
                status: 200,
                body: good_bytes.clone(),
                ..Default::default()
            },
            "/yt-dlp_linux" => Resp {
                status: 200,
                body: bin_ok.clone(),
                ..Default::default()
            },
            _ => Resp::status(404),
        });
        let tmp = tempfile::tempdir().unwrap();
        let installed = install_from(
            &srv_ok.base(),
            "yt-dlp_linux",
            tmp.path(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(is_program(&installed));
        assert_eq!(std::fs::read(&installed).unwrap(), payload);
        assert!(!tmp.path().join(".download").exists());

        let bad_bytes = bad_sums.into_bytes();
        let srv_bad = TestServer::start(move |req| match req.path.as_str() {
            "/SHA2-256SUMS" => Resp {
                status: 200,
                body: bad_bytes.clone(),
                ..Default::default()
            },
            "/yt-dlp_linux" => Resp {
                status: 200,
                body: payload.clone(),
                ..Default::default()
            },
            _ => Resp::status(404),
        });
        let tmp_bad = tempfile::tempdir().unwrap();
        let err = install_from(
            &srv_bad.base(),
            "yt-dlp_linux",
            tmp_bad.path(),
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("checksum"));
        assert!(!tmp_bad.path().join(program_name()).exists());
    }
}

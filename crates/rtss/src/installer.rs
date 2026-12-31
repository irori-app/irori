//! Explicit 1-click installer for the standard external Windows RTSS package.
//!
//! Only available when no external RTSS installation or running `RTSS.exe`
//! exists (`RtssState::NotInstalled`). Downloads the official `Guru3D.RTSS`
//! release listed in `microsoft/winget-pkgs`, verifies its mandatory SHA-256
//! checksum fail-closed, extracts `RTSSSetup*.exe` to a temporary cache folder,
//! runs `RTSSSetup*.exe /S` elevated into Windows' standard Program Files
//! directory, and starts `RTSS.exe` once on completion.
//!
//! Never creates a private Irori copy inside `<data>`, never writes `RTSS.cfg`
//! or `Profiles/*`, and never runs background update checks.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::detect::{detect_external_rtss_dir, load_local_state};
use crate::manifest::{
    RtssReleaseAsset, WINGET_RTSS_CONTENTS_API, installer_manifest_url,
    latest_version_from_contents_json, parse_installer_manifest,
};
use crate::shared_memory::{
    RtssAccessState, open_rtss_ui_executable, probe_rtss_process_elevated,
    probe_rtss_shared_memory, run_elevated_rtss_setup,
};
use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_core::install::{InstallProgress, ProgressSink};
use irori_core::paths::Paths;
use irori_core_io::archive_guard::relative_entry_path;
use irori_core_io::fs_guard;
use irori_core_io::github_releases::{
    CheckKind, GuardedFetch, fetch_guarded_json_with, state_file,
};
use irori_depot::archive::{ArchiveFormat, ExtractOutcome, extract_single_entry};
use irori_depot::asset_download::{self, DigestKind};

/// Maximum unpacked NSIS setup executable size (128 MiB; official RTSS ~25 MiB).
const MAX_SETUP_BYTES: u64 = 128 * 1024 * 1024;

/// Serializes concurrent explicit RTSS installation attempts.
static INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Fine-grained installation stage surfaced to Desktop and Big Screen UIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RtssInstallStage {
    #[default]
    Idle,
    CheckingRelease,
    Downloading,
    Verifying,
    Extracting,
    InstallingRtss,
    StartingRtss,
}

fn ensure_not_already_installed(
    detected_external: bool,
    shared_memory: RtssAccessState,
    proc_elevated: Option<bool>,
) -> Result<()> {
    if detected_external || shared_memory != RtssAccessState::NotRunning || proc_elevated.is_some()
    {
        bail!("External RTSS is already installed on this system");
    }
    Ok(())
}

async fn fetch_latest_release() -> Result<RtssReleaseAsset> {
    let fetched = fetch_guarded_json_with(
        WINGET_RTSS_CONTENTS_API,
        None,
        "winget-rtss-versions",
        false,
        CheckKind::Manual,
        &state_file(),
        None,
        true,
    )
    .await
    .context("Could not check the latest RTSS version from WinGet")?;

    let body = match fetched {
        GuardedFetch::Updated(body) => body,
        GuardedFetch::Unchanged => {
            // Re-fetch uncached once when a prior ETag entry matched without
            // cached version state.
            asset_download::get_text(WINGET_RTSS_CONTENTS_API)
                .await
                .context("Could not read the RTSS version listing from WinGet")?
        }
        GuardedFetch::NotFound => bail!("RTSS package manifest was not found in WinGet"),
    };

    let version = latest_version_from_contents_json(&body)?;
    let yaml_url = installer_manifest_url(&version)?;
    let yaml = asset_download::get_text(&yaml_url)
        .await
        .with_context(|| format!("Could not fetch RTSS {version} installer manifest"))?;
    parse_installer_manifest(&yaml, true)
}

/// Download, SHA-256 verify, extract, install into Windows' standard Program
/// Files location via UAC, and start `RTSS.exe` once on completion.
///
/// Refuses immediately if an external RTSS installation or running `RTSS.exe`
/// already exists.
pub async fn install_external_rtss(
    cancel: &CancellationToken,
    progress: &ProgressSink,
    on_stage: &(dyn Fn(RtssInstallStage) + Send + Sync),
) -> Result<String> {
    let _guard = INSTALL_LOCK.lock().await;
    if cancel.is_cancelled() {
        return Err(asset_download::Cancelled.into());
    }

    let local = load_local_state();
    ensure_not_already_installed(
        detect_external_rtss_dir(&local.system_path).is_some(),
        probe_rtss_shared_memory(),
        probe_rtss_process_elevated(),
    )?;

    on_stage(RtssInstallStage::CheckingRelease);
    progress(InstallProgress {
        percent: Some(5.0),
        ..Default::default()
    });

    let asset = fetch_latest_release().await?;
    let staging = Paths::get().cache.join("rtss-setup");
    let version =
        download_verify_and_run(&asset, &staging, cancel, progress, on_stage, true).await?;

    on_stage(RtssInstallStage::StartingRtss);
    progress(InstallProgress {
        percent: Some(95.0),
        ..Default::default()
    });

    let custom_path = local.system_path;
    let launched = irori_core::task::spawn_blocking(move || -> Result<()> {
        let dir = detect_external_rtss_dir(&custom_path)
            .context("RTSS installer finished, but no external RTSS installation was detected")?;
        open_rtss_ui_executable(&dir)?;
        let deadline = Instant::now() + Duration::from_millis(2500);
        while Instant::now() < deadline {
            if probe_rtss_shared_memory() != RtssAccessState::NotRunning
                || probe_rtss_process_elevated().is_some()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        Ok(())
    })
    .await
    .context("RTSS launch task failed")?;
    if let Err(err) = launched {
        tracing::warn!("post-install RTSS launch: {err:#}");
    }

    progress(InstallProgress {
        percent: Some(100.0),
        ..Default::default()
    });
    on_stage(RtssInstallStage::Idle);
    Ok(version)
}

async fn download_verify_and_run(
    asset: &RtssReleaseAsset,
    staging: &Path,
    cancel: &CancellationToken,
    progress: &ProgressSink,
    on_stage: &(dyn Fn(RtssInstallStage) + Send + Sync),
    run_installer: bool,
) -> Result<String> {
    let archive_path = staging.join(format!("rtss-{}.zip", asset.version));

    on_stage(RtssInstallStage::Downloading);
    progress(InstallProgress {
        percent: Some(10.0),
        ..Default::default()
    });

    let dl_sink: ProgressSink = {
        let outer = progress.clone();
        Arc::new(move |mut p| {
            let mapped = p
                .percent
                .map(|pct| 10.0 + (pct.clamp(0.0, 100.0) * 0.60))
                .unwrap_or(10.0);
            p.percent = Some(mapped);
            outer(p);
        })
    };

    let dl_result = asset_download::download_hashed(
        &asset.installer_url,
        &archive_path,
        &dl_sink,
        cancel,
        DigestKind::Sha256,
    )
    .await
    .with_context(|| format!("Could not download RTSS {}", asset.version));

    let result = match dl_result {
        Ok(got) => {
            on_stage(RtssInstallStage::Verifying);
            progress(InstallProgress {
                percent: Some(72.0),
                ..Default::default()
            });
            if !asset_download::checksum_matches(&asset.sha256, &got.digest) {
                Err(anyhow::anyhow!(
                    "Downloaded RTSS archive failed SHA-256 verification and was discarded"
                ))
            } else {
                on_stage(RtssInstallStage::Extracting);
                progress(InstallProgress {
                    percent: Some(78.0),
                    ..Default::default()
                });
                let setup_path = staging.join("RTSSSetup.exe");
                let archive_clone = archive_path.clone();
                let setup_clone = setup_path.clone();
                let preferred = asset.nested_installer_file.clone();
                let cancel_extract = cancel.clone();
                irori_core::task::spawn_blocking(move || {
                    extract_nsis_setup(
                        &archive_clone,
                        &setup_clone,
                        preferred.as_deref(),
                        &cancel_extract,
                    )
                })
                .await
                .context("RTSS archive extraction task failed")??;

                if run_installer {
                    on_stage(RtssInstallStage::InstallingRtss);
                    progress(InstallProgress {
                        percent: Some(85.0),
                        ..Default::default()
                    });
                    let setup_for_run = setup_path.clone();
                    let cancel_run = cancel.clone();
                    irori_core::task::spawn_blocking(move || {
                        run_elevated_rtss_setup(&setup_for_run, &cancel_run)
                    })
                    .await
                    .context("RTSS setup task failed")??;
                }
                Ok(asset.version.clone())
            }
        }
        Err(err) => Err(err),
    };

    if let Err(e) = fs_guard::remove_dir_all_async(staging).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("cleaning RTSS staging dir {}: {e}", staging.display());
    }
    result
}

fn extract_nsis_setup(
    archive: &Path,
    dest_exe: &Path,
    preferred_name: Option<&str>,
    cancel: &CancellationToken,
) -> Result<()> {
    let pref_base = preferred_name.map(|pref| {
        Path::new(pref)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(pref)
            .to_ascii_lowercase()
    });
    let outcome = extract_single_entry(
        archive,
        ArchiveFormat::Zip,
        dest_exe,
        MAX_SETUP_BYTES,
        false,
        cancel,
        |entry_name| {
            let Some(rel) = relative_entry_path(Path::new(entry_name)) else {
                return false;
            };
            let Some(name) = rel.file_name().and_then(|n| n.to_str()) else {
                return false;
            };
            let lower = name.to_ascii_lowercase();
            if let Some(ref pref) = pref_base {
                lower == *pref
            } else {
                lower.starts_with("rtsssetup") && lower.ends_with(".exe")
            }
        },
    )
    .context("Downloaded RTSS zip contains no valid RTSSSetup executable")?;
    if outcome == ExtractOutcome::Cancelled {
        bail!("RTSS installation cancelled");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;
    use irori_core::install::ignore_progress;
    use irori_test_server::{Resp, TestServer};
    use sha2::{Digest as _, Sha256};

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, bytes) in entries {
                zip.start_file(*name, opts).expect("start file");
                zip.write_all(bytes).expect("write bytes");
            }
            zip.finish().expect("finish zip");
        }
        out.into_inner()
    }

    #[test]
    fn refuses_install_when_external_or_running_rtss_exists() {
        assert!(ensure_not_already_installed(false, RtssAccessState::NotRunning, None).is_ok());
        assert!(ensure_not_already_installed(true, RtssAccessState::NotRunning, None).is_err());
        assert!(ensure_not_already_installed(false, RtssAccessState::Connected, None).is_err());
        assert!(
            ensure_not_already_installed(false, RtssAccessState::ElevationBlocked, None).is_err()
        );
        assert!(
            ensure_not_already_installed(false, RtssAccessState::NotRunning, Some(false)).is_err()
        );
    }

    #[tokio::test]
    async fn verifies_sha256_fail_closed_and_extracts_setup_cleanly() {
        let archive = make_zip(&[
            ("../../evil.exe", b"nope"),
            ("RTSSSetup737Build28314.exe", b"MZ-rtss-nsis"),
        ]);
        let good_sha = hex::encode(Sha256::digest(&archive));
        let bad_sha = "0".repeat(64);
        let archive_clone = archive.clone();

        let server = TestServer::start(move |req| match req.path.as_str() {
            "/rtss.zip" => Resp {
                status: 200,
                body: archive_clone.clone(),
                ..Default::default()
            },
            _ => Resp::status(404),
        });

        let tmp = tempfile::tempdir().expect("tempdir");
        let staging = tmp.path().join("rtss-setup");
        let cancel = CancellationToken::new();

        let bad_asset = RtssReleaseAsset {
            version: "7.3.7".into(),
            installer_url: server.url("/rtss.zip"),
            sha256: bad_sha,
            nested_installer_file: Some("RTSSSetup737Build28314.exe".into()),
        };
        let err = download_verify_and_run(
            &bad_asset,
            &staging,
            &cancel,
            &ignore_progress(),
            &|_| {},
            false,
        )
        .await
        .expect_err("bad sha must fail closed");
        assert!(format!("{err:#}").contains("SHA-256"));
        assert!(!staging.exists());

        let good_asset = RtssReleaseAsset {
            version: "7.3.7".into(),
            installer_url: server.url("/rtss.zip"),
            sha256: good_sha,
            nested_installer_file: Some("RTSSSetup737Build28314.exe".into()),
        };
        let ver = download_verify_and_run(
            &good_asset,
            &staging,
            &cancel,
            &ignore_progress(),
            &|_| {},
            false,
        )
        .await
        .expect("extract");
        assert_eq!(ver, "7.3.7");
        assert!(!tmp.path().join("evil.exe").exists());
        assert!(!staging.exists());
    }
}

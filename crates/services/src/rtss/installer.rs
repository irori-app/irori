//! One-click managed RTSS installer, SHA-256 verifier, system detector,
//! automatic idle updater, and clean uninstaller.

use std::io::{BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use irori_core::archive_guard::relative_entry_path;
use irori_core::github_releases::{CheckKind, GuardedFetch, fetch_guarded_json_with};
use irori_core::hud::{RtssLocalState, is_newer_version};
use irori_core::install::{InstallProgress, ProgressSink};
use irori_core::process::CancellationToken;
use irori_core::{AppSettings, Paths, RtssSettings, RtssSource, fs_guard, json_store};
use irori_runtime::download::{self, DigestKind};
use irori_runtime::hud::rtss_cfg::{render_exclusion_profile, render_rtss_cfg};
use irori_runtime::hud::rtss_manifest::{
    RtssReleaseAsset, WINGET_RTSS_CONTENTS_API, installer_manifest_url,
    latest_version_from_contents_json, parse_installer_manifest,
};

use super::installer_win::{promote_staged_install, run_nsis_and_prerequisites};

/// Maximum unpacked NSIS setup executable size (~128 MiB; official RTSS ~25 MiB).
const MAX_SETUP_BYTES: u64 = 128 * 1024 * 1024;

/// Automatic background update check cadence (24 hours).
pub const AUTO_UPDATE_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// Serializes concurrent RTSS install/update/uninstall operations.
static INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Fine-grained installation stage surfaced to Desktop and Big Picture UIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum RtssInstallStage {
    #[default]
    Idle = 0,
    CheckingRelease = 1,
    Downloading = 2,
    Verifying = 3,
    Extracting = 4,
    InstallingRtss = 5,
    InstallingRuntime = 6,
    InstallingDirectX = 7,
    Configuring = 8,
}

static INSTALL_STAGE: AtomicU8 = AtomicU8::new(0);

/// Current managed RTSS installation stage.
pub fn current_install_stage() -> RtssInstallStage {
    match INSTALL_STAGE.load(Ordering::Relaxed) {
        1 => RtssInstallStage::CheckingRelease,
        2 => RtssInstallStage::Downloading,
        3 => RtssInstallStage::Verifying,
        4 => RtssInstallStage::Extracting,
        5 => RtssInstallStage::InstallingRtss,
        6 => RtssInstallStage::InstallingRuntime,
        7 => RtssInstallStage::InstallingDirectX,
        8 => RtssInstallStage::Configuring,
        _ => RtssInstallStage::Idle,
    }
}

pub(super) fn set_install_stage(stage: RtssInstallStage) {
    INSTALL_STAGE.store(stage as u8, Ordering::Relaxed);
}

struct StageResetGuard;
impl Drop for StageResetGuard {
    fn drop(&mut self) {
        set_install_stage(RtssInstallStage::Idle);
    }
}

/// Read machine-local RTSS installation state (`<data>/state/rtss-install.json`).
pub fn load_local_state() -> RtssLocalState {
    json_store::read_or_default(&Paths::get().rtss_install_state_file())
}

/// Persist machine-local RTSS installation state.
pub fn save_local_state(state: &RtssLocalState) -> Result<()> {
    json_store::write(&Paths::get().rtss_install_state_file(), state)
}

/// Directory holding Irori's managed portable RTSS installation.
pub fn managed_dir() -> PathBuf {
    Paths::get().rtss_dir()
}

/// Executable path inside a given RTSS directory.
pub fn rtss_exe_in(dir: &Path) -> PathBuf {
    dir.join("RTSS.exe")
}

/// Check whether `dir` contains a valid RTSS installation (`RTSS.exe`).
pub fn is_valid_rtss_dir(dir: &Path) -> bool {
    rtss_exe_in(dir).is_file()
}

/// Detect an existing system RTSS installation directory on Windows.
pub fn detect_system_rtss_dir(custom_path: &str) -> Option<PathBuf> {
    let custom = custom_path.trim();
    if !custom.is_empty() {
        let p = PathBuf::from(custom);
        if is_valid_rtss_dir(&p) {
            return Some(p);
        }
        if p.is_file()
            && p.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("RTSS.exe"))
            && let Some(parent) = p.parent()
        {
            return Some(parent.to_path_buf());
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(dir) = read_rtss_registry_dir()
            && is_valid_rtss_dir(&dir)
        {
            return Some(dir);
        }
        for env_key in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(base) = std::env::var_os(env_key) {
                let candidate = PathBuf::from(base).join("RivaTuner Statistics Server");
                if is_valid_rtss_dir(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }

    None
}

#[cfg(target_os = "windows")]
fn read_rtss_registry_dir() -> Option<PathBuf> {
    use windows_registry::LOCAL_MACHINE;
    for subkey in [
        r"SOFTWARE\WOW6432Node\Unwinder\RTSS",
        r"SOFTWARE\Unwinder\RTSS",
    ] {
        if let Ok(key) = LOCAL_MACHINE.open(subkey)
            && let Ok(raw) = key.get_string("InstallPath")
        {
            let p = PathBuf::from(raw.trim());
            if p.is_file() {
                if let Some(parent) = p.parent() {
                    return Some(parent.to_path_buf());
                }
            } else if p.is_dir() {
                return Some(p);
            }
        }
    }
    None
}

/// Resolve the active RTSS directory according to user preferences.
pub fn resolve_active_rtss_dir(
    rtss: &RtssSettings,
    local: &RtssLocalState,
) -> Option<(PathBuf, bool)> {
    match rtss.source {
        RtssSource::Managed => {
            let dir = managed_dir();
            if is_valid_rtss_dir(&dir) {
                Some((dir, true))
            } else {
                None
            }
        }
        RtssSource::System => detect_system_rtss_dir(&local.system_path).map(|d| (d, false)),
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Check the official `microsoft/winget-pkgs` manifest for the latest RTSS
/// release metadata (respecting Irori's shared GitHub ETag & rate-limit guard).
pub async fn fetch_latest_release(kind: CheckKind) -> Result<Option<RtssReleaseAsset>> {
    let state_path = irori_core::github_releases::state_file();
    let fetched = fetch_guarded_json_with(
        WINGET_RTSS_CONTENTS_API,
        None,
        "winget-rtss-versions",
        false,
        kind,
        &state_path,
        None,
        true,
    )
    .await
    .context("Could not check the latest RTSS version from WinGet")?;

    let mut local = load_local_state();
    local.last_update_check_unix = now_unix_secs();

    let version = match fetched {
        GuardedFetch::Updated(body) => {
            let v = latest_version_from_contents_json(&body)?;
            local.last_known_latest_version = v.clone();
            let _ = save_local_state(&local);
            v
        }
        GuardedFetch::Unchanged => {
            let _ = save_local_state(&local);
            if local.last_known_latest_version.is_empty() {
                return Ok(None);
            }
            local.last_known_latest_version.clone()
        }
        GuardedFetch::NotFound => bail!("RTSS package manifest was not found in WinGet"),
    };

    let yaml_url = installer_manifest_url(&version)?;
    let yaml = download::get_text(&yaml_url)
        .await
        .with_context(|| format!("Could not fetch RTSS {version} installer manifest"))?;
    let asset = parse_installer_manifest(&yaml, true)?;
    Ok(Some(asset))
}

/// Whether an automatic daily check is due for managed RTSS.
pub fn is_auto_update_check_due(local: &RtssLocalState) -> bool {
    if local.installed_version.is_empty() {
        return false;
    }
    let now = now_unix_secs();
    now.saturating_sub(local.last_update_check_unix) >= AUTO_UPDATE_INTERVAL_SECS
}

/// Return `true` when `local.last_known_latest_version` is newer than
/// `local.installed_version`.
pub fn has_pending_update(local: &RtssLocalState) -> bool {
    !local.installed_version.is_empty()
        && !local.last_known_latest_version.is_empty()
        && is_newer_version(&local.installed_version, &local.last_known_latest_version)
}

/// Download, SHA-256 verify, extract, and silently install RTSS into
/// `<data>/tools/rtss/` without triggering UAC (`RunAsInvoker`).
pub async fn install_managed_rtss(
    cancel: &CancellationToken,
    progress: &ProgressSink,
) -> Result<String> {
    let _guard = INSTALL_LOCK.lock().await;
    let _stage_guard = StageResetGuard;
    if cancel.is_cancelled() {
        return Err(download::Cancelled.into());
    }
    set_install_stage(RtssInstallStage::CheckingRelease);
    progress(InstallProgress {
        percent: Some(5.0),
        ..Default::default()
    });

    let asset = fetch_latest_release(CheckKind::Manual)
        .await?
        .context("Could not resolve RTSS release metadata")?;

    let dest = managed_dir();
    let version = download_and_extract_setup(&asset, &dest, cancel, progress, true).await?;

    let mut local = load_local_state();
    local.installed_version = version.clone();
    local.last_known_latest_version = version.clone();
    local.last_update_check_unix = now_unix_secs();
    save_local_state(&local)?;

    progress(InstallProgress {
        percent: Some(100.0),
        ..Default::default()
    });
    Ok(version)
}

/// Download the zip for `asset`, verify its SHA-256 digest (fail-closed),
/// extract the nested NSIS setup executable, install into a clean staging
/// folder, handle missing prerequisites silently, promote atomically into
/// `dest`, and write Irori's baseline configs (`RTSS.cfg` and exclusions).
async fn download_and_extract_setup(
    asset: &RtssReleaseAsset,
    dest: &Path,
    cancel: &CancellationToken,
    progress: &ProgressSink,
    run_installer: bool,
) -> Result<String> {
    let staging = dest.join(".download");
    let install_stage = staging.join("stage");
    let archive_path = staging.join(format!("rtss-{}.zip", asset.version));

    set_install_stage(RtssInstallStage::Downloading);
    progress(InstallProgress {
        percent: Some(10.0),
        ..Default::default()
    });

    // Map download_hashed 0..100% monotonically into 10..70%.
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

    let dl_result = download::download_hashed(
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
            set_install_stage(RtssInstallStage::Verifying);
            progress(InstallProgress {
                percent: Some(72.0),
                ..Default::default()
            });
            if !download::checksum_matches(&asset.sha256, &got.digest) {
                Err(anyhow::anyhow!(
                    "Downloaded RTSS archive failed SHA-256 verification and was discarded"
                ))
            } else {
                set_install_stage(RtssInstallStage::Extracting);
                progress(InstallProgress {
                    percent: Some(78.0),
                    ..Default::default()
                });
                let setup_path = staging.join("RTSSSetup.exe");
                let archive_clone = archive_path.clone();
                let setup_clone = setup_path.clone();
                let preferred = asset.nested_installer_file.clone();
                irori_core::task::spawn_blocking(move || {
                    extract_nsis_setup(&archive_clone, &setup_clone, preferred.as_deref())
                })
                .await
                .context("RTSS archive extraction task failed")??;

                if run_installer {
                    run_nsis_and_prerequisites(&setup_path, &install_stage, cancel, progress)
                        .await?;
                    set_install_stage(RtssInstallStage::Configuring);
                    progress(InstallProgress {
                        percent: Some(96.0),
                        ..Default::default()
                    });
                    let stage_for_promote = install_stage.clone();
                    let dest_for_promote = dest.to_path_buf();
                    irori_core::task::spawn_blocking(move || -> Result<()> {
                        promote_staged_install(&stage_for_promote, &dest_for_promote)?;
                        write_managed_baseline_configs(&dest_for_promote)
                    })
                    .await
                    .context("RTSS finalization task failed")??;
                }
                Ok(asset.version.clone())
            }
        }
        Err(err) => Err(err),
    };

    if let Err(e) = tokio::fs::remove_dir_all(&staging).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("cleaning RTSS staging dir {}: {e}", staging.display());
    }
    result
}

/// Extract the nested `RTSSSetup*.exe` from the downloaded zip archive while
/// guarding against path traversal and oversized payloads.
fn extract_nsis_setup(archive: &Path, dest_exe: &Path, preferred_name: Option<&str>) -> Result<()> {
    let file =
        std::fs::File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut zip =
        zip::ZipArchive::new(BufReader::new(file)).context("Downloaded RTSS archive is damaged")?;

    let mut chosen: Option<usize> = None;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).context("Reading RTSS zip entry")?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let Some(rel) = entry.enclosed_name().and_then(|p| relative_entry_path(&p)) else {
            continue;
        };
        let Some(name) = rel.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(pref) = preferred_name {
            let pref_base = Path::new(pref)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(pref);
            if name.eq_ignore_ascii_case(pref_base) {
                chosen = Some(i);
                break;
            }
        }
        let lower = name.to_ascii_lowercase();
        if lower.starts_with("rtsssetup") && lower.ends_with(".exe") {
            chosen = Some(i);
        }
    }

    let index = chosen.context("Downloaded RTSS zip contains no RTSSSetup executable")?;
    let mut entry = zip.by_index(index).context("Reading RTSS setup entry")?;
    if let Some(parent) = dest_exe.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let mut out = std::fs::File::create(dest_exe)
        .with_context(|| format!("creating {}", dest_exe.display()))?;
    let mut limited = (&mut entry).take(MAX_SETUP_BYTES + 1);
    let mut buf = vec![0u8; 64 * 1024];
    let mut written = 0u64;
    loop {
        let n = limited.read(&mut buf)?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if written > MAX_SETUP_BYTES {
            bail!("RTSS installer executable exceeds maximum expected size");
        }
        out.write_all(&buf[..n])?;
    }
    if written == 0 {
        bail!("RTSS installer executable in archive is empty");
    }
    out.sync_all()?;
    Ok(())
}

/// Write Irori's baseline `RTSS.cfg` and `irori.exe` / `irori-sign-in.exe`
/// hooking exclusion profiles inside `rtss_dir`.
pub fn write_managed_baseline_configs(rtss_dir: &Path) -> Result<()> {
    let rtss_cfg_path = rtss_dir.join("RTSS.cfg");
    let existing_cfg = std::fs::read_to_string(&rtss_cfg_path).unwrap_or_default();
    let updated_cfg = render_rtss_cfg(&existing_cfg, true);
    json_store::write_bytes(&rtss_cfg_path, updated_cfg.as_bytes())?;

    ensure_exclusion_profiles(rtss_dir)
}

/// Ensure `Profiles/irori.exe.cfg` and `Profiles/irori-sign-in.exe.cfg` disable
/// RTSS hooking so RTSS never draws an overlay on Irori's own GPUI windows.
pub fn ensure_exclusion_profiles(rtss_dir: &Path) -> Result<()> {
    let profiles_dir = rtss_dir.join("Profiles");
    std::fs::create_dir_all(&profiles_dir)
        .with_context(|| format!("creating {}", profiles_dir.display()))?;

    for exe in ["irori.exe.cfg", "irori-sign-in.exe.cfg"] {
        let path = profiles_dir.join(exe);
        let existing = std::fs::read_to_string(&path).unwrap_or_default();
        let body = render_exclusion_profile(&existing);
        if existing != body {
            json_store::write_bytes(&path, body.as_bytes())?;
        }
    }
    Ok(())
}

/// Remove Irori's managed RTSS folder safely via `fs_guard` and clear local state.
pub async fn uninstall_managed_rtss(app: &AppSettings) -> Result<()> {
    let _guard = INSTALL_LOCK.lock().await;
    let dir = managed_dir();
    if dir.exists() {
        fs_guard::ensure_deletable(&dir, app)
            .with_context(|| format!("Refusing to delete unsafe RTSS path {}", dir.display()))?;
        tokio::fs::remove_dir_all(&dir)
            .await
            .with_context(|| format!("Removing managed RTSS directory {}", dir.display()))?;
    }
    let mut local = load_local_state();
    local.installed_version.clear();
    save_local_state(&local)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::install::ignore_progress;
    use irori_depot::test_server::{Resp, TestServer};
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
        let dest = tmp.path().join("rtss");
        let cancel = CancellationToken::new();

        // Bad SHA-256 fails closed and cleans staging.
        let bad_asset = RtssReleaseAsset {
            version: "7.3.7".into(),
            installer_url: server.url("/rtss.zip"),
            sha256: bad_sha,
            nested_installer_file: Some("RTSSSetup737Build28314.exe".into()),
        };
        let err = download_and_extract_setup(&bad_asset, &dest, &cancel, &ignore_progress(), false)
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("SHA-256"));
        assert!(!dest.join(".download").exists());

        // Good SHA-256 succeeds and cleans staging.
        let good_asset = RtssReleaseAsset {
            version: "7.3.7".into(),
            installer_url: server.url("/rtss.zip"),
            sha256: good_sha,
            nested_installer_file: Some("RTSSSetup737Build28314.exe".into()),
        };
        let ver =
            download_and_extract_setup(&good_asset, &dest, &cancel, &ignore_progress(), false)
                .await
                .expect("extract");
        assert_eq!(ver, "7.3.7");
        assert!(!tmp.path().join("evil.exe").exists());
        assert!(!dest.join(".download").exists());
    }

    #[test]
    fn writes_exclusion_profiles_for_irori_binaries() {
        let tmp = tempfile::tempdir().expect("tempdir");
        write_managed_baseline_configs(tmp.path()).expect("baseline");
        let cfg = std::fs::read_to_string(tmp.path().join("RTSS.cfg")).expect("rtss.cfg");
        assert!(cfg.contains("StartMinimized=1"));
        assert!(cfg.contains("ShowOwnStatistics=0"));

        let irori_excl =
            std::fs::read_to_string(tmp.path().join("Profiles/irori.exe.cfg")).expect("irori excl");
        assert!(irori_excl.contains("EnableHooking=0"));
        assert!(tmp.path().join("Profiles/irori-sign-in.exe.cfg").is_file());
    }
}

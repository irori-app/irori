//! Helpers for running Windows installers safely across platforms:
//! - Staging standalone macOS installers located inside TCC-protected user
//!   folders (`~/Downloads`, `~/Desktop`, `~/Documents`) into the game's Wine
//!   prefix so external Wine binaries avoid `EPERM` / `com.apple.quarantine`
//!   blocks without moving or modifying the user's file.
//! - Formatting actionable failure summaries when an installer exits non-zero
//!   without producing an installed executable.

use std::path::Path;

use irori_core::process::ExecResult;

#[cfg(any(target_os = "macos", test))]
use std::path::PathBuf;
#[cfg(any(target_os = "macos", test))]
use std::sync::atomic::{AtomicU64, Ordering};

/// Maximum standalone installer size (512 MiB) copied into the prefix's temp
/// folder on macOS to sidestep TCC restrictions on `~/Downloads`, `~/Desktop`,
/// and `~/Documents`. Larger or multi-part installers run in place.
#[cfg(any(target_os = "macos", test))]
const MAX_STAGE_BYTES: u64 = 512 * 1024 * 1024;

#[cfg(any(target_os = "macos", test))]
static STAGE_COUNTER: AtomicU64 = AtomicU64::new(1);

/// macOS TCC-protected top-level user directories.
const MACOS_TCC_DIRS: &[&str] = &["Downloads", "Desktop", "Documents"];

/// Whether `path` lies inside one of macOS's TCC-protected user folders
/// (`<home>/Downloads`, `<home>/Desktop`, `<home>/Documents`).
fn is_inside_macos_tcc_dir(path: &Path, home: &Path) -> bool {
    MACOS_TCC_DIRS
        .iter()
        .any(|folder| path.starts_with(home.join(folder)))
}

/// Best-effort check for whether `path` looks like a macOS TCC-protected user
/// folder path, used when formatting error hints.
fn looks_like_macos_tcc_path(path: &Path) -> bool {
    if let Some(home) = dirs::home_dir()
        && is_inside_macos_tcc_dir(path, &home)
    {
        return true;
    }
    let comps: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    comps.windows(3).any(|w| {
        w[0].eq_ignore_ascii_case("Users")
            && MACOS_TCC_DIRS
                .iter()
                .any(|dir| w[2].eq_ignore_ascii_case(dir))
    })
}

/// A standalone installer temporarily copied into `<prefix>/drive_c/windows/temp`
/// on macOS. Dropping this guard removes the temporary folder cleanly.
#[cfg(any(target_os = "macos", test))]
pub(crate) struct StagedInstaller {
    dir: PathBuf,
    file: PathBuf,
}

#[cfg(any(target_os = "macos", test))]
impl StagedInstaller {
    pub(crate) fn path(&self) -> &Path {
        &self.file
    }
}

#[cfg(any(target_os = "macos", test))]
impl Drop for StagedInstaller {
    fn drop(&mut self) {
        if let Err(err) = std::fs::remove_dir_all(&self.dir)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("cleaning up staged installer {}: {err}", self.dir.display());
        }
    }
}

/// Whether `installer` should be staged into the Wine prefix on macOS before
/// invoking an external Wine binary.
///
/// Only standalone `.exe`/`.msi` files inside `~/Downloads`, `~/Desktop`, or
/// `~/Documents` up to [`MAX_STAGE_BYTES`] with no sibling multi-part archive
/// files (`.bin`, `.cab`, `.mst`, `.part`, `.001`) are staged.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn should_stage_macos_installer(installer: &Path, home: &Path, file_size: u64) -> bool {
    if file_size == 0 || file_size > MAX_STAGE_BYTES {
        return false;
    }
    let Some(ext) = installer.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if !matches!(ext.to_ascii_lowercase().as_str(), "exe" | "msi") {
        return false;
    }
    if !is_inside_macos_tcc_dir(installer, home) {
        return false;
    }
    !has_companion_installer_files(installer)
}

/// Detect sibling multi-part installer files in `installer`'s directory that
/// would break if only the main `.exe`/`.msi` were copied (Inno Setup
/// `<stem>-1.bin`, FitGirl `fg-*.bin`, external `.cab`/`.mst`, split `.001`).
#[cfg(any(target_os = "macos", test))]
fn has_companion_installer_files(installer: &Path) -> bool {
    let Some(parent) = installer.parent() else {
        return false;
    };
    let stem = installer
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let self_name = installer
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let Ok(entries) = std::fs::read_dir(parent) else {
        // If macOS TCC prevents enumerating `~/Downloads` even though the user
        // picked this file via `NSOpenPanel`, staging the single file is
        // precisely what rescues it.
        return false;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name == self_name {
            continue;
        }
        let ext = Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        if matches!(ext, "cab" | "mst") {
            return true;
        }
        if matches!(ext, "bin" | "part" | "001") {
            let same_stem = !stem.is_empty() && name.starts_with(&stem);
            let generic_repack =
                name.starts_with("fg-") || name.starts_with("data") || name.starts_with("setup");
            if same_stem || generic_repack {
                return true;
            }
        }
    }
    false
}

/// Copy `installer` into `<staging_root>/irori-installer-<pid>-<n>/`.
///
/// Staging inside Irori's cache directory keeps the copy outside macOS
/// TCC-protected folders (`Downloads`/`Desktop`/`Documents`), leaves
/// uninitialized Wine prefixes untouched before `wineboot --init`, stays
/// invisible to post-install prefix scanners, and strips `com.apple.quarantine`
/// extended attributes on the copy.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn stage_installer_in_dir(
    installer: &Path,
    staging_root: &Path,
) -> anyhow::Result<StagedInstaller> {
    use anyhow::Context as _;

    let file_name = installer
        .file_name()
        .context("installer path has no file name")?;
    let nonce = STAGE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = staging_root.join(format!("irori-installer-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("creating staging folder {}", dir.display()))?;
    let file = dir.join(file_name);
    if let Err(err) = std::fs::copy(installer, &file) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(err).with_context(|| format!("staging installer {}", installer.display()));
    }
    Ok(StagedInstaller { dir, file })
}

/// Extract a concise, user-facing failure reason from a non-zero installer
/// [`ExecResult`], or `None` when the installer exited cleanly or was aborted.
///
/// Filters out noisy Wine `:fixme:` trace lines so the real error surfaces, and
/// appends a macOS Files & Folders hint when permission denial or a TCC folder
/// (`Downloads`, `Desktop`, `Documents`) is involved.
pub fn format_installer_failure(
    res: &ExecResult,
    installer: &Path,
    is_macos: bool,
) -> Option<String> {
    if res.success() || res.aborted {
        return None;
    }
    let mut reason = match res.code {
        Some(code) => format!("installer exited with code {code}"),
        None => "installer closed unexpectedly".to_string(),
    };
    let detail = res
        .stderr
        .lines()
        .rev()
        .chain(res.stdout.lines().rev())
        .map(str::trim)
        .find(|line| !line.is_empty() && !is_wine_noise(line));
    if let Some(detail) = detail {
        reason.push_str(&format!(" ({detail})"));
    }
    if is_macos {
        let lower_out = format!("{}\n{}", res.stderr, res.stdout).to_ascii_lowercase();
        let perm_error = lower_out.contains("operation not permitted")
            || lower_out.contains("permission denied")
            || lower_out.contains("access denied")
            || lower_out.contains("eperm");
        if perm_error || looks_like_macos_tcc_path(installer) {
            reason.push_str(
                ". On macOS, check System Settings → Privacy & Security → Files and Folders → Irori or move the installer out of Downloads.",
            );
        }
    }
    Some(reason)
}

fn is_wine_noise(line: &str) -> bool {
    line.contains(":fixme:")
        || line.starts_with("wineserver:")
        || line.starts_with("esync:")
        || line.starts_with("fsync:")
        || line.starts_with("msync:")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_bytes(path: &Path, len: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0u8; len]).unwrap();
    }

    #[test]
    fn stages_standalone_installer_in_macos_tcc_folders_only() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let dl = home.join("Downloads/WebPostoSetup.exe");
        let games = home.join("Games/WebPostoSetup.exe");
        write_bytes(&dl, 1024);
        write_bytes(&games, 1024);
        // Unrelated zip in Downloads must not prevent staging.
        write_bytes(&home.join("Downloads/unrelated.zip"), 128);

        assert!(should_stage_macos_installer(&dl, home, 1024));
        assert!(!should_stage_macos_installer(&games, home, 1024));
        assert!(!should_stage_macos_installer(
            &dl,
            home,
            MAX_STAGE_BYTES + 1
        ));
        assert!(!should_stage_macos_installer(&dl, home, 0));
    }

    #[test]
    fn skips_staging_for_multipart_installers() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let gog = home.join("Downloads/setup_game.exe");
        write_bytes(&gog, 1024);
        write_bytes(&home.join("Downloads/setup_game-1.bin"), 2048);
        assert!(!should_stage_macos_installer(&gog, home, 1024));

        let msi_dir = home.join("Desktop/app");
        let msi = msi_dir.join("install.msi");
        write_bytes(&msi, 1024);
        write_bytes(&msi_dir.join("data1.cab"), 512);
        assert!(!should_stage_macos_installer(&msi, home, 1024));
    }

    #[test]
    fn stage_installer_copies_into_staging_dir_and_cleans_up_on_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let staging_root = tmp.path().join("cache/installer-staging");
        let src = tmp.path().join("Downloads/WebPosto.exe");
        write_bytes(&src, 64);

        let staged_dir;
        {
            let staged = stage_installer_in_dir(&src, &staging_root).unwrap();
            assert!(staged.path().is_file());
            assert!(staged.path().starts_with(&staging_root));
            staged_dir = staged.path().parent().unwrap().to_path_buf();
        }
        assert!(
            !staged_dir.exists(),
            "dropping StagedInstaller must delete its temporary directory"
        );
    }

    #[test]
    fn format_installer_failure_filters_fixme_and_adds_macos_tcc_hint() {
        let ok = ExecResult {
            code: Some(0),
            ..Default::default()
        };
        assert_eq!(
            format_installer_failure(&ok, Path::new("/Users/a/Downloads/setup.exe"), true),
            None
        );

        let aborted = ExecResult {
            code: Some(1),
            aborted: true,
            ..Default::default()
        };
        assert_eq!(
            format_installer_failure(&aborted, Path::new("/Users/a/Downloads/setup.exe"), true),
            None
        );

        let failed = ExecResult {
            code: Some(1),
            stderr: "0024:fixme:ntdll:NtQuerySystemInformation stub\nwine: could not open /Users/a/Downloads/setup.exe: Operation not permitted\n0024:fixme:ver:GetCurrentPackageId stub\n".into(),
            ..Default::default()
        };
        let msg =
            format_installer_failure(&failed, Path::new("/Users/a/Downloads/setup.exe"), true)
                .expect("non-zero result should produce a failure message");
        assert!(msg.contains("exited with code 1"), "{msg}");
        assert!(msg.contains("Operation not permitted"), "{msg}");
        assert!(!msg.contains(":fixme:"), "{msg}");
        assert!(msg.contains("Privacy & Security"), "{msg}");
    }
}

//! macOS `.dmg` disk image extraction via read-only `/usr/bin/hdiutil` attach,
//! `/usr/bin/ditto` bundle-preserving copy, and non-cancellable detach.

use std::path::Path;

use anyhow::Result;
use tokio_util::sync::CancellationToken;

use super::ExtractOutcome;

/// What to copy out of a mounted macOS `.dmg` volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DmgCopyMode {
    /// Copy `.app` bundles only; fail if none exist (used by `irori-engines`).
    AppsOnly,
    /// Copy `.app` bundles when any exist at the top level, else all visible
    /// non-symlink entries (used by `irori-zoom`).
    AppsOrVisible,
    /// Copy all visible non-dot, non-symlink top-level entries (used by
    /// `irori-itch`, `irori-gamejolt`, and `irori-recomp`).
    AllVisible,
}

/// Options for [`unpack_dmg`].
#[derive(Debug, Clone, Copy)]
pub struct DmgOptions {
    pub copy_mode: DmgCopyMode,
    /// Pipe `"Y\n"` to `hdiutil attach` stdin for images that show a license prompt.
    pub accept_license: bool,
}

impl Default for DmgOptions {
    fn default() -> Self {
        Self {
            copy_mode: DmgCopyMode::AllVisible,
            accept_license: false,
        }
    }
}

/// Mount `dmg` read-only at `mount_dir`, copy selected items into `dest` with
/// `/usr/bin/ditto`, and always detach (trying clean detach then `-force`,
/// never cancelled so mounted images are not left behind).
#[cfg(target_os = "macos")]
pub async fn unpack_dmg(
    dmg: &Path,
    dest: &Path,
    mount_dir: &Path,
    opts: DmgOptions,
    cancel: &CancellationToken,
) -> Result<ExtractOutcome> {
    use anyhow::{Context as _, bail};
    use irori_core::cmd_spec::CommandSpec;
    use irori_core_io::process::{self, RunOptions};

    tokio::fs::create_dir_all(dest)
        .await
        .with_context(|| format!("creating {}", dest.display()))?;
    tokio::fs::create_dir_all(mount_dir)
        .await
        .with_context(|| format!("creating {}", mount_dir.display()))?;

    let attach = CommandSpec::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-nobrowse",
            "-readonly",
            "-noautoopen",
            "-mountpoint",
        ])
        .arg(mount_dir.as_os_str())
        .arg(dmg.as_os_str());
    let mut attach_opts = RunOptions::default().cancel(cancel.clone());
    if opts.accept_license {
        attach_opts.stdin = Some(b"Y\n".to_vec());
    }
    let attach_res = process::run(&attach, attach_opts).await?;
    if attach_res.aborted || attach_res.code != Some(0) {
        let _ = tokio::fs::remove_dir(mount_dir).await;
        if attach_res.aborted || cancel.is_cancelled() {
            return Ok(ExtractOutcome::Cancelled);
        }
        bail!(
            "the disk image could not be opened: {}",
            attach_res.stderr.trim()
        );
    }

    // `hdiutil attach` exited 0, so the volume is mounted and must always reach
    // the non-cancellable detach block below even if cancellation raced with attach.
    let copied = if cancel.is_cancelled() {
        Ok(ExtractOutcome::Cancelled)
    } else {
        copy_mounted(mount_dir, dest, opts.copy_mode, cancel).await
    };

    // Non-cancellable detach so a mounted volume is never leaked.
    let detach = |force: bool| {
        let mut spec = CommandSpec::new("/usr/bin/hdiutil").arg("detach");
        if force {
            spec = spec.arg("-force");
        }
        spec.arg(mount_dir.as_os_str())
    };
    let clean = process::run(&detach(false), RunOptions::default()).await;
    if !clean.is_ok_and(|r| r.success())
        && let Err(e) = process::run(&detach(true), RunOptions::default()).await
    {
        tracing::warn!("detaching {}: {e:#}", mount_dir.display());
    }
    let _ = tokio::fs::remove_dir(mount_dir).await;
    copied
}

#[cfg(target_os = "macos")]
async fn copy_mounted(
    mount: &Path,
    dest: &Path,
    mode: DmgCopyMode,
    cancel: &CancellationToken,
) -> Result<ExtractOutcome> {
    use std::path::PathBuf;

    use anyhow::{Context as _, bail};
    use irori_core::cmd_spec::CommandSpec;
    use irori_core_io::process::{self, RunOptions};

    let mut rd = tokio::fs::read_dir(mount)
        .await
        .context("the disk image could not be read")?;
    let mut visible: Vec<PathBuf> = Vec::new();
    while let Some(entry) = rd.next_entry().await? {
        let name = entry.file_name();
        let kind = entry.file_type().await?;
        if name.to_string_lossy().starts_with('.') || kind.is_symlink() {
            continue;
        }
        visible.push(entry.path());
    }
    visible.sort();

    let is_app =
        |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")) && p.is_dir();
    let chosen: Vec<PathBuf> = match mode {
        DmgCopyMode::AppsOnly => visible.into_iter().filter(|p| is_app(p)).collect(),
        DmgCopyMode::AppsOrVisible => {
            let apps: Vec<PathBuf> = visible.iter().filter(|p| is_app(p)).cloned().collect();
            if apps.is_empty() { visible } else { apps }
        }
        DmgCopyMode::AllVisible => visible,
    };

    if chosen.is_empty() {
        match mode {
            DmgCopyMode::AppsOnly => bail!("the disk image holds no app"),
            DmgCopyMode::AppsOrVisible | DmgCopyMode::AllVisible => {
                bail!("the disk image is empty")
            }
        }
    }

    for item in chosen {
        let Some(name) = item.file_name() else {
            continue;
        };
        let ditto = CommandSpec::new("/usr/bin/ditto")
            .arg(item.as_os_str())
            .arg(dest.join(name).as_os_str());
        let res = process::run(&ditto, RunOptions::default().cancel(cancel.clone())).await?;
        if res.aborted || cancel.is_cancelled() {
            return Ok(ExtractOutcome::Cancelled);
        }
        res.check()
            .with_context(|| format!("copying {}", name.to_string_lossy()))?;
    }
    Ok(ExtractOutcome::Done)
}

#[cfg(not(target_os = "macos"))]
pub async fn unpack_dmg(
    dmg: &Path,
    _dest: &Path,
    _mount_dir: &Path,
    _opts: DmgOptions,
    _cancel: &CancellationToken,
) -> Result<ExtractOutcome> {
    anyhow::bail!(
        "{} is a macOS disk image, which only a Mac can open",
        dmg.file_name().unwrap_or_default().to_string_lossy()
    )
}

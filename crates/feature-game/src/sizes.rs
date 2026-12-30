//! Install size accounting and free-space checks for the install sheet.
//!
//! Pure size/verdict calculations live in [`irori_ui_dialogs::game_model::sizes`];
//! OS-specific filesystem space and write probes (`fs4` / `nix` / `tempfile`)
//! stay here.

use std::path::Path;

pub use irori_services::{DetectedDrive, detect_extra_drives, drive_label};
use irori_ui::i18n::t_args;
pub use irori_ui_dialogs::game_model::sizes::{
    DiskSpace, DiskVerdict, InstallSize, bar_summary, disk_bar_fractions, existing_ancestor,
    install_button_label, install_size, modify_disk_verdict, remaining, same_dir,
};

/// Read-only available-space query for `path` without touching the filesystem
/// with a write probe (used for library folder chips).
pub fn free_space(path: &Path) -> anyhow::Result<u64> {
    use anyhow::Context as _;
    let dir = existing_ancestor(path).with_context(|| {
        t_args(
            "game.disk.path_missing",
            &[("path", &path.display().to_string())],
        )
    })?;
    fs4::available_space(&dir).with_context(|| {
        t_args(
            "game.disk.read_failed",
            &[("path", &dir.display().to_string())],
        )
    })
}

/// Query free space for `path`. Blocking (a `statvfs` call); run it off the
/// UI thread.
pub fn disk_space(path: &Path) -> anyhow::Result<DiskSpace> {
    use anyhow::Context as _;
    let dir = existing_ancestor(path).with_context(|| {
        t_args(
            "game.disk.path_missing",
            &[("path", &path.display().to_string())],
        )
    })?;
    let free = fs4::available_space(&dir).with_context(|| {
        t_args(
            "game.disk.read_failed",
            &[("path", &dir.display().to_string())],
        )
    })?;
    let total = fs4::total_space(&dir)?;
    #[cfg(unix)]
    let writable = nix::unistd::access(&dir, nix::unistd::AccessFlags::W_OK).is_ok();
    // Windows directory read-only attributes do not represent ACL write access.
    // Probe creation with a unique, automatically removed file instead.
    #[cfg(windows)]
    let writable = tempfile::Builder::new()
        .prefix(".irori-write-test-")
        .tempfile_in(&dir)
        .is_ok();
    Ok(DiskSpace {
        free,
        total,
        writable,
    })
}

#[cfg(test)]
use {
    irori_core::{InstallInfo, util::format_bytes},
    std::collections::{BTreeSet, HashMap},
};

#[cfg(test)]
mod tests;

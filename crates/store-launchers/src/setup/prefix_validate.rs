//! Wine prefix path resolution and safety validation for launcher setups.

use std::path::{Component, Path, PathBuf};

use anyhow::{Result, bail};
use irori_settings_schema::{AppSettings, WineInstallation};

use super::{game_settings, wine_context};
use crate::Setup;

/// System directories where a Wine prefix must never be created.
const SYSTEM_PREFIX_ROOTS: &[&str] = &[
    "/bin", "/boot", "/dev", "/etc", "/lib", "/lib32", "/lib64", "/proc", "/root", "/run", "/sbin",
    "/snap", "/sys", "/usr", "/var",
];

/// Resolve and validate the Wine prefix path for a launcher setup: expands a
/// leading `~`, falls back to `default_prefix` when `custom` is `None`, rejects
/// unsafe or malformed paths, and checks prefix layout compatibility with
/// `wine`. Blocking.
pub(crate) fn resolve_setup_prefix(
    app: &AppSettings,
    default_prefix: PathBuf,
    custom: Option<PathBuf>,
    wine: &WineInstallation,
) -> Result<PathBuf> {
    let prefix = match custom {
        None => default_prefix,
        Some(raw) => {
            if raw.to_string_lossy().contains('\0') {
                bail!("The Wine prefix path contains an invalid character.");
            }
            match raw.to_str() {
                Some(text) => {
                    let trimmed = text.trim();
                    anyhow::ensure!(
                        !trimmed.is_empty(),
                        "Choose a folder path for the Wine prefix, or reset to the default."
                    );
                    irori_core::paths::expand_home(trimmed)
                }
                None => {
                    anyhow::ensure!(
                        !raw.as_os_str().is_empty(),
                        "Choose a folder path for the Wine prefix, or reset to the default."
                    );
                    raw
                }
            }
        }
    };
    validate_setup_prefix(&prefix)?;
    let probe = Setup {
        prefix: prefix.clone(),
        wine: wine.clone(),
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let settings = game_settings(&app.game, &probe);
    let umu = irori_runtime::runtimes::is_umu_supported(&settings, false)
        .then(irori_runtime::runtimes::umu_path);
    let wc = wine_context(&probe, umu);
    irori_runtime::prefix::check_layout(&wc)?;
    Ok(prefix)
}

/// Reject relative, traversing, shallow, non-directory, home-root, or system
/// prefix paths before anything is downloaded or written to disk.
pub(crate) fn validate_setup_prefix(path: &Path) -> Result<()> {
    anyhow::ensure!(
        path.is_absolute(),
        "The Wine prefix path \"{}\" must be a full folder path.",
        path.display()
    );
    anyhow::ensure!(
        !path.components().any(|c| c == Component::ParentDir),
        "The Wine prefix path \"{}\" cannot contain \"..\" segments.",
        path.display()
    );
    let depth = path
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    anyhow::ensure!(
        depth >= 2,
        "The Wine prefix path \"{}\" is too shallow; choose a subfolder for the launcher prefix.",
        path.display()
    );

    let resolved = resolve_with_existing_ancestor(path)?;
    let resolved_depth = resolved
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    anyhow::ensure!(
        resolved_depth >= 2,
        "The Wine prefix path \"{}\" resolves to a top-level folder; choose a subfolder instead.",
        path.display()
    );

    let home = irori_core::paths::expand_home("~");
    let canonical_home = home
        .is_absolute()
        .then(|| std::fs::canonicalize(&home).unwrap_or(home));
    if let Some(ref home) = canonical_home
        && home.starts_with(&resolved)
    {
        bail!("Choose a dedicated subfolder for the Wine prefix instead of your home folder.");
    }
    // Immutable Linux systems (such as Silverblue and Bazzite) symlink `/home`
    // to `/var/home` and `/mnt` to `/var/mnt`, and removable/secondary drives
    // mount under `/run/media`. Folders strictly inside home or a mounted
    // drive subfolder remain valid while other `/var/*` and `/run/*` system
    // paths stay blocked.
    let in_home = canonical_home
        .as_ref()
        .is_some_and(|home| resolved.starts_with(home) && resolved != *home);
    let in_user_mount = irori_core_io::fs_guard::is_user_mount_subpath(&resolved);

    let temp = std::env::temp_dir();
    let temp = std::fs::canonicalize(&temp).unwrap_or(temp);
    let in_temp = resolved.starts_with(&temp) && resolved != temp;
    let mac_system = cfg!(target_os = "macos")
        && ["/System", "/Library", "/private"]
            .iter()
            .any(|root| resolved.starts_with(root));
    if !in_temp
        && !in_home
        && !in_user_mount
        && (SYSTEM_PREFIX_ROOTS
            .iter()
            .any(|root| resolved.starts_with(root))
            || mac_system)
    {
        bail!(
            "Cannot place a Wine prefix inside the system folder \"{}\".",
            path.display()
        );
    }
    Ok(())
}

/// Resolve symlinks on the deepest existing ancestor of `path` and ensure no
/// existing target or ancestor is a non-directory file or broken symlink.
fn resolve_with_existing_ancestor(path: &Path) -> Result<PathBuf> {
    let mut suffix = Vec::new();
    let mut cur = path;
    loop {
        match std::fs::symlink_metadata(cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() && !cur.exists() {
                    bail!(
                        "The Wine prefix path \"{}\" passes through a broken symbolic link.",
                        path.display()
                    );
                }
                if !cur.is_dir() {
                    if suffix.is_empty() {
                        bail!(
                            "The Wine prefix path \"{}\" is a file, not a folder.",
                            path.display()
                        );
                    }
                    bail!(
                        "The Wine prefix path \"{}\" cannot be created because \"{}\" is not a folder.",
                        path.display(),
                        cur.display()
                    );
                }
                break;
            }
            Err(_) => {
                let Some(name) = cur.file_name() else {
                    return Ok(path.to_path_buf());
                };
                suffix.push(name.to_os_string());
                let Some(parent) = cur.parent() else {
                    return Ok(path.to_path_buf());
                };
                cur = parent;
            }
        }
    }
    let mut resolved = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    for part in suffix.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

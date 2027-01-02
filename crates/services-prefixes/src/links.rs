//! Linked folders (external symlinks) orchestration for managed prefixes.

use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::Event;
use irori_core_io::archive_guard;
use irori_runtime::LinkedFolderInfo;
use irori_runtime::prefix::{
    is_ignored_external_symlink, normalize_rel_inside_prefix, scan_external_symlinks,
    validate_resolved_prefix_path,
};

use crate::Svc;
use crate::registry::normalize_prefix_key;

fn rel_to_slash_string(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Create a linked folder symlink inside `prefix` at `rel_inside` pointing to
/// `host_target`. Refuses traversal, missing targets, or overwriting existing
/// entries.
pub fn create_linked_folder(
    prefix: &Path,
    rel_inside: &str,
    host_target: &Path,
) -> Result<LinkedFolderInfo> {
    validate_resolved_prefix_path(prefix)?;
    if !prefix.is_dir() {
        bail!("Prefix folder not found: {}", prefix.display());
    }
    let rel = normalize_rel_inside_prefix(rel_inside)?;
    if !host_target.is_absolute() {
        bail!(
            "Target folder must be an absolute path: {}",
            host_target.display()
        );
    }
    if !host_target.is_dir() {
        bail!("Target folder not found: {}", host_target.display());
    }
    if is_ignored_external_symlink(&rel, host_target, Some(true)) {
        bail!(
            "Cannot link a Wine-managed path or runtime folder: {}",
            rel_to_slash_string(&rel)
        );
    }
    archive_guard::ensure_no_symlinks(prefix, &rel)?;

    let link_abs = prefix.join(&rel);
    if fs::symlink_metadata(&link_abs).is_ok() {
        bail!(
            "Something already exists at {} inside this prefix.",
            rel_to_slash_string(&rel)
        );
    }
    if let Some(parent) = link_abs.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating parent folder {}", parent.display()))?;
    }

    #[cfg(unix)]
    std::os::unix::fs::symlink(host_target, &link_abs).with_context(|| {
        format!(
            "linking {} -> {}",
            link_abs.display(),
            host_target.display()
        )
    })?;
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(host_target, &link_abs).with_context(|| {
        format!(
            "linking {} -> {}",
            link_abs.display(),
            host_target.display()
        )
    })?;

    Ok(LinkedFolderInfo {
        rel_path: rel_to_slash_string(&rel),
        abs_link: link_abs,
        target: host_target.to_path_buf(),
        broken: false,
    })
}

/// Remove a linked folder symlink non-destructively: strictly verifies the path
/// is a symlink and removes only the link itself, never touching target files.
pub fn remove_linked_folder(prefix: &Path, rel_inside: &str) -> Result<()> {
    validate_resolved_prefix_path(prefix)?;
    let rel = normalize_rel_inside_prefix(rel_inside)?;
    if let Some(parent) = rel.parent()
        && !parent.as_os_str().is_empty()
    {
        archive_guard::ensure_no_symlinks(prefix, parent)?;
    }
    let link_abs = prefix.join(&rel);
    let meta = fs::symlink_metadata(&link_abs)
        .with_context(|| format!("Linked folder not found: {}", link_abs.display()))?;
    if !meta.file_type().is_symlink() {
        bail!(
            "Refusing to remove {} because it is not a symlink.",
            link_abs.display()
        );
    }
    #[cfg(windows)]
    {
        if fs::remove_dir(&link_abs).is_err() {
            fs::remove_file(&link_abs)
                .with_context(|| format!("unlinking {}", link_abs.display()))?;
        }
    }
    #[cfg(not(windows))]
    fs::remove_file(&link_abs).with_context(|| format!("unlinking {}", link_abs.display()))?;
    Ok(())
}

impl Svc {
    /// Scan user-created external symlinks inside `prefix` off the UI thread.
    pub async fn list_linked_folders(&self, prefix: &Path) -> Vec<LinkedFolderInfo> {
        let p = normalize_prefix_key(prefix);
        self.spawn_blocking(move || scan_external_symlinks(&p))
            .await
            .unwrap_or_default()
    }

    /// Create a linked folder symlink inside `prefix` at `rel_inside` pointing
    /// to `host_target`.
    pub async fn add_linked_folder(
        &self,
        prefix: &Path,
        rel_inside: String,
        host_target: PathBuf,
    ) -> Result<LinkedFolderInfo> {
        let p = normalize_prefix_key(prefix);
        let info = self
            .spawn_blocking(move || create_linked_folder(&p, &rel_inside, &host_target))
            .await??;
        self.bus.emit(Event::PrefixesChanged);
        Ok(info)
    }

    /// Non-destructively remove a linked folder symlink inside `prefix`. Never
    /// deletes or modifies files inside the host target folder.
    pub async fn remove_linked_folder(&self, prefix: &Path, rel_inside: String) -> Result<()> {
        let p = normalize_prefix_key(prefix);
        self.spawn_blocking(move || remove_linked_folder(&p, &rel_inside))
            .await??;
        self.bus.emit(Event::PrefixesChanged);
        Ok(())
    }
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;

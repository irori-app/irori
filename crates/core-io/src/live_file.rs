//! Atomic and in-place live-reload config file writers (preserving inode for
//! `inotify` watchers such as MangoHud).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result};

/// Atomically write `content` to `path` by writing a unique sibling temp file
/// and renaming it asynchronously.
pub async fn write_config_atomic(path: &Path, content: &str) -> Result<()> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        tokio::fs::create_dir_all(parent)
            .await
            .with_context(|| format!("creating HUD config directory {}", parent.display()))?;
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp_os = OsString::from(path.as_os_str());
    tmp_os.push(format!(".{}-{seq}.tmp", std::process::id()));
    let tmp_path = PathBuf::from(tmp_os);

    tokio::fs::write(&tmp_path, content.as_bytes())
        .await
        .with_context(|| format!("writing temporary HUD config {}", tmp_path.display()))?;
    tokio::fs::rename(&tmp_path, path).await.with_context(|| {
        format!(
            "renaming temporary HUD config {} to {}",
            tmp_path.display(),
            path.display()
        )
    })?;
    Ok(())
}

/// Overwrite an existing file in place from offset 0 without `O_TRUNC`, then
/// shrink the tail only if the new payload is shorter. Preserves the inode for
/// `inotify` (`IN_MODIFY`) watchers and avoids exposing an empty 0-byte file
/// between truncation and write.
async fn write_in_place_no_trunc(path: &Path, content: &[u8]) -> Result<()> {
    use tokio::io::AsyncWriteExt as _;

    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .await
        .with_context(|| format!("opening live HUD config {}", path.display()))?;
    let old_len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    file.write_all(content)
        .await
        .with_context(|| format!("writing live HUD config {}", path.display()))?;
    file.flush()
        .await
        .with_context(|| format!("flushing live HUD config {}", path.display()))?;
    if old_len > content.len() as u64 {
        file.set_len(content.len() as u64)
            .await
            .with_context(|| format!("truncating tail of live HUD config {}", path.display()))?;
    }
    Ok(())
}

/// Update `path` for live hot-reload without truncating before write.
/// Returns `Ok(false)` without touching the file when `path` already holds the
/// exact same bytes and `force_notify` is `false`. When `path` does not exist
/// yet, creates it atomically via [`write_config_atomic`].
pub async fn write_config_live_if_changed(
    path: &Path,
    content: &str,
    force_notify: bool,
) -> Result<bool> {
    if tokio::fs::try_exists(path).await.unwrap_or(false) {
        if !force_notify
            && let Ok(existing) = tokio::fs::read(path).await
            && existing == content.as_bytes()
        {
            return Ok(false);
        }
        write_in_place_no_trunc(path, content.as_bytes()).await?;
        return Ok(true);
    }
    write_config_atomic(path, content).await?;
    Ok(true)
}

/// Update `path` for live hot-reload: when `path` already exists, overwrites
/// in-place without `O_TRUNC` so the file's inode is preserved. Skips writing
/// when the file bytes are unchanged. When `path` does not exist yet, creates
/// it atomically via [`write_config_atomic`].
pub async fn write_config_live(path: &Path, content: &str) -> Result<()> {
    write_config_live_if_changed(path, content, false).await?;
    Ok(())
}

//! Serialize mutations per extension. The grant file is the commit point.
//! Directory names are derived locally, never read from a journal or bundle.
use super::*;
use crate::dx::{MAX_EXT_ARCHIVE_ENTRIES, MAX_EXT_ARCHIVE_UNPACKED_BYTES};
use anyhow::ensure;
use std::{
    fs::{self, File},
    io::Read,
};

#[derive(Serialize, Deserialize)]
struct Intent {
    next: ExtensionGrant,
    pending: bool,
    replace: bool,
}

fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) => {
            ensure!(
                m.is_dir(),
                "expected a real directory at {}",
                path.display()
            );
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}
fn ensure_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    ensure!(exists(path)?, "missing extension directory");
    Ok(())
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('.')
        && !id.ends_with('.')
        && !id.contains("..")
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

fn journal(layout: &ExtensionStorageLayout, id: &str) -> PathBuf {
    layout.extensions_data_dir().join(".changes").join(id)
}

pub(crate) fn lock(layout: &ExtensionStorageLayout, id: &str) -> Result<File> {
    ensure!(valid_id(id), "invalid extension identifier");
    let root = layout.extensions_data_dir();
    ensure_dir(&root)?;
    let locks = root.join(".locks");
    ensure_dir(&locks)?;
    let path = locks.join(id);
    if let Ok(metadata) = fs::symlink_metadata(&path) {
        ensure!(metadata.is_file(), "invalid extension lock");
    }
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.lock().context("lock extension installation")?;
    exists(&root.join(".pending"))?;
    check_grant_parent(layout, id)?;
    let changes = root.join(".changes");
    if exists(&changes)? {
        recover(layout, id)?;
    }
    Ok(file)
}

fn check_grant_parent(layout: &ExtensionStorageLayout, id: &str) -> Result<()> {
    let root = layout.extensions_config_dir();
    if exists(&root)? {
        exists(&root.join(id))?;
    }
    Ok(())
}

pub(super) fn read_grant(
    layout: &ExtensionStorageLayout,
    id: &str,
) -> Result<Option<ExtensionGrant>> {
    ensure!(valid_id(id), "invalid extension identifier");
    check_grant_parent(layout, id)?;
    let path = layout.grants_path(id);
    let Some(raw) = read_state(&path)? else {
        return Ok(None);
    };
    let grant: ExtensionGrant = serde_json::from_slice(&raw)
        .with_context(|| format!("parse extension grant {}", path.display()))?;
    ensure!(
        grant.ext_id == id,
        "grants.json id mismatch: expected `{id}`, found `{}`",
        grant.ext_id
    );
    Ok(Some(grant))
}

pub(super) fn grant_dir(layout: &ExtensionStorageLayout, id: &str) -> Result<()> {
    let root = layout.extensions_config_dir();
    ensure_dir(&root)?;
    ensure_dir(&root.join(id))?;
    if let Ok(meta) = fs::symlink_metadata(layout.grants_path(id)) {
        ensure!(meta.is_file(), "grant must be a regular file");
    }
    Ok(())
}

struct Budget {
    files: usize,
    directories: usize,
    bytes: u64,
}

fn copy_tree(src: &Path, dst: &Path, depth: u8, budget: &mut Budget) -> Result<()> {
    ensure!(depth <= 32, "extension tree too deep");
    ensure!(exists(src)?, "missing extension source");
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        let dest = dst.join(entry.file_name());
        if kind.is_dir() {
            ensure!(budget.directories > 0, "too many extension directories");
            budget.directories -= 1;
            fs::create_dir(&dest)?;
            copy_tree(&path, &dest, depth + 1, budget)?;
        } else {
            ensure!(
                kind.is_file(),
                "extension contains a symlink or non-regular file"
            );
            ensure!(budget.files > 0, "too many extension files");
            budget.files -= 1;
            let mut file = File::open(&path)?.take(budget.bytes + 1);
            let mut target = File::create_new(&dest)?;
            let bytes = std::io::copy(&mut file, &mut target)?;
            ensure!(bytes <= budget.bytes, "extension exceeds size limit");
            budget.bytes -= bytes;
            target.sync_all()?;
        }
    }
    Ok(())
}

fn destination(layout: &ExtensionStorageLayout, id: &str, pending: bool) -> PathBuf {
    if pending {
        layout.pending_upgrade_dir(id)
    } else {
        layout.bundle_dir(id)
    }
}

const MAX_STATE_BYTES: u64 = 4 * 1024 * 1024;
fn read_state(file: &Path) -> Result<Option<Vec<u8>>> {
    let meta = match fs::symlink_metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    ensure!(
        meta.is_file() && meta.len() <= MAX_STATE_BYTES,
        "invalid extension state file"
    );
    let mut raw = Vec::with_capacity(meta.len() as usize);
    File::open(file)?
        .take(MAX_STATE_BYTES + 1)
        .read_to_end(&mut raw)?;
    ensure!(
        raw.len() as u64 <= MAX_STATE_BYTES,
        "extension state exceeds limit"
    );
    Ok(Some(raw))
}

fn read_intent(dir: &Path, id: &str) -> Result<Option<Intent>> {
    let Some(raw) = read_state(&dir.join("intent.json"))? else {
        return Ok(None);
    };
    let intent: Intent = serde_json::from_slice(&raw)?;
    ensure!(
        intent.next.ext_id == id,
        "extension change journal belongs to another item"
    );
    Ok(Some(intent))
}

fn matches_next(path: &Path, next: &ExtensionGrant) -> Result<bool> {
    let (m, b) = load_extension_dir(path)?;
    Ok(m.id == next.ext_id
        && m.version == next.version
        && m.permissions == next.granted_permissions
        && sha256_hex(b.as_bytes()) == next.bundle_sha256)
}

/// Roll back only files placed by this transaction. Unknown files stop
/// recovery instead of being overwritten or removed.
fn rollback(layout: &ExtensionStorageLayout, id: &str, dir: &Path, intent: &Intent) -> Result<()> {
    let target = destination(layout, id, intent.pending);
    let previous = dir.join("previous");
    let stage = dir.join("next");
    let has_previous = exists(&previous)?;
    if intent.replace && !has_previous {
        ensure!(exists(&target)?, "missing previous extension");
        return Ok(());
    }
    if exists(&target)? {
        ensure!(
            !exists(&stage)? && matches_next(&target, &intent.next)?,
            "extension changed during rollback"
        );
        fs::rename(&target, &stage)?;
    }
    if has_previous {
        fs::rename(&previous, &target)?;
    }
    Ok(())
}

fn retire(dir: &Path) -> Result<()> {
    // A crash during cleanup must not leave a half-deleted live journal.
    let done = dir.with_file_name(format!(".retired-{}", uuid::Uuid::new_v4()));
    fs::rename(dir, &done)?;
    if let Err(e) = fs_guard::remove_dir_all(&done) {
        tracing::warn!("extension cleanup deferred: {e}");
    }
    Ok(())
}

fn finish(layout: &ExtensionStorageLayout, id: &str, dir: &Path, pending: bool) -> Result<()> {
    if !pending {
        let pending_dir = layout.pending_upgrade_dir(id);
        if exists(&pending_dir)? {
            fs::rename(&pending_dir, dir.join("superseded"))?;
        }
    }
    retire(dir)
}

fn recover(layout: &ExtensionStorageLayout, id: &str) -> Result<()> {
    let dir = journal(layout, id);
    if !exists(&dir)? {
        return Ok(());
    }
    let Some(intent) = read_intent(&dir, id)? else {
        ensure!(
            !exists(&dir.join("previous"))?,
            "incomplete extension journal"
        );
        return retire(&dir);
    };
    let target = destination(layout, id, intent.pending);
    let staged = exists(&dir.join("next"))?;
    if !staged && exists(&target)? && matches_next(&target, &intent.next)? {
        let approved = intent.pending || read_grant(layout, id)?.as_ref() == Some(&intent.next);
        if approved {
            return finish(layout, id, &dir, intent.pending);
        }
    }
    rollback(layout, id, &dir, &intent)?;
    retire(&dir)
}

impl ConsentStore {
    /// Also finds interrupted upgrades whose active folder is temporarily absent.
    pub fn recover_changes(&self) {
        let root = self.layout.extensions_data_dir().join(".changes");
        if !matches!(exists(&root), Ok(true)) {
            return;
        }
        let Ok(entries) = fs::read_dir(&root) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(id) = name.to_str() else { continue };
            if id
                .strip_prefix(".retired-")
                .is_some_and(|suffix| uuid::Uuid::try_parse(suffix).is_ok())
                && matches!(exists(&entry.path()), Ok(true))
            {
                if let Err(e) = fs_guard::remove_dir_all(entry.path()) {
                    tracing::warn!("extension cleanup deferred: {e}");
                }
                continue;
            }
            if valid_id(id)
                && let Err(e) = lock(&self.layout, id)
            {
                tracing::warn!(ext_id = id, "extension recovery failed: {e:#}");
            }
        }
    }

    pub(super) fn recover_if_needed(&self, id: &str) -> Result<()> {
        ensure!(valid_id(id), "invalid extension identifier");
        if journal(&self.layout, id).try_exists()? {
            let _guard = self.guard(id)?;
        }
        Ok(())
    }

    pub(super) fn guard(&self, id: &str) -> Result<File> {
        lock(&self.layout, id)
    }

    pub(super) fn publish(
        &self,
        source: &Path,
        manifest: &ExtensionManifest,
        next: ExtensionGrant,
        pending: bool,
        replace: bool,
    ) -> Result<ExtensionGrant> {
        let id = manifest.id.as_str();
        let target = destination(&self.layout, id, pending);
        let dir = journal(&self.layout, id);
        let parent = dir.parent().context("extension journal parent")?;
        ensure_dir(parent)?;
        let pending_root = self.layout.extensions_data_dir().join(".pending");
        if pending {
            ensure_dir(&pending_root)?;
        } else {
            exists(&pending_root)?;
            grant_dir(&self.layout, id)?;
        }
        let existed = exists(&target)?;
        ensure!(
            !existed || replace,
            "extension already installed, review the update"
        );
        let intent = Intent {
            next,
            pending,
            replace: existed,
        };
        fs::create_dir(&dir)?;
        let stage = dir.join("next");
        let result = (|| -> Result<()> {
            fs::create_dir(&stage)?;
            ensure!(
                !dir.canonicalize()?.starts_with(source.canonicalize()?),
                "extension contains its staging directory"
            );
            copy_tree(
                source,
                &stage,
                0,
                &mut Budget {
                    files: MAX_EXT_ARCHIVE_ENTRIES,
                    directories: MAX_EXT_ARCHIVE_ENTRIES * 32,
                    bytes: MAX_EXT_ARCHIVE_UNPACKED_BYTES,
                },
            )?;
            let (copied, body) = load_extension_dir(&stage)?;
            ensure!(
                copied == *manifest && sha256_hex(body.as_bytes()) == intent.next.bundle_sha256,
                "extension changed while staging"
            );
            ensure!(
                (serde_json::to_vec_pretty(&intent)?.len() as u64) < MAX_STATE_BYTES,
                "extension change journal exceeds limit"
            );
            json_store::write(&dir.join("intent.json"), &intent)?;
            if existed {
                fs::rename(&target, dir.join("previous"))?;
            }
            fs::rename(&stage, &target)?;
            if !pending {
                json_store::write(&self.layout.grants_path(id), &intent.next)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            if dir.join("intent.json").is_file() {
                rollback(&self.layout, id, &dir, &intent).context("restore previous extension")?;
            }
            retire(&dir)?;
            return Err(e);
        }
        if let Err(e) = finish(&self.layout, id, &dir, pending) {
            tracing::warn!(
                ext_id = id,
                "extension committed, cleanup will retry: {e:#}"
            );
        }
        Ok(intent.next)
    }
}

#[cfg(test)]
#[path = "transaction_tests.rs"]
mod tests;

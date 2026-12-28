//! Shared, blocking reader for regular files only. Inspect both before
//! opening (e.g. a named pipe) and after opening (replacement or growth).
use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use anyhow::{Context as _, Result, ensure};

pub(crate) fn bytes(path: &Path, limit: u64, kind: &str) -> Result<Vec<u8>> {
    let validate = |meta: &std::fs::Metadata| -> Result<()> {
        ensure!(meta.is_file(), "{} is not a regular file", path.display());
        ensure!(
            meta.len() <= limit,
            "{} exceeds maximum {kind} size ({limit} bytes)",
            path.display()
        );
        Ok(())
    };
    validate(&std::fs::metadata(path).with_context(|| format!("inspecting {}", path.display()))?)?;
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("checking {}", path.display()))?;
    validate(&meta)?;
    let mut buf = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    file.take(limit.saturating_add(1))
        .read_to_end(&mut buf)
        .with_context(|| format!("reading {}", path.display()))?;
    ensure!(
        buf.len() as u64 <= limit,
        "{} exceeds maximum {kind} size ({limit} bytes)",
        path.display()
    );
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_special_files_and_growing_input() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(bytes(tmp.path(), 5, "test").is_err());
        let path = tmp.path().join("input");
        assert!(bytes(&path, 5, "test").is_err());
        std::fs::write(&path, b"exact").unwrap();
        assert_eq!(bytes(&path, 5, "test").unwrap(), b"exact");
        std::fs::write(&path, b"excess").unwrap();
        assert!(bytes(&path, 5, "test").is_err());
    }
}

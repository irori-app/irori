// SPDX-License-Identifier: GPL-3.0-or-later
//! Cross-platform free disk space checks before large Battle.net downloads.

use std::path::Path;

use crate::error::{Error, Result};

/// Extra headroom required beyond missing TACT bytes (1 GiB).
pub(crate) const TACT_SPACE_RESERVE: u64 = 1 << 30;

/// Extra headroom required beyond missing Classic installer bytes (256 MiB).
pub(crate) const CLASSIC_SPACE_RESERVE: u64 = 256 << 20;

/// Return free bytes available to the current user on the filesystem containing
/// `path` (walking upward to the nearest existing ancestor when `path` does not
/// exist yet).
pub(crate) fn available_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|ancestor| ancestor.exists());
    let target = match existing {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => std::env::current_dir().ok()?,
    };
    fs4::available_space(target).ok()
}

/// Fail with [`Error::InsufficientSpace`] when the filesystem hosting `path`
/// has fewer than `write_bytes + reserve` bytes available.
pub(crate) fn ensure_free_space(path: &Path, write_bytes: u64, reserve: u64) -> Result<()> {
    if write_bytes == 0 {
        return Ok(());
    }
    let needed = write_bytes.saturating_add(reserve);
    if let Some(available) = available_space(path)
        && available < needed
    {
        return Err(Error::InsufficientSpace { needed, available });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_free_space_for_nested_nonexistent_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let nested = dir.path().join("does/not/exist/yet");
        let avail = available_space(&nested).expect("available space");
        assert!(avail > 0);

        ensure_free_space(&nested, 0, TACT_SPACE_RESERVE).expect("zero bytes always ok");
        let err = ensure_free_space(&nested, u64::MAX - 16, TACT_SPACE_RESERVE)
            .expect_err("impossibly large install must fail");
        assert!(matches!(
            err,
            Error::InsufficientSpace {
                needed,
                available,
            } if needed == u64::MAX && available > 0 && available < needed
        ));
    }
}

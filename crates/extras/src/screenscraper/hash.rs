//! Asynchronous CRC32 / MD5 / SHA1 hashing for ROM files up to 100 MB.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use md5::{Digest as _, Md5};
use sha1::Sha1;

/// Maximum ROM file size eligible for hashing (100 MB). Larger disc images
/// are matched by filename, system, and file size instead.
pub const MAX_HASH_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomHashes {
    pub crc: String,
    pub md5: String,
    pub sha1: String,
    pub size: u64,
}

/// Compute CRC32, MD5, and SHA1 of `path` on a blocking thread when it is a
/// regular file at most [`MAX_HASH_BYTES`] bytes long.
pub async fn hash_rom(path: &Path) -> Option<RomHashes> {
    let path = path.to_path_buf();
    irori_core::task::spawn_blocking(move || hash_rom_sync(&path))
        .await
        .ok()
        .flatten()
}

fn hash_rom_sync(path: &Path) -> Option<RomHashes> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_HASH_BYTES {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut crc = crc32fast::Hasher::new();
    let mut md5 = Md5::new();
    let mut sha1 = Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        let chunk = buf.get(..n)?;
        crc.update(chunk);
        md5.update(chunk);
        sha1.update(chunk);
    }
    Some(RomHashes {
        crc: format!("{:08x}", crc.finalize()),
        md5: format!("{:x}", md5.finalize()),
        sha1: format!("{:x}", sha1.finalize()),
        size: meta.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_small_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("rom.bin");
        std::fs::write(&p, b"hello").unwrap();
        let h = hash_rom_sync(&p).unwrap();
        assert_eq!(h.size, 5);
        assert_eq!(h.crc, "3610a686");
        assert_eq!(h.md5, "5d41402abc4b2a76b9719d911017c592");
        assert_eq!(h.sha1, "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d");
    }
}

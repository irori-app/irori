//! The version of a Windows program, read from its resources, so a mod list
//! built for one game version can be checked against the installed one.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Signature of the fixed part of a version resource (`VS_FIXEDFILEINFO`).
const FIXED_INFO: u32 = 0xFEEF_04BD;
/// The resource section is small; do not read more than this of it.
const MAX_RESOURCES: u64 = 16 * 1024 * 1024;

/// The file version (`1.16.244.0`) of the program at `path`, if it has one.
pub fn file_version(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut head = [0u8; 0x1000];
    let read = file.read(&mut head).ok()?;
    let head = head.get(..read)?;
    if head.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(head, 0x3C)? as usize;
    if head.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let sections = u16_at(head, pe + 6)? as usize;
    let optional_size = u16_at(head, pe + 20)? as usize;
    let table = pe + 24 + optional_size;
    for n in 0..sections {
        let at = table + n * 40;
        if head.get(at..at + 6)? != b".rsrc\0" {
            continue;
        }
        let size = u64::from(u32_at(head, at + 16)?).min(MAX_RESOURCES);
        let offset = u64::from(u32_at(head, at + 20)?);
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut data = Vec::new();
        file.take(size).read_to_end(&mut data).ok()?;
        return version_in(&data);
    }
    None
}

fn version_in(data: &[u8]) -> Option<String> {
    let signature = FIXED_INFO.to_le_bytes();
    let at = data.windows(4).position(|w| w == signature)?;
    let ms = u32_at(data, at + 8)?;
    let ls = u32_at(data, at + 12)?;
    Some(format!(
        "{}.{}.{}.{}",
        ms >> 16,
        ms & 0xFFFF,
        ls >> 16,
        ls & 0xFFFF
    ))
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Whether `installed` is one of the versions a collection was made for.
/// Compared by the first three numbers: the fourth is a build counter.
pub fn matches_any(installed: &str, wanted: &[String]) -> bool {
    let key = |v: &str| v.split('.').take(3).collect::<Vec<_>>().join(".");
    wanted.iter().any(|w| key(w) == key(installed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_fixed_part_of_a_version_resource() {
        let mut data = vec![0u8; 10];
        data.extend(FIXED_INFO.to_le_bytes());
        data.extend(0x0001_0000u32.to_le_bytes());
        data.extend(0x0001_0010u32.to_le_bytes());
        data.extend(0x00F4_0000u32.to_le_bytes());
        assert_eq!(version_in(&data).as_deref(), Some("1.16.244.0"));
        assert_eq!(version_in(&[0; 20]), None);
    }

    #[test]
    fn a_file_that_is_no_program_has_no_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.exe");
        std::fs::write(&path, b"not a program").unwrap();
        assert_eq!(file_version(&path), None);
        assert_eq!(file_version(&dir.path().join("missing.exe")), None);
    }

    #[test]
    fn versions_match_on_their_first_three_numbers() {
        let wanted = vec!["1.15.222.0".to_string()];
        assert!(matches_any("1.15.222.5", &wanted));
        assert!(!matches_any("1.16.244.0", &wanted));
        assert!(!matches_any("1.16.244.0", &[]));
    }
}

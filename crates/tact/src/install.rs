// SPDX-License-Identifier: GPL-3.0-or-later
//! TACT `InstallManifest` v1 parser with tag filtering (`Windows` vs `OSX`)
//! and strict path traversal sanitization.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::key::Key;
use crate::reader::Reader;
pub use crate::tags::Tag;
use crate::tags::TagQuery;
use crate::{Error, Result};

const WHAT: &str = "install manifest";

/// One file listed in an [`InstallManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallEntry {
    path: String,
    pub content_key: Key,
    /// Decoded size in bytes.
    pub size: u32,
}

impl InstallEntry {
    /// Raw path from the manifest. Untrusted: always call
    /// [`InstallEntry::relative_path`] before touching the filesystem.
    pub fn raw_path(&self) -> &str {
        &self.path
    }

    /// Validates and normalizes the entry path into a safe relative [`PathBuf`].
    pub fn relative_path(&self) -> Result<PathBuf> {
        safe_relative_path(&self.path)
    }
}

/// Validates an untrusted manifest path against traversal and OS-specific
/// path injection.
///
/// Rejects empty strings, NUL bytes, colons (Windows drive letters and NTFS
/// alternate data streams), leading `/` or `\`, `.` and `..` segments, empty
/// segments (`//` or trailing `/`), and any non-normal path component.
pub fn safe_relative_path(raw: &str) -> Result<PathBuf> {
    let unsafe_path = || Error::UnsafePath(raw.to_owned());
    if raw.is_empty() || raw.contains(['\0', ':']) || raw.starts_with(['/', '\\']) {
        return Err(unsafe_path());
    }
    let mut path = PathBuf::new();
    for part in raw.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." {
            return Err(unsafe_path());
        }
        path.push(part);
    }
    if path.as_os_str().is_empty()
        || !Path::new(&path)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(unsafe_path());
    }
    Ok(path)
}

/// Parsed TACT install manifest (`IN` v1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallManifest {
    tags: Vec<Tag>,
    entries: Vec<InstallEntry>,
}

/// Result of [`InstallManifest::select`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection<'a> {
    pub entries: Vec<&'a InstallEntry>,
    /// Requested tag names that the manifest did not define.
    pub unknown: Vec<String>,
}

impl Selection<'_> {
    pub fn total_size(&self) -> u64 {
        self.entries.iter().map(|entry| u64::from(entry.size)).sum()
    }
}

impl InstallManifest {
    /// Parses an install manifest (`IN` v1).
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(data, WHAT);
        if reader.take(2)? != b"IN" {
            return Err(Error::format(WHAT, "bad magic"));
        }
        let version = reader.u8()?;
        if version != 1 {
            return Err(Error::unsupported(
                "install manifest version",
                version.to_string(),
            ));
        }
        let hash_size = reader.u8()?;
        if hash_size != 16 {
            return Err(Error::unsupported(
                "install manifest hash size",
                hash_size.to_string(),
            ));
        }
        let tag_count = reader.u16()?;
        let entry_count = reader.u32()? as usize;
        let tags = read_tags(&mut reader, tag_count, entry_count, WHAT)?;

        let mut entries = Vec::with_capacity(entry_count.min(reader.remaining() / 21));
        for _ in 0..entry_count {
            let path = decode_utf8(reader.c_str()?, WHAT, "entry path")?;
            let content_key = reader.key()?;
            let size = reader.u32()?;
            entries.push(InstallEntry {
                path,
                content_key,
                size,
            });
        }
        if reader.remaining() != 0 {
            return Err(Error::format(
                WHAT,
                format!("{} trailing bytes", reader.remaining()),
            ));
        }
        Ok(Self { tags, entries })
    }

    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    pub fn entries(&self) -> &[InstallEntry] {
        &self.entries
    }

    /// Groups tag names by their numeric tag kind in manifest order.
    pub fn tags_by_kind(&self) -> BTreeMap<u16, Vec<&str>> {
        let mut groups: BTreeMap<u16, Vec<&str>> = BTreeMap::new();
        for tag in &self.tags {
            groups.entry(tag.kind).or_default().push(&tag.name);
        }
        groups
    }

    /// Iterates over all tags attached to entry `index`.
    pub fn tags_of(&self, index: usize) -> impl Iterator<Item = &Tag> {
        self.tags.iter().filter(move |tag| tag.contains(index))
    }

    /// Returns all entries matching `query` (e.g. `Windows` vs `OSX` + locale).
    pub fn wanted<'a>(&'a self, query: &TagQuery) -> impl Iterator<Item = &'a InstallEntry> {
        let wanted = query.select(&self.tags, self.entries.len());
        self.entries
            .iter()
            .enumerate()
            .filter(move |(index, _)| wanted.contains(*index))
            .map(|(_, entry)| entry)
    }

    /// Selects entries matching the requested tag names grouped by tag kind.
    pub fn select(&self, requested: &[&str]) -> Selection<'_> {
        let mut by_kind: BTreeMap<u16, Vec<&Tag>> = BTreeMap::new();
        let mut unknown = Vec::new();
        for name in requested {
            let mut matched_any = false;
            for tag in self.tags.iter().filter(|tag| tag.name == *name) {
                matched_any = true;
                by_kind.entry(tag.kind).or_default().push(tag);
            }
            if !matched_any {
                unknown.push((*name).to_owned());
            }
        }
        let entries = self
            .entries
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                by_kind
                    .values()
                    .all(|alternatives| alternatives.iter().any(|tag| tag.contains(*index)))
            })
            .map(|(_, entry)| entry)
            .collect();
        Selection { entries, unknown }
    }
}

pub(crate) fn read_tags(
    reader: &mut Reader<'_>,
    count: u16,
    entries: usize,
    what: &'static str,
) -> Result<Vec<Tag>> {
    let mask_len = entries.div_ceil(8);
    let mut tags = Vec::new();
    for _ in 0..count {
        let name = decode_utf8(reader.c_str()?, what, "tag name")?;
        let kind = reader.u16()?;
        let bits = reader.take(mask_len)?.to_vec();
        tags.push(Tag::new(name, kind, bits));
    }
    Ok(tags)
}

fn decode_utf8(bytes: &[u8], what: &'static str, part: &str) -> Result<String> {
    String::from_utf8(bytes.to_vec())
        .map_err(|_| Error::format(what, format!("{part} is not UTF-8")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::install_manifest;
    use crate::tags::{Arch, Platform};

    const PLATFORM: u16 = 1;
    const ARCH: u16 = 2;
    const LOCALE: u16 = 3;

    fn sample() -> Vec<u8> {
        let paths = [
            "Game.exe",                     // 0 Windows x86_64
            "Game32.exe",                   // 1 Windows x86_32
            "Game.app/Contents/MacOS/Game", // 2 OSX x86_64 + arm64
            "Data/enUS/speech.dat",         // 3 enUS
            "Data/ptBR/speech.dat",         // 4 ptBR
            "Data\\shared.dat",             // 5 shared
            "Launcher.exe",                 // 6 Windows any arch
            "Data/enUS/text.dat",           // 7 enUS
            "Data/frFR/text.dat",           // 8 frFR
            "Readme.txt",                   // 9 shared
        ];
        let entries: Vec<(&str, Key, u32)> = paths
            .iter()
            .enumerate()
            .map(|(i, path)| (*path, Key::md5(path.as_bytes()), (i as u32 + 1) * 100))
            .collect();
        let shared: &[usize] = &[3, 4, 5, 7, 8, 9];
        let windows: Vec<usize> = [0, 1, 6].iter().chain(shared).copied().collect();
        let osx: Vec<usize> = [2].iter().chain(shared).copied().collect();
        let x64: Vec<usize> = [0, 2, 6].iter().chain(shared).copied().collect();
        let arm64: Vec<usize> = [2].iter().chain(shared).copied().collect();
        let x86: Vec<usize> = [1, 6].iter().chain(shared).copied().collect();
        let no_locale: &[usize] = &[0, 1, 2, 5, 6, 9];
        let en: Vec<usize> = [3, 7].iter().chain(no_locale).copied().collect();
        let pt: Vec<usize> = [4].iter().chain(no_locale).copied().collect();
        let fr: Vec<usize> = [8].iter().chain(no_locale).copied().collect();
        install_manifest(
            &[
                ("Windows", PLATFORM, &windows),
                ("OSX", PLATFORM, &osx),
                ("x86_64", ARCH, &x64),
                ("arm64", ARCH, &arm64),
                ("x86_32", ARCH, &x86),
                ("enUS", LOCALE, &en),
                ("ptBR", LOCALE, &pt),
                ("frFR", LOCALE, &fr),
            ],
            &entries,
        )
    }

    #[test]
    fn filters_windows_vs_osx_manifests() {
        let manifest = InstallManifest::parse(&sample()).unwrap();
        let win = manifest.select(&["Windows", "x86_64", "enUS"]);
        let win_paths: Vec<&str> = win.entries.iter().map(|e| e.raw_path()).collect();
        assert_eq!(
            win_paths,
            [
                "Game.exe",
                "Data/enUS/speech.dat",
                "Data\\shared.dat",
                "Launcher.exe",
                "Data/enUS/text.dat",
                "Readme.txt",
            ]
        );
        assert!(win.unknown.is_empty());

        let osx_query = TagQuery::for_platform(Platform::Osx, Arch::Arm64, None, "ptBR");
        let osx_paths: Vec<&str> = manifest.wanted(&osx_query).map(|e| e.raw_path()).collect();
        assert_eq!(
            osx_paths,
            [
                "Game.app/Contents/MacOS/Game",
                "Data/ptBR/speech.dat",
                "Data\\shared.dat",
                "Readme.txt",
            ]
        );
    }

    #[test]
    fn rejects_path_traversal_and_unsafe_paths() {
        assert_eq!(
            safe_relative_path("Data\\enUS/speech.dat").unwrap(),
            Path::new("Data/enUS/speech.dat")
        );
        assert_eq!(
            safe_relative_path("Game.app/Contents/MacOS/Game").unwrap(),
            Path::new("Game.app/Contents/MacOS/Game")
        );
        for bad in [
            "",
            "/etc/passwd",
            "\\Windows\\system32\\cmd.exe",
            "../escape",
            "Data/../../escape",
            "Data\\..\\escape",
            "C:\\game.exe",
            "C:game.exe",
            "Data/file:stream",
            "Data/\0x",
            "Data//double",
            "./Game.exe",
            "Data/",
            "..",
            ".",
        ] {
            assert!(
                matches!(safe_relative_path(bad), Err(Error::UnsafePath(_))),
                "expected UnsafePath for {bad:?}"
            );
        }
        let data = install_manifest(&[], &[("../evil.dll", Key::default(), 1)]);
        let manifest = InstallManifest::parse(&data).unwrap();
        assert!(matches!(
            manifest.entries()[0].relative_path(),
            Err(Error::UnsafePath(_))
        ));
    }

    #[test]
    fn rejects_truncation_trailing_bytes_and_bad_magic() {
        let data = sample();
        for len in 0..data.len() {
            assert!(InstallManifest::parse(&data[..len]).is_err());
        }
        let mut trailing = data.clone();
        trailing.push(0);
        assert!(InstallManifest::parse(&trailing).is_err());

        let mut bad_magic = data;
        bad_magic[0] = b'X';
        assert!(matches!(
            InstallManifest::parse(&bad_magic),
            Err(Error::Format { .. })
        ));
    }
}

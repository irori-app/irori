// SPDX-License-Identifier: GPL-3.0-or-later
//! TACT `DownloadManifest` (v1..v3) parser.

use crate::install;
use crate::key::Key;
use crate::reader::Reader;
use crate::tags::{Tag, TagQuery};
use crate::{Error, Result};

const WHAT: &str = "download manifest";

/// One encoded object listed in a [`DownloadManifest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadEntry {
    /// Encoding key of the BLTE object.
    pub key: Key,
    /// Encoded size in bytes.
    pub size: u64,
    /// Priority relative to base priority (lower values are needed sooner).
    pub priority: i8,
}

/// Parsed TACT download manifest (`DL` v1, v2, or v3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadManifest {
    tags: Vec<Tag>,
    entries: Vec<DownloadEntry>,
}

impl DownloadManifest {
    /// Parses a download manifest (`DL` v1..=v3).
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(data, WHAT);
        if reader.take(2)? != b"DL" {
            return Err(Error::format(WHAT, "bad magic"));
        }
        let version = reader.u8()?;
        if !(1..=3).contains(&version) {
            return Err(Error::unsupported(
                "download manifest version",
                version.to_string(),
            ));
        }
        let key_size = reader.u8()?;
        if key_size != 16 {
            return Err(Error::unsupported(
                "download manifest key size",
                key_size.to_string(),
            ));
        }
        let checksum_len = if reader.u8()? != 0 { 4 } else { 0 };
        let entry_count = reader.u32()? as usize;
        let tag_count = reader.u16()?;
        let flag_len = if version >= 2 {
            usize::from(reader.u8()?)
        } else {
            0
        };
        let base_priority = if version >= 3 {
            let base = reader.u8()? as i8;
            reader.take(3)?;
            base
        } else {
            0
        };

        let mut entries = Vec::with_capacity(entry_count.min(reader.remaining() / 22));
        for _ in 0..entry_count {
            let key = reader.key()?;
            let size = reader.be::<5>()?;
            let priority = (reader.u8()? as i8).saturating_sub(base_priority);
            reader.take(checksum_len + flag_len)?;
            entries.push(DownloadEntry {
                key,
                size,
                priority,
            });
        }
        let tags = install::read_tags(&mut reader, tag_count, entry_count, WHAT)?;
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

    pub fn entries(&self) -> &[DownloadEntry] {
        &self.entries
    }

    /// Returns the entries matching `query`.
    pub fn wanted<'a>(&'a self, query: &TagQuery) -> impl Iterator<Item = &'a DownloadEntry> {
        let wanted = query.select(&self.tags, self.entries.len());
        self.entries
            .iter()
            .enumerate()
            .filter(move |(index, _)| wanted.contains(*index))
            .map(|(_, entry)| entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::download_manifest;

    fn sample(version: u8) -> Vec<u8> {
        let key = |name: &str| Key::md5(name.as_bytes());
        let entries = [
            (key("a"), 5_000_000_000, 0),
            (key("b"), 2, 2),
            (key("c"), 3, -1),
        ];
        download_manifest(
            version,
            &entries,
            &[("Windows", 1, &[0, 2]), ("OSX", 1, &[1])],
        )
    }

    #[test]
    fn parses_versions_1_through_3_and_filters_tags() {
        for version in 1..=3 {
            let manifest = DownloadManifest::parse(&sample(version)).unwrap();
            let read: Vec<_> = manifest
                .entries()
                .iter()
                .map(|e| (e.size, e.priority))
                .collect();
            let base = i8::from(version == 3);
            assert_eq!(read, [(5_000_000_000, base), (2, 2 + base), (3, base - 1)]);

            let win: Vec<u64> = manifest
                .wanted(&TagQuery::parse("Windows enUS?"))
                .map(|e| e.size)
                .collect();
            assert_eq!(win, [5_000_000_000, 3]);

            let osx: Vec<u64> = manifest
                .wanted(&TagQuery::parse("OSX enUS?"))
                .map(|e| e.size)
                .collect();
            assert_eq!(osx, [2]);
        }
    }

    #[test]
    fn rejects_truncation_and_unknown_versions() {
        let whole = sample(3);
        for len in 0..whole.len() {
            assert!(DownloadManifest::parse(&whole[..len]).is_err());
        }
        let mut unsupported = whole;
        unsupported[2] = 4;
        assert!(matches!(
            DownloadManifest::parse(&unsupported),
            Err(Error::Unsupported { .. })
        ));
    }
}

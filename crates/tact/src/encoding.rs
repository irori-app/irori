// SPDX-License-Identifier: GPL-3.0-or-later
//! TACT encoding table parser mapping Content Key -> Encoding Key(s) and decoded size.

use crate::key::Key;
use crate::reader::Reader;
use crate::{Error, Result};

const WHAT: &str = "encoding table";

#[derive(Debug, Clone, Copy)]
struct Record {
    content_key: Key,
    size: u64,
    first_ekey: usize,
    ekey_count: u8,
}

/// Parsed TACT encoding table (`EN` v1).
#[derive(Debug, Clone)]
pub struct EncodingTable {
    records: Vec<Record>,
    ekeys: Vec<Key>,
}

/// One content key and its corresponding encoding key(s).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodingEntry<'a> {
    pub content_key: Key,
    /// Decoded size in bytes.
    pub size: u64,
    /// Available encoding keys for this content key.
    pub encoding_keys: &'a [Key],
}

impl EncodingTable {
    /// Parses and validates an encoding table, checking every page's MD5 and
    /// verifying ascending content-key order.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(data, WHAT);
        if reader.take(2)? != b"EN" {
            return Err(Error::format(WHAT, "bad magic"));
        }
        let version = reader.u8()?;
        if version != 1 {
            return Err(Error::unsupported(
                "encoding table version",
                version.to_string(),
            ));
        }
        let ckey_size = reader.u8()?;
        let ekey_size = reader.u8()?;
        if ckey_size != 16 || ekey_size != 16 {
            return Err(Error::unsupported(
                "encoding table key size",
                format!("content {ckey_size}, encoding {ekey_size} (only 16 is supported)"),
            ));
        }
        let ce_page_size = usize::from(reader.u16()?) * 1024;
        let spec_page_size = usize::from(reader.u16()?) * 1024;
        let ce_page_count = reader.u32()? as usize;
        let spec_page_count = reader.u32()? as usize;
        let flags = reader.u8()?;
        if flags != 0 {
            return Err(Error::unsupported(
                "encoding table flags",
                format!("0x{flags:02x}"),
            ));
        }
        let espec_size = reader.u32()? as usize;
        if ce_page_size == 0 && ce_page_count > 0 {
            return Err(Error::format(WHAT, "zero page size"));
        }

        reader.take(espec_size)?;

        let index_len = ce_page_count
            .checked_mul(32)
            .ok_or_else(|| Error::format(WHAT, "page count overflows"))?;
        let mut index = Reader::new(reader.take(index_len)?, WHAT);
        let pages_len = ce_page_count
            .checked_mul(ce_page_size)
            .ok_or_else(|| Error::format(WHAT, "page table size overflows"))?;
        if pages_len > reader.remaining() {
            return Err(Error::format(WHAT, "truncated content-key pages"));
        }

        let (records, ekeys) =
            parse_ce_pages(&mut reader, &mut index, ce_page_count, ce_page_size)?;

        let spec_len = spec_page_count
            .checked_mul(32)
            .and_then(|idx_bytes| {
                spec_page_count
                    .checked_mul(spec_page_size)
                    .and_then(|pages| pages.checked_add(idx_bytes))
            })
            .ok_or_else(|| Error::format(WHAT, "spec table size overflows"))?;
        reader.take(spec_len)?;

        Ok(Self { records, ekeys })
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Binary-searches for `content_key`.
    pub fn lookup(&self, content_key: &Key) -> Option<EncodingEntry<'_>> {
        let index = self
            .records
            .binary_search_by(|record| record.content_key.cmp(content_key))
            .ok()?;
        let record = self.records.get(index)?;
        Some(self.entry(record))
    }

    /// Resolves `content_key` or returns [`Error::NotInEncoding`].
    pub fn require(&self, content_key: &Key) -> Result<EncodingEntry<'_>> {
        self.lookup(content_key)
            .ok_or_else(|| Error::NotInEncoding(content_key.to_hex()))
    }

    /// Iterates over all entries in ascending content-key order.
    pub fn entries(&self) -> impl Iterator<Item = EncodingEntry<'_>> {
        self.records.iter().map(|record| self.entry(record))
    }

    fn entry(&self, record: &Record) -> EncodingEntry<'_> {
        let end = record
            .first_ekey
            .saturating_add(usize::from(record.ekey_count));
        let encoding_keys = self.ekeys.get(record.first_ekey..end).unwrap_or_default();
        EncodingEntry {
            content_key: record.content_key,
            size: record.size,
            encoding_keys,
        }
    }
}

fn parse_ce_pages(
    reader: &mut Reader<'_>,
    index: &mut Reader<'_>,
    ce_page_count: usize,
    ce_page_size: usize,
) -> Result<(Vec<Record>, Vec<Key>)> {
    let mut records: Vec<Record> = Vec::new();
    let mut ekeys: Vec<Key> = Vec::new();

    for page_number in 0..ce_page_count {
        let first_key = index.key()?;
        let checksum = index.key()?;
        let page = reader.take(ce_page_size)?;
        checksum.verify(format!("encoding table page {page_number}"), page)?;

        let mut entries = Reader::new(page, WHAT);
        let mut first_in_page = true;
        while entries.remaining() > 0 {
            let key_count = entries.u8()?;
            if key_count == 0 {
                break;
            }
            let size = entries.be::<5>()?;
            let content_key = entries.key()?;
            if first_in_page && content_key != first_key {
                return Err(Error::format(
                    WHAT,
                    format!("page {page_number} starts with {content_key}, index says {first_key}"),
                ));
            }
            first_in_page = false;
            if records
                .last()
                .is_some_and(|last| last.content_key >= content_key)
            {
                return Err(Error::format(
                    WHAT,
                    "content keys are not in ascending order",
                ));
            }
            let first_ekey = ekeys.len();
            for _ in 0..key_count {
                ekeys.push(entries.key()?);
            }
            records.push(Record {
                content_key,
                size,
                first_ekey,
                ekey_count: key_count,
            });
        }
    }

    Ok((records, ekeys))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::encoding_table;

    fn key(n: u32) -> Key {
        Key::md5(&n.to_be_bytes())
    }

    fn entries() -> Vec<(Key, u64, Vec<Key>)> {
        (0..40u32)
            .map(|n| {
                let ekeys = if n == 7 {
                    vec![key(1000 + n), key(2000 + n)]
                } else {
                    vec![key(1000 + n)]
                };
                (key(n), u64::from(n) * 1_000_000_007, ekeys)
            })
            .collect()
    }

    #[test]
    fn parses_multi_page_table_and_looks_up() {
        let data = encoding_table(&entries());
        let table = EncodingTable::parse(&data).unwrap();
        assert_eq!(table.len(), 40);
        for (ckey, size, ekeys) in entries() {
            let entry = table.lookup(&ckey).unwrap();
            assert_eq!(entry.size, size);
            assert_eq!(entry.encoding_keys, ekeys.as_slice());
        }
        assert!(table.lookup(&key(99)).is_none());
        assert!(matches!(
            table.require(&key(99)),
            Err(Error::NotInEncoding(_))
        ));
    }

    #[test]
    fn rejects_corrupted_page_md5_and_truncation() {
        let mut data = encoding_table(&entries());
        data[22 + 4 + 64 + 10] ^= 1;
        assert!(matches!(
            EncodingTable::parse(&data),
            Err(Error::Integrity { .. })
        ));

        let good = encoding_table(&entries());
        for len in 0..good.len() {
            assert!(EncodingTable::parse(&good[..len]).is_err());
        }
    }
}

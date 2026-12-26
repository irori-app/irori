//! Read-only BoltDB / bbolt v2 database parser.
//!
//! TapTap PC stores its local client state in `taptap.db`, a Go `bbolt`
//! database. This module parses BoltDB files directly from a byte slice with
//! zero external dependencies and zero `unsafe` code:
//!
//! * Validates meta pages 0 and 1 (`magic == 0xED0CDAED`, `version == 2`,
//!   power-of-two `page_size`, FNV-1a 64-bit checksum) and selects the valid
//!   meta page with the highest `txid`.
//! * Traverses branch (`0x01`) and leaf (`0x02`) pages with strict bounds
//!   checking, visited-page cycle detection, and bounded recursion depth so
//!   corrupt, cyclic, or truncated files return an error instead of panicking.
//! * Supports both regular page-backed sub-buckets and inline sub-buckets
//!   (`root == 0`, embedded leaf page immediately after the 16-byte bucket
//!   header).

use std::collections::HashSet;

use anyhow::{Context, bail};

const MAGIC: u32 = 0xED0C_DAED;
const VERSION: u32 = 2;

const PAGE_HEADER_SIZE: usize = 16;
const META_PAYLOAD_SIZE: usize = 64;
const META_HASHED_LEN: usize = 56;
const BUCKET_HEADER_SIZE: usize = 16;
const BRANCH_ELEM_SIZE: usize = 16;
const LEAF_ELEM_SIZE: usize = 16;

const BRANCH_PAGE_FLAG: u16 = 0x01;
const LEAF_PAGE_FLAG: u16 = 0x02;
const META_PAGE_FLAG: u16 = 0x04;
const BUCKET_LEAF_FLAG: u32 = 0x01;

const MIN_PAGE_SIZE: usize = 512;
const MAX_PAGE_SIZE: usize = 1024 * 1024;
const MAX_TREE_DEPTH: usize = 64;
const MAX_BUCKET_DEPTH: usize = 16;
const MAX_VISITED_PAGES: usize = 65_536;

/// Common OS page sizes probed for meta page 1 when meta page 0 is damaged.
const PROBE_PAGE_SIZES: &[usize] = &[4096, 8192, 16_384, 32_768, 65_536, 1024, 2048, 512];

/// Parsed header of one BoltDB meta page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Meta {
    page_size: usize,
    root_page: u64,
    txid: u64,
}

/// Location of a BoltDB bucket: either a B+tree root page or an inline leaf page.
#[derive(Debug, Clone, Copy)]
enum BucketNode<'a> {
    Page(u64),
    Inline(&'a [u8]),
}

/// One regular `(key, value)` pair read from a BoltDB bucket.
pub type Entry = (Vec<u8>, Vec<u8>);

/// A validated read-only view over a BoltDB / bbolt byte slice.
#[derive(Debug, Clone, Copy)]
pub struct Db<'a> {
    data: &'a [u8],
    page_size: usize,
    root_page: u64,
    total_pages: u64,
    txid: u64,
}

impl<'a> Db<'a> {
    /// Opens a BoltDB v2 file from raw bytes, selecting the valid meta page
    /// with the highest transaction id.
    pub fn open(data: &'a [u8]) -> anyhow::Result<Self> {
        let m0 = parse_meta(data, 0, 0);
        let m1 = match m0 {
            Some(meta0) => parse_meta(data, meta0.page_size, 1)
                .filter(|meta1| meta1.page_size == meta0.page_size),
            None => PROBE_PAGE_SIZES
                .iter()
                .copied()
                .find_map(|ps| parse_meta(data, ps, 1).filter(|m| m.page_size == ps)),
        };

        let meta = match (m0, m1) {
            (Some(a), Some(b)) => {
                if b.txid > a.txid {
                    b
                } else {
                    a
                }
            }
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => bail!("Not a valid BoltDB v2 database"),
        };

        let total_pages = (data.len() / meta.page_size) as u64;
        if meta.root_page < 2 || meta.root_page >= total_pages {
            bail!(
                "BoltDB root page {} is out of bounds (total pages: {total_pages})",
                meta.root_page
            );
        }

        Ok(Self {
            data,
            page_size: meta.page_size,
            root_page: meta.root_page,
            total_pages,
            txid: meta.txid,
        })
    }

    /// The active transaction id selected from the meta pages.
    pub fn txid(&self) -> u64 {
        self.txid
    }

    /// Returns all regular `(key, value)` entries in the bucket at `path`
    /// (excluding nested sub-buckets), or `Ok(None)` if any bucket along `path`
    /// does not exist.
    pub fn bucket(&self, path: &[&[u8]]) -> anyhow::Result<Option<Vec<Entry>>> {
        let Some(node) = self.resolve_bucket(path)? else {
            return Ok(None);
        };
        let mut entries = Vec::new();
        let mut visited = HashSet::new();
        let mut bytes_collected = 0usize;
        self.collect_entries(node, 0, &mut visited, &mut bytes_collected, &mut entries)?;
        Ok(Some(entries))
    }

    /// Returns the value of `key` inside the bucket at `path`, or `Ok(None)` if
    /// the bucket or key does not exist (or if `key` names a sub-bucket).
    pub fn get(&self, path: &[&[u8]], key: &[u8]) -> anyhow::Result<Option<Vec<u8>>> {
        let Some(node) = self.resolve_bucket(path)? else {
            return Ok(None);
        };
        let mut visited = HashSet::new();
        let Some((flags, value)) = self.find_entry(node, key, 0, &mut visited)? else {
            return Ok(None);
        };
        if flags & BUCKET_LEAF_FLAG != 0 {
            return Ok(None);
        }
        Ok(Some(value.to_vec()))
    }

    fn resolve_bucket(&self, path: &[&[u8]]) -> anyhow::Result<Option<BucketNode<'a>>> {
        if path.len() > MAX_BUCKET_DEPTH {
            bail!("BoltDB bucket nesting exceeds limit ({MAX_BUCKET_DEPTH})");
        }
        let mut current = BucketNode::Page(self.root_page);
        for name in path {
            let mut visited = HashSet::new();
            let Some((flags, val)) = self.find_entry(current, name, 0, &mut visited)? else {
                return Ok(None);
            };
            if flags & BUCKET_LEAF_FLAG == 0 {
                return Ok(None);
            }
            let sub_root = read_u64_le(val, 0).context("Truncated BoltDB sub-bucket header")?;
            let _seq = read_u64_le(val, 8).context("Truncated BoltDB sub-bucket header")?;
            current = if sub_root == 0 {
                let inline = val
                    .get(BUCKET_HEADER_SIZE..)
                    .context("Truncated BoltDB inline sub-bucket")?;
                BucketNode::Inline(inline)
            } else {
                if sub_root < 2 || sub_root >= self.total_pages {
                    bail!("BoltDB sub-bucket root page {sub_root} is out of bounds");
                }
                BucketNode::Page(sub_root)
            };
        }
        Ok(Some(current))
    }

    fn page_slice(&self, pgid: u64) -> anyhow::Result<&'a [u8]> {
        if pgid < 2 || pgid >= self.total_pages {
            bail!("BoltDB page {pgid} is out of bounds");
        }
        let pg = usize::try_from(pgid).context("BoltDB page id overflow")?;
        let start = pg
            .checked_mul(self.page_size)
            .context("BoltDB page offset overflow")?;
        let header = self
            .data
            .get(start..start.checked_add(PAGE_HEADER_SIZE).context("overflow")?)
            .context("Truncated BoltDB page header")?;
        let overflow = read_u32_le(header, 12).context("Truncated BoltDB page header")?;
        let pages = 1usize
            .checked_add(overflow as usize)
            .context("BoltDB overflow page count overflow")?;
        let span = pages
            .checked_mul(self.page_size)
            .context("BoltDB page span overflow")?;
        let end = start
            .checked_add(span)
            .context("BoltDB page end offset overflow")?;
        self.data
            .get(start..end)
            .with_context(|| format!("BoltDB page {pgid} (overflow {overflow}) is truncated"))
    }

    fn find_entry(
        &self,
        node: BucketNode<'a>,
        target: &[u8],
        depth: usize,
        visited: &mut HashSet<u64>,
    ) -> anyhow::Result<Option<(u32, &'a [u8])>> {
        if depth >= MAX_TREE_DEPTH {
            bail!("BoltDB B+tree depth exceeds limit ({MAX_TREE_DEPTH})");
        }
        let page = match node {
            BucketNode::Page(pgid) => {
                if visited.len() >= MAX_VISITED_PAGES {
                    bail!("BoltDB page visit limit exceeded");
                }
                if !visited.insert(pgid) {
                    bail!("Cycle detected in BoltDB B+tree at page {pgid}");
                }
                self.page_slice(pgid)?
            }
            BucketNode::Inline(slice) => slice,
        };
        let (flags, count) = parse_page_header(page)?;
        if flags & LEAF_PAGE_FLAG != 0 {
            for idx in 0..count {
                let (elem_flags, key, value) = read_leaf_elem(page, count, idx)?;
                if key == target {
                    return Ok(Some((elem_flags, value)));
                }
            }
            return Ok(None);
        }
        if flags & BRANCH_PAGE_FLAG != 0 {
            if matches!(node, BucketNode::Inline(_)) {
                bail!("BoltDB inline sub-bucket cannot be a branch page");
            }
            if count == 0 {
                return Ok(None);
            }
            // Element 0 covers keys smaller than element 1's key. Find the
            // largest index `idx` in 0..count whose key <= target.
            let mut chosen = 0usize;
            for idx in 1..count {
                let (key, _) = read_branch_elem(page, count, idx)?;
                if key <= target {
                    chosen = idx;
                } else {
                    break;
                }
            }
            let (_, child_pgid) = read_branch_elem(page, count, chosen)?;
            return self.find_entry(BucketNode::Page(child_pgid), target, depth + 1, visited);
        }
        bail!("Unexpected BoltDB page flags {flags:#x}");
    }

    fn collect_entries(
        &self,
        node: BucketNode<'a>,
        depth: usize,
        visited: &mut HashSet<u64>,
        bytes_collected: &mut usize,
        out: &mut Vec<Entry>,
    ) -> anyhow::Result<()> {
        if depth >= MAX_TREE_DEPTH {
            bail!("BoltDB B+tree depth exceeds limit ({MAX_TREE_DEPTH})");
        }
        let page = match node {
            BucketNode::Page(pgid) => {
                if visited.len() >= MAX_VISITED_PAGES {
                    bail!("BoltDB page visit limit exceeded");
                }
                if !visited.insert(pgid) {
                    bail!("Cycle detected in BoltDB B+tree at page {pgid}");
                }
                self.page_slice(pgid)?
            }
            BucketNode::Inline(slice) => slice,
        };
        let (flags, count) = parse_page_header(page)?;
        if flags & LEAF_PAGE_FLAG != 0 {
            for idx in 0..count {
                let (elem_flags, key, value) = read_leaf_elem(page, count, idx)?;
                if elem_flags & BUCKET_LEAF_FLAG == 0 {
                    let next_total = bytes_collected
                        .checked_add(key.len())
                        .and_then(|n| n.checked_add(value.len()))
                        .context("BoltDB decoded byte count overflow")?;
                    if next_total > self.data.len() {
                        bail!("BoltDB decoded entries exceed database size (overlapping elements)");
                    }
                    *bytes_collected = next_total;
                    out.push((key.to_vec(), value.to_vec()));
                }
            }
            return Ok(());
        }
        if flags & BRANCH_PAGE_FLAG != 0 {
            if matches!(node, BucketNode::Inline(_)) {
                bail!("BoltDB inline sub-bucket cannot be a branch page");
            }
            for idx in 0..count {
                let (_, child_pgid) = read_branch_elem(page, count, idx)?;
                self.collect_entries(
                    BucketNode::Page(child_pgid),
                    depth + 1,
                    visited,
                    bytes_collected,
                    out,
                )?;
            }
            return Ok(());
        }
        bail!("Unexpected BoltDB page flags {flags:#x}");
    }
}

fn parse_meta(data: &[u8], offset: usize, expected_pgid: u64) -> Option<Meta> {
    let end = offset.checked_add(PAGE_HEADER_SIZE + META_PAYLOAD_SIZE)?;
    let slice = data.get(offset..end)?;
    let page_id = read_u64_le(slice, 0)?;
    let flags = read_u16_le(slice, 8)?;
    if page_id != expected_pgid || flags & META_PAGE_FLAG == 0 {
        return None;
    }
    let meta = slice.get(PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + META_PAYLOAD_SIZE)?;
    let magic = read_u32_le(meta, 0)?;
    let version = read_u32_le(meta, 4)?;
    let page_size = usize::try_from(read_u32_le(meta, 8)?).ok()?;
    if magic != MAGIC
        || version != VERSION
        || !page_size.is_power_of_two()
        || !(MIN_PAGE_SIZE..=MAX_PAGE_SIZE).contains(&page_size)
    {
        return None;
    }
    let root_page = read_u64_le(meta, 16)?;
    let txid = read_u64_le(meta, 48)?;
    let checksum = read_u64_le(meta, 56)?;
    let computed = fnv1a_64(meta.get(..META_HASHED_LEN)?);
    if checksum != computed {
        return None;
    }
    let total_pages = (data.len() / page_size) as u64;
    if root_page < 2 || root_page >= total_pages {
        return None;
    }
    Some(Meta {
        page_size,
        root_page,
        txid,
    })
}

fn parse_page_header(page: &[u8]) -> anyhow::Result<(u16, usize)> {
    if page.len() < PAGE_HEADER_SIZE {
        bail!("Truncated BoltDB page header");
    }
    let flags = read_u16_le(page, 8).context("Truncated BoltDB page flags")?;
    let count = usize::from(read_u16_le(page, 10).context("Truncated BoltDB page count")?);
    Ok((flags, count))
}

fn read_branch_elem(page: &[u8], count: usize, idx: usize) -> anyhow::Result<(&[u8], u64)> {
    let data_floor = PAGE_HEADER_SIZE
        .checked_add(count.checked_mul(BRANCH_ELEM_SIZE).context("overflow")?)
        .context("overflow")?;
    let elem_off = PAGE_HEADER_SIZE
        .checked_add(idx.checked_mul(BRANCH_ELEM_SIZE).context("overflow")?)
        .context("overflow")?;
    let elem = page
        .get(elem_off..elem_off.checked_add(BRANCH_ELEM_SIZE).context("overflow")?)
        .context("Truncated BoltDB branch element")?;
    let pos = read_u32_le(elem, 0).context("branch pos")? as usize;
    let ksize = read_u32_le(elem, 4).context("branch ksize")? as usize;
    let pgid = read_u64_le(elem, 8).context("branch pgid")?;
    let key_start = elem_off.checked_add(pos).context("branch key offset")?;
    if key_start < data_floor {
        bail!("BoltDB branch key overlaps element table");
    }
    let key_end = key_start.checked_add(ksize).context("branch key end")?;
    let key = page
        .get(key_start..key_end)
        .context("BoltDB branch key out of bounds")?;
    Ok((key, pgid))
}

fn read_leaf_elem(page: &[u8], count: usize, idx: usize) -> anyhow::Result<(u32, &[u8], &[u8])> {
    let data_floor = PAGE_HEADER_SIZE
        .checked_add(count.checked_mul(LEAF_ELEM_SIZE).context("overflow")?)
        .context("overflow")?;
    let elem_off = PAGE_HEADER_SIZE
        .checked_add(idx.checked_mul(LEAF_ELEM_SIZE).context("overflow")?)
        .context("overflow")?;
    let elem = page
        .get(elem_off..elem_off.checked_add(LEAF_ELEM_SIZE).context("overflow")?)
        .context("Truncated BoltDB leaf element")?;
    let flags = read_u32_le(elem, 0).context("leaf flags")?;
    let pos = read_u32_le(elem, 4).context("leaf pos")? as usize;
    let ksize = read_u32_le(elem, 8).context("leaf ksize")? as usize;
    let vsize = read_u32_le(elem, 12).context("leaf vsize")? as usize;
    let key_start = elem_off.checked_add(pos).context("leaf key offset")?;
    if key_start < data_floor {
        bail!("BoltDB leaf entry overlaps element table");
    }
    let key_end = key_start.checked_add(ksize).context("leaf key end")?;
    let val_end = key_end.checked_add(vsize).context("leaf value end")?;
    let key = page
        .get(key_start..key_end)
        .context("BoltDB leaf key out of bounds")?;
    let value = page
        .get(key_end..val_end)
        .context("BoltDB leaf value out of bounds")?;
    Ok((flags, key, value))
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes(slice.try_into().ok()?))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(slice.try_into().ok()?))
}

fn read_u64_le(bytes: &[u8], offset: usize) -> Option<u64> {
    let slice = bytes.get(offset..offset.checked_add(8)?)?;
    Some(u64::from_le_bytes(slice.try_into().ok()?))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Synthetic BoltDB image builder for deterministic offline tests.
    pub(crate) struct Builder {
        page_size: usize,
        pages: Vec<Vec<u8>>,
    }

    impl Builder {
        pub(crate) fn new(page_size: usize) -> Self {
            Self {
                page_size,
                // Reserve page 0 and page 1 for meta pages.
                pages: vec![vec![0u8; page_size], vec![0u8; page_size]],
            }
        }

        pub(crate) fn write_meta(&mut self, slot: usize, root_page: u64, txid: u64) {
            let total_pages = self.pages.len() as u64;
            let page = &mut self.pages[slot];
            page.fill(0);
            page[0..8].copy_from_slice(&(slot as u64).to_le_bytes());
            page[8..10].copy_from_slice(&META_PAGE_FLAG.to_le_bytes());
            let meta = &mut page[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + META_PAYLOAD_SIZE];
            meta[0..4].copy_from_slice(&MAGIC.to_le_bytes());
            meta[4..8].copy_from_slice(&VERSION.to_le_bytes());
            meta[8..12].copy_from_slice(&(self.page_size as u32).to_le_bytes());
            meta[16..24].copy_from_slice(&root_page.to_le_bytes());
            meta[40..48].copy_from_slice(&total_pages.to_le_bytes());
            meta[48..56].copy_from_slice(&txid.to_le_bytes());
            let csum = fnv1a_64(&meta[..META_HASHED_LEN]);
            meta[56..64].copy_from_slice(&csum.to_le_bytes());
        }

        pub(crate) fn add_leaf_page(&mut self, entries: &[(u32, &[u8], &[u8])]) -> u64 {
            let pgid = self.pages.len() as u64;
            let needed = leaf_page_bytes(pgid, entries);
            let page_count = needed.len().div_ceil(self.page_size).max(1);
            let overflow = (page_count - 1) as u32;
            let mut buf = vec![0u8; page_count * self.page_size];
            buf[..needed.len()].copy_from_slice(&needed);
            buf[12..16].copy_from_slice(&overflow.to_le_bytes());
            for chunk in buf.chunks_exact(self.page_size) {
                self.pages.push(chunk.to_vec());
            }
            pgid
        }

        pub(crate) fn add_branch_page(&mut self, children: &[(&[u8], u64)]) -> u64 {
            let pgid = self.pages.len() as u64;
            let mut page = vec![0u8; self.page_size];
            page[0..8].copy_from_slice(&pgid.to_le_bytes());
            page[8..10].copy_from_slice(&BRANCH_PAGE_FLAG.to_le_bytes());
            page[10..12].copy_from_slice(&(children.len() as u16).to_le_bytes());
            let mut data_off = PAGE_HEADER_SIZE + children.len() * BRANCH_ELEM_SIZE;
            for (idx, (key, child_pgid)) in children.iter().enumerate() {
                let elem_off = PAGE_HEADER_SIZE + idx * BRANCH_ELEM_SIZE;
                let rel_pos = (data_off - elem_off) as u32;
                page[elem_off..elem_off + 4].copy_from_slice(&rel_pos.to_le_bytes());
                page[elem_off + 4..elem_off + 8].copy_from_slice(&(key.len() as u32).to_le_bytes());
                page[elem_off + 8..elem_off + 16].copy_from_slice(&child_pgid.to_le_bytes());
                page[data_off..data_off + key.len()].copy_from_slice(key);
                data_off += key.len();
            }
            self.pages.push(page);
            pgid
        }

        pub(crate) fn build(self) -> Vec<u8> {
            self.pages.into_iter().flatten().collect()
        }
    }

    pub(crate) fn page_bucket_value(root_page: u64) -> Vec<u8> {
        let mut v = vec![0u8; BUCKET_HEADER_SIZE];
        v[0..8].copy_from_slice(&root_page.to_le_bytes());
        v
    }

    pub(crate) fn inline_bucket_value(entries: &[(u32, &[u8], &[u8])]) -> Vec<u8> {
        let mut v = vec![0u8; BUCKET_HEADER_SIZE];
        v.extend_from_slice(&leaf_page_bytes(0, entries));
        v
    }

    fn leaf_page_bytes(pgid: u64, entries: &[(u32, &[u8], &[u8])]) -> Vec<u8> {
        let header_end = PAGE_HEADER_SIZE + entries.len() * LEAF_ELEM_SIZE;
        let payload_len: usize = entries.iter().map(|(_, k, v)| k.len() + v.len()).sum();
        let mut buf = vec![0u8; header_end + payload_len];
        buf[0..8].copy_from_slice(&pgid.to_le_bytes());
        buf[8..10].copy_from_slice(&LEAF_PAGE_FLAG.to_le_bytes());
        buf[10..12].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        let mut data_off = header_end;
        for (idx, (flags, key, val)) in entries.iter().enumerate() {
            let elem_off = PAGE_HEADER_SIZE + idx * LEAF_ELEM_SIZE;
            let rel_pos = (data_off - elem_off) as u32;
            buf[elem_off..elem_off + 4].copy_from_slice(&flags.to_le_bytes());
            buf[elem_off + 4..elem_off + 8].copy_from_slice(&rel_pos.to_le_bytes());
            buf[elem_off + 8..elem_off + 12].copy_from_slice(&(key.len() as u32).to_le_bytes());
            buf[elem_off + 12..elem_off + 16].copy_from_slice(&(val.len() as u32).to_le_bytes());
            buf[data_off..data_off + key.len()].copy_from_slice(key);
            data_off += key.len();
            buf[data_off..data_off + val.len()].copy_from_slice(val);
            data_off += val.len();
        }
        buf
    }

    #[test]
    fn selects_highest_txid_meta_page_and_reads_nested_and_inline_buckets() {
        let mut b = Builder::new(4096);
        let old_game_leaf = b.add_leaf_page(&[(0, b"1", b"old")]);
        let old_root =
            b.add_leaf_page(&[(BUCKET_LEAF_FLAG, b"game", &page_bucket_value(old_game_leaf))]);

        // Multi-page branch + leaf tree for `game` bucket in txid 7.
        let leaf_a = b.add_leaf_page(&[(0, b"100", b"alpha"), (0, b"200", b"beta")]);
        let leaf_b = b.add_leaf_page(&[(0, b"300", b"gamma")]);
        let game_branch = b.add_branch_page(&[(b"100", leaf_a), (b"300", leaf_b)]);

        // Nested inline sub-bucket: `web` -> `default` -> `appInfo`.
        let default_inline =
            inline_bucket_value(&[(0, b"appInfo", br#"{"300":{"title":"Gamma"}}"#)]);
        let web_inline = inline_bucket_value(&[(BUCKET_LEAF_FLAG, b"default", &default_inline)]);

        let new_root = b.add_leaf_page(&[
            (BUCKET_LEAF_FLAG, b"game", &page_bucket_value(game_branch)),
            (BUCKET_LEAF_FLAG, b"web", &web_inline),
        ]);

        b.write_meta(0, old_root, 3);
        b.write_meta(1, new_root, 7);
        let raw = b.build();

        let db = Db::open(&raw).expect("open valid db");
        assert_eq!(db.txid(), 7);

        let games = db.bucket(&[b"game"]).expect("bucket").expect("present");
        assert_eq!(
            games,
            vec![
                (b"100".to_vec(), b"alpha".to_vec()),
                (b"200".to_vec(), b"beta".to_vec()),
                (b"300".to_vec(), b"gamma".to_vec()),
            ]
        );
        assert_eq!(
            db.get(&[b"game"], b"300").expect("get"),
            Some(b"gamma".to_vec())
        );
        assert_eq!(
            db.get(&[b"web", b"default"], b"appInfo")
                .expect("get inline"),
            Some(br#"{"300":{"title":"Gamma"}}"#.to_vec())
        );
        assert_eq!(db.bucket(&[b"missing"]).expect("missing"), None);
        assert_eq!(
            db.get(&[b"web"], b"default")
                .expect("sub-bucket is not a value"),
            None
        );
    }

    #[test]
    fn falls_back_to_meta_page_1_when_meta_page_0_is_corrupt() {
        let mut b = Builder::new(4096);
        let leaf = b.add_leaf_page(&[(0, b"k", b"v")]);
        let root = b.add_leaf_page(&[(BUCKET_LEAF_FLAG, b"game", &page_bucket_value(leaf))]);
        b.write_meta(0, root, 10);
        b.write_meta(1, root, 9);
        let mut raw = b.build();
        // Corrupt checksum of meta page 0.
        raw[PAGE_HEADER_SIZE + 56] ^= 0xFF;

        let db = Db::open(&raw).expect("fall back to page 1");
        assert_eq!(db.txid(), 9);
        assert_eq!(db.get(&[b"game"], b"k").expect("get"), Some(b"v".to_vec()));
    }

    #[test]
    fn handles_multi_page_overflow_leaf_values() {
        let mut b = Builder::new(4096);
        let big = vec![b'x'; 6000];
        let leaf = b.add_leaf_page(&[(0, b"big", &big)]);
        let root = b.add_leaf_page(&[(BUCKET_LEAF_FLAG, b"game", &page_bucket_value(leaf))]);
        b.write_meta(0, root, 2);
        let raw = b.build();

        let db = Db::open(&raw).expect("open overflow db");
        assert_eq!(db.get(&[b"game"], b"big").expect("get"), Some(big));
    }

    #[test]
    fn rejects_corrupt_truncated_and_cyclic_inputs_without_panicking() {
        assert!(Db::open(&[]).is_err());
        assert!(Db::open(&[0u8; 64]).is_err());
        assert!(Db::open(&[0xFFu8; 8192]).is_err());

        // Cyclic branch pointing back to itself.
        let mut b = Builder::new(4096);
        let self_pgid = 2u64;
        let branch = b.add_branch_page(&[(b"a", self_pgid)]);
        assert_eq!(branch, self_pgid);
        let root = b.add_leaf_page(&[(BUCKET_LEAF_FLAG, b"game", &page_bucket_value(branch))]);
        b.write_meta(0, root, 1);
        let raw = b.build();
        let db = Db::open(&raw).expect("meta is valid");
        assert!(db.bucket(&[b"game"]).is_err(), "cycle must fail");
        assert!(db.get(&[b"game"], b"a").is_err(), "cycle search must fail");

        // Truncated leaf element offset/size out of page bounds.
        let mut b2 = Builder::new(4096);
        let leaf = b2.add_leaf_page(&[(0, b"a", b"b")]);
        let root2 = b2.add_leaf_page(&[(BUCKET_LEAF_FLAG, b"game", &page_bucket_value(leaf))]);
        b2.write_meta(0, root2, 1);
        let mut raw2 = b2.build();
        let leaf_start = (leaf as usize) * 4096;
        // Set vsize to u32::MAX on leaf element 0.
        raw2[leaf_start + PAGE_HEADER_SIZE + 12..leaf_start + PAGE_HEADER_SIZE + 16]
            .copy_from_slice(&u32::MAX.to_le_bytes());
        let db2 = Db::open(&raw2).expect("meta valid");
        assert!(db2.bucket(&[b"game"]).is_err());

        // Truncated file cutting off root page.
        assert!(Db::open(&raw2[..4096 * 2]).is_err());

        // Leaf element pointing inside the element table is rejected.
        let mut b3 = Builder::new(4096);
        let leaf3 = b3.add_leaf_page(&[(0, b"a", b"b"), (0, b"c", b"d")]);
        let root3 = b3.add_leaf_page(&[(BUCKET_LEAF_FLAG, b"game", &page_bucket_value(leaf3))]);
        b3.write_meta(0, root3, 1);
        let mut raw3 = b3.build();
        let leaf3_start = (leaf3 as usize) * 4096;
        // Set pos = 0 on element 0 so key_start == 16 < data_floor (16 + 2*16 = 48).
        raw3[leaf3_start + PAGE_HEADER_SIZE + 4..leaf3_start + PAGE_HEADER_SIZE + 8]
            .copy_from_slice(&0u32.to_le_bytes());
        let db3 = Db::open(&raw3).expect("meta valid");
        assert!(db3.bucket(&[b"game"]).is_err());

        // Overlapping leaf elements amplifying a 16 KiB DB past file size are rejected.
        let mut b4 = Builder::new(4096);
        let filler = vec![b'z'; 3000];
        let leaf4 = b4.add_leaf_page(&[(0, b"k", &filler)]);
        let root4 = b4.add_leaf_page(&[(BUCKET_LEAF_FLAG, b"game", &page_bucket_value(leaf4))]);
        b4.write_meta(0, root4, 1);
        let mut raw4 = b4.build();
        let leaf4_start = (leaf4 as usize) * 4096;
        // Rewrite leaf4 to have 10 elements all pointing at the same 3000-byte payload
        // (10 * 3000 = 30,000 > raw4.len() == 16,384).
        let overlap_count: u16 = 10;
        let data_off = PAGE_HEADER_SIZE + usize::from(overlap_count) * LEAF_ELEM_SIZE;
        raw4[leaf4_start + 10..leaf4_start + 12].copy_from_slice(&overlap_count.to_le_bytes());
        for i in 0..usize::from(overlap_count) {
            let elem_off = PAGE_HEADER_SIZE + i * LEAF_ELEM_SIZE;
            let rel_pos = (data_off - elem_off) as u32;
            let base = leaf4_start + elem_off;
            raw4[base..base + 4].copy_from_slice(&0u32.to_le_bytes());
            raw4[base + 4..base + 8].copy_from_slice(&rel_pos.to_le_bytes());
            raw4[base + 8..base + 12].copy_from_slice(&1u32.to_le_bytes());
            raw4[base + 12..base + 16].copy_from_slice(&3000u32.to_le_bytes());
        }
        let db4 = Db::open(&raw4).expect("meta valid");
        let err = db4
            .bucket(&[b"game"])
            .expect_err("overlapping amplification must fail");
        assert!(format!("{err:#}").contains("overlapping"), "{err:#}");
    }
}

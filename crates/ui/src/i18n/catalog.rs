//! Key-split Zstandard catalog decoding and compact in-memory lookup table.

use std::borrow::Cow;
use std::collections::HashMap;

/// RFC 8878 Zstandard frame magic bytes (cannot start valid UTF-8 JSON).
pub(crate) const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

/// Magic prefix of a shared sorted key table emitted by crate `build.rs` scripts.
const KEYS_MAGIC: &[u8; 4] = b"IRK1";

/// Magic prefix of a per-locale value table aligned with `KEYS_MAGIC`.
const VALS_MAGIC: &[u8; 4] = b"IRV1";

/// Sentinel value indicating a key is absent from a non-English locale.
const ABSENT_SENTINEL: &str = "\x01";

/// Embedded translation catalogs of one crate or the consolidated workspace bundle.
///
/// Production crates share one consolidated Zstandard-compressed key table
/// (`keys`) and 19 per-locale Zstandard-compressed value tables (`locales`)
/// built by `crates/ui/build.rs`, optionally narrowed to one crate namespace
/// via `prefix`. Unit tests may leave `keys: None` and supply raw or
/// Zstandard-compressed JSON in `locales`.
#[derive(Clone, Copy)]
pub struct Catalogs {
    /// Shared sorted key table (`IRK1`, Zstandard-compressed), or `None` for
    /// standalone JSON catalogs.
    pub keys: Option<&'static [u8]>,
    /// `(language code, payload bytes)` pairs, English first.
    pub locales: &'static [(&'static str, &'static [u8])],
    /// Optional key namespace prefix (e.g. `"library."`) to expose only one
    /// crate's entries from the consolidated bundle.
    pub prefix: Option<&'static str>,
}

impl Catalogs {
    /// Wrap standalone JSON `(code, bytes)` catalogs (used in unit tests).
    pub const fn json(locales: &'static [(&'static str, &'static [u8])]) -> Self {
        Self {
            keys: None,
            locales,
            prefix: None,
        }
    }

    /// Return a view of this bundle restricted to keys starting with `prefix`.
    pub const fn scoped(self, prefix: &'static str) -> Self {
        Self {
            prefix: Some(prefix),
            ..self
        }
    }

    /// Decode a single locale payload belonging to this bundle into a `HashMap`.
    pub fn decode_locale(&self, raw: &[u8]) -> Result<HashMap<String, String>, String> {
        let mut map = match self.keys {
            Some(keys_raw) => decode_split_catalog(keys_raw, raw)?,
            None => decode_catalog(raw)?,
        };
        if let Some(prefix) = self.prefix {
            map.retain(|k, _| k.starts_with(prefix));
        }
        Ok(map)
    }

    /// Find and decode the catalog for `code` into a `HashMap` (primarily for tests).
    pub fn decode(&self, code: &str) -> Result<HashMap<String, String>, String> {
        let (_, raw) = self
            .locales
            .iter()
            .find(|(c, _)| *c == code)
            .ok_or_else(|| format!("missing catalog for {code}"))?;
        self.decode_locale(raw)
    }

    /// Decode the catalog for `code` into a compact flat lookup table, logging
    /// and returning an empty catalog if decoding fails.
    pub fn decode_compact(&self, code: &str) -> CompactCatalog {
        CompactCatalog::from_sources(&[*self], code)
    }

    pub(crate) fn same_backing(&self, other: &Self) -> bool {
        let same_keys = match (self.keys, other.keys) {
            (Some(a), Some(b)) => std::ptr::eq(a.as_ptr(), b.as_ptr()) && a.len() == b.len(),
            (None, None) => true,
            _ => false,
        };
        same_keys
            && std::ptr::eq(self.locales.as_ptr(), other.locales.as_ptr())
            && self.locales.len() == other.locales.len()
    }
}

/// Compact read-only translation table backed by a single UTF-8 string arena
/// and a sorted index of `(key_off, key_len, val_off, val_len)` spans.
///
/// Lookup is `O(log n)` binary search over two heap allocations total instead
/// of a `HashMap` bucket table plus two `String` allocations per key.
#[derive(Default)]
pub struct CompactCatalog {
    arena: Box<str>,
    entries: Box<[(u32, u32, u32, u32)]>,
}

impl CompactCatalog {
    /// Look up `key` in `O(log n)` time.
    pub fn get(&self, key: &str) -> Option<&str> {
        let idx = self
            .entries
            .binary_search_by(|&(k_off, k_len, _, _)| slice_str(&self.arena, k_off, k_len).cmp(key))
            .ok()?;
        let &(_, _, v_off, v_len) = self.entries.get(idx)?;
        Some(slice_str(&self.arena, v_off, v_len))
    }

    /// Whether the catalog contains no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of entries in the catalog.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether `key` is present in the catalog.
    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Iterate over all `(key, value)` pairs in sorted key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|&(k_off, k_len, v_off, v_len)| {
            (
                slice_str(&self.arena, k_off, k_len),
                slice_str(&self.arena, v_off, v_len),
            )
        })
    }

    /// Build one flat catalog by merging `code` across all `sources` (later
    /// sources win on duplicate keys, matching `HashMap::extend`).
    pub(crate) fn from_sources(sources: &[Catalogs], code: &str) -> Self {
        let mut builder = CompactCatalogBuilder::default();
        let mut i = 0;
        while let Some(source) = sources.get(i) {
            if let Some(keys_raw) = source.keys {
                let mut end = i + 1;
                while let Some(next) = sources.get(end) {
                    if !next.same_backing(source) {
                        break;
                    }
                    end += 1;
                }
                let group = sources.get(i..end).unwrap_or_default();
                let accept_all = group.iter().any(|s| s.prefix.is_none());
                for &(c, raw) in source.locales {
                    if c != code {
                        continue;
                    }
                    let res = for_each_split_entry(keys_raw, raw, |k, v| {
                        if accept_all
                            || group
                                .iter()
                                .any(|s| s.prefix.is_some_and(|p| k.starts_with(p)))
                        {
                            builder.push(k, v);
                        }
                    });
                    if let Err(e) = res {
                        tracing::error!("invalid translation catalog ({code}): {e}");
                    }
                }
                i = end;
            } else {
                for &(c, raw) in source.locales {
                    if c != code {
                        continue;
                    }
                    let res = decode_catalog(raw).map(|map| {
                        for (k, v) in map {
                            if source.prefix.is_none_or(|p| k.starts_with(p)) {
                                builder.push(&k, &v);
                            }
                        }
                    });
                    if let Err(e) = res {
                        tracing::error!("invalid translation catalog ({code}): {e}");
                    }
                }
                i += 1;
            }
        }
        builder.finish()
    }
}

#[derive(Default)]
struct CompactCatalogBuilder {
    arena: String,
    entries: Vec<(u32, u32, u32, u32)>,
}

impl CompactCatalogBuilder {
    fn push(&mut self, key: &str, val: &str) {
        let Ok(k_off) = u32::try_from(self.arena.len()) else {
            return;
        };
        let Ok(k_len) = u32::try_from(key.len()) else {
            return;
        };
        self.arena.push_str(key);
        let Ok(v_off) = u32::try_from(self.arena.len()) else {
            return;
        };
        let Ok(v_len) = u32::try_from(val.len()) else {
            return;
        };
        self.arena.push_str(val);
        self.entries.push((k_off, k_len, v_off, v_len));
    }

    fn finish(mut self) -> CompactCatalog {
        if self.entries.is_empty() {
            return CompactCatalog::default();
        }
        let arena = self.arena;
        // Stable sort preserves source order for duplicate keys so last-wins
        // matches `HashMap::extend`.
        self.entries
            .sort_by(|a, b| slice_str(&arena, a.0, a.1).cmp(slice_str(&arena, b.0, b.1)));
        let mut deduped: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(self.entries.len());
        for entry in self.entries {
            if let Some(last) = deduped.last_mut()
                && slice_str(&arena, last.0, last.1) == slice_str(&arena, entry.0, entry.1)
            {
                *last = entry;
            } else {
                deduped.push(entry);
            }
        }
        CompactCatalog {
            arena: arena.into_boxed_str(),
            entries: deduped.into_boxed_slice(),
        }
    }
}

fn slice_str(arena: &str, off: u32, len: u32) -> &str {
    let start = off as usize;
    let end = start.saturating_add(len as usize);
    arena.get(start..end).unwrap_or("")
}

fn decompress_if_zstd(raw: &[u8]) -> Result<Cow<'_, [u8]>, String> {
    if raw.starts_with(&ZSTD_MAGIC) {
        let decoded = zstd::stream::decode_all(raw).map_err(|e| format!("zstd decode: {e}"))?;
        Ok(Cow::Owned(decoded))
    } else {
        Ok(Cow::Borrowed(raw))
    }
}

/// Decompress (if Zstandard-framed) and parse a single standalone JSON catalog.
pub fn decode_catalog(raw: &[u8]) -> Result<HashMap<String, String>, String> {
    let bytes = decompress_if_zstd(raw)?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

/// Decompress and combine a key-split `(keys.zst, <code>.vals.zst)` catalog pair.
pub fn decode_split_catalog(
    keys_raw: &[u8],
    vals_raw: &[u8],
) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    for_each_split_entry(keys_raw, vals_raw, |k, v| {
        out.insert(k.to_string(), v.to_string());
    })?;
    Ok(out)
}

fn for_each_split_entry(
    keys_raw: &[u8],
    vals_raw: &[u8],
    mut visit: impl FnMut(&str, &str),
) -> Result<(), String> {
    let keys_buf = decompress_if_zstd(keys_raw)?;
    let vals_buf = decompress_if_zstd(vals_raw)?;

    let keys_body = keys_buf
        .strip_prefix(KEYS_MAGIC)
        .ok_or_else(|| "missing IRK1 key table header".to_string())?;
    let vals_body = vals_buf
        .strip_prefix(VALS_MAGIC)
        .ok_or_else(|| "missing IRV1 value table header".to_string())?;

    let keys_str =
        std::str::from_utf8(keys_body).map_err(|e| format!("key table invalid UTF-8: {e}"))?;
    let vals_str =
        std::str::from_utf8(vals_body).map_err(|e| format!("value table invalid UTF-8: {e}"))?;

    if keys_str.is_empty() {
        if vals_str.is_empty() {
            return Ok(());
        }
        return Err("non-empty value table for empty key table".to_string());
    }

    let vals_trimmed = vals_str
        .strip_suffix('\0')
        .ok_or_else(|| "value table missing trailing NUL".to_string())?;

    let mut val_iter = vals_trimmed.split('\0');
    for key in keys_str.split('\0') {
        let Some(val) = val_iter.next() else {
            return Err(format!("value table shorter than key table at {key}"));
        };
        if val != ABSENT_SENTINEL {
            visit(key, val);
        }
    }
    if val_iter.next().is_some() {
        return Err("value table longer than key table".to_string());
    }
    Ok(())
}

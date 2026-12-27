//! Key-split Zstandard catalog decoding and compact in-memory lookup table.

use std::borrow::Cow;
use std::collections::HashMap;

pub(crate) const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const KEYS_MAGIC: &[u8; 4] = b"IRK1";
const VALS_MAGIC: &[u8; 4] = b"IRV1";
const ABSENT_SENTINEL: &str = "\x01";
const SAME_AS_BASE_BYTE: u8 = 0x02;

/// Prefix parent locale matching `crates/ui/build.rs` (max chain depth 2).
fn parent_locale(code: &str) -> Option<&'static str> {
    match code {
        "en" => None,
        "pt_BR" | "es" => Some("pt"),
        "zh_Hant" => Some("zh_Hans"),
        "uk" => Some("ru"),
        _ => Some("en"),
    }
}

/// Embedded translation catalogs of one crate or the consolidated workspace bundle.
#[derive(Clone, Copy)]
pub struct Catalogs {
    /// Shared sorted key table (`IRK1`, Zstandard-compressed), or `None` for JSON.
    pub keys: Option<&'static [u8]>,
    /// `(language code, payload bytes)` pairs, English first.
    pub locales: &'static [(&'static str, &'static [u8])],
    /// Optional key namespace prefix (e.g. `"library."`) narrowing a shared bundle.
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
            Some(keys_raw) => {
                let vals =
                    match self.locales.iter().find(|(_, r)| {
                        std::ptr::eq(r.as_ptr(), raw.as_ptr()) && r.len() == raw.len()
                    }) {
                        Some(&(code, _)) => self.resolve_locale_vals(code)?,
                        None => decompress_if_zstd(raw, None)?,
                    };
                collect_split_entries(keys_raw, &vals)?
            }
            None => decode_catalog(raw)?,
        };
        if let Some(prefix) = self.prefix {
            map.retain(|k, _| k.starts_with(prefix));
        }
        Ok(map)
    }

    /// Find and decode the catalog for `code` into a `HashMap` (primarily for tests).
    pub fn decode(&self, code: &str) -> Result<HashMap<String, String>, String> {
        let (_, raw) = self.find_locale(code)?;
        self.decode_locale(raw)
    }

    /// Decode the catalog for `code` into a compact flat lookup table.
    pub fn decode_compact(&self, code: &str) -> CompactCatalog {
        CompactCatalog::from_sources(&[*self], code)
    }

    fn find_locale(&self, code: &str) -> Result<(&'static str, &'static [u8]), String> {
        self.locales
            .iter()
            .copied()
            .find(|(c, _)| *c == code)
            .ok_or_else(|| format!("missing catalog for {code}"))
    }

    /// Decompress and expand `code`'s value table via any raw-prefix parent
    /// (`en` -> `pt` -> `pt_BR`, etc.), dropping transient parent buffers on return.
    fn resolve_locale_vals(&self, code: &str) -> Result<Cow<'_, [u8]>, String> {
        let (_, raw) = self.find_locale(code)?;
        if let Some(parent) = parent_locale(code)
            && self.locales.iter().any(|(c, _)| *c == parent)
        {
            let parent_buf = self.resolve_locale_vals(parent)?;
            let delta = decompress_if_zstd(raw, Some(&parent_buf))?;
            return expand_same_as_base(delta, &parent_buf);
        }
        decompress_if_zstd(raw, None)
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

/// Compact read-only translation table backed by one UTF-8 arena and a sorted span index.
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
            .binary_search_by(|&(ko, kl, _, _)| slice_str(&self.arena, ko, kl).cmp(key))
            .ok()?;
        let &(_, _, vo, vl) = self.entries.get(idx)?;
        Some(slice_str(&self.arena, vo, vl))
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
        self.entries.iter().map(|&(ko, kl, vo, vl)| {
            (
                slice_str(&self.arena, ko, kl),
                slice_str(&self.arena, vo, vl),
            )
        })
    }

    /// Merge `code` across `sources` (later sources win on duplicate keys).
    pub(crate) fn from_sources(sources: &[Catalogs], code: &str) -> Self {
        let mut builder = CompactCatalogBuilder::default();
        let mut i = 0;
        while let Some(source) = sources.get(i) {
            if let Some(keys_raw) = source.keys {
                let mut end = i + 1;
                while sources.get(end).is_some_and(|n| n.same_backing(source)) {
                    end += 1;
                }
                let group = sources.get(i..end).unwrap_or_default();
                let accept_all = group.iter().any(|s| s.prefix.is_none());
                if source.locales.iter().any(|(c, _)| *c == code) {
                    let res = source.resolve_locale_vals(code).and_then(|vals| {
                        for_each_split_entry_bytes(keys_raw, &vals, |k, v| {
                            if accept_all
                                || group
                                    .iter()
                                    .any(|s| s.prefix.is_some_and(|p| k.starts_with(p)))
                            {
                                builder.push(k, v);
                            }
                        })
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
        let (Ok(ko), Ok(kl)) = (u32::try_from(self.arena.len()), u32::try_from(key.len())) else {
            return;
        };
        self.arena.push_str(key);
        let (Ok(vo), Ok(vl)) = (u32::try_from(self.arena.len()), u32::try_from(val.len())) else {
            return;
        };
        self.arena.push_str(val);
        self.entries.push((ko, kl, vo, vl));
    }

    fn finish(mut self) -> CompactCatalog {
        if self.entries.is_empty() {
            return CompactCatalog::default();
        }
        let arena = self.arena;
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
    arena
        .get(start..start.saturating_add(len as usize))
        .unwrap_or("")
}

fn decompress_if_zstd<'a>(raw: &'a [u8], prefix: Option<&[u8]>) -> Result<Cow<'a, [u8]>, String> {
    if !raw.starts_with(&ZSTD_MAGIC) {
        return Ok(Cow::Borrowed(raw));
    }
    let decoded = match prefix {
        Some(dict) => {
            let mut dec = zstd::bulk::Decompressor::with_dictionary(dict)
                .map_err(|e| format!("zstd dict: {e}"))?;
            let cap = zstd::bulk::Decompressor::upper_bound(raw).unwrap_or(2 * 1024 * 1024);
            dec.decompress(raw, cap)
                .map_err(|e| format!("zstd decode: {e}"))?
        }
        None => zstd::stream::decode_all(raw).map_err(|e| format!("zstd decode: {e}"))?,
    };
    Ok(Cow::Owned(decoded))
}

fn strip_vals_table(buf: &[u8]) -> Result<Option<&[u8]>, String> {
    let body = buf
        .strip_prefix(VALS_MAGIC)
        .ok_or_else(|| "missing IRV1 value table header".to_string())?;
    if body.is_empty() {
        return Ok(None);
    }
    body.strip_suffix(b"\0")
        .map(Some)
        .ok_or_else(|| "value table missing trailing NUL".to_string())
}

fn expand_same_as_base<'a>(delta: Cow<'a, [u8]>, parent: &[u8]) -> Result<Cow<'a, [u8]>, String> {
    if !delta.contains(&SAME_AS_BASE_BYTE) {
        return Ok(delta);
    }
    let Some(d_trim) = strip_vals_table(&delta)? else {
        return Ok(delta);
    };
    let Some(p_trim) = strip_vals_table(parent)? else {
        return Err("empty parent value table".to_string());
    };
    let mut out = Vec::with_capacity(d_trim.len().max(p_trim.len()) + VALS_MAGIC.len() + 1);
    out.extend_from_slice(VALS_MAGIC);
    let mut p_iter = p_trim.split(|&b| b == 0);
    for d in d_trim.split(|&b| b == 0) {
        let p = p_iter
            .next()
            .ok_or_else(|| "delta value table longer than parent".to_string())?;
        out.extend_from_slice(if d == [SAME_AS_BASE_BYTE] { p } else { d });
        out.push(0);
    }
    if p_iter.next().is_some() {
        return Err("delta value table shorter than parent".to_string());
    }
    Ok(Cow::Owned(out))
}

/// Decompress (if Zstandard-framed) and parse a single standalone JSON catalog.
pub fn decode_catalog(raw: &[u8]) -> Result<HashMap<String, String>, String> {
    let bytes = decompress_if_zstd(raw, None)?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

/// Decompress and combine a key-split `(keys.zst, <code>.vals.zst)` catalog pair.
pub fn decode_split_catalog(
    keys_raw: &[u8],
    vals_raw: &[u8],
) -> Result<HashMap<String, String>, String> {
    collect_split_entries(keys_raw, &decompress_if_zstd(vals_raw, None)?)
}

fn collect_split_entries(
    keys_raw: &[u8],
    vals_buf: &[u8],
) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    for_each_split_entry_bytes(keys_raw, vals_buf, |k, v| {
        out.insert(k.to_string(), v.to_string());
    })?;
    Ok(out)
}

fn for_each_split_entry_bytes(
    keys_raw: &[u8],
    vals_buf: &[u8],
    mut visit: impl FnMut(&str, &str),
) -> Result<(), String> {
    let keys_buf = decompress_if_zstd(keys_raw, None)?;
    let keys_body = keys_buf
        .strip_prefix(KEYS_MAGIC)
        .ok_or_else(|| "missing IRK1 key table header".to_string())?;
    let keys_str =
        std::str::from_utf8(keys_body).map_err(|e| format!("key table invalid UTF-8: {e}"))?;
    let Some(vals_bytes) = strip_vals_table(vals_buf)? else {
        return if keys_str.is_empty() {
            Ok(())
        } else {
            Err("empty value table for non-empty key table".to_string())
        };
    };
    if keys_str.is_empty() {
        return Err("non-empty value table for empty key table".to_string());
    }
    let vals_str =
        std::str::from_utf8(vals_bytes).map_err(|e| format!("value table invalid UTF-8: {e}"))?;
    let mut val_iter = vals_str.split('\0');
    for key in keys_str.split('\0') {
        let val = val_iter
            .next()
            .ok_or_else(|| format!("value table shorter than key table at {key}"))?;
        if val != ABSENT_SENTINEL {
            visit(key, val);
        }
    }
    if val_iter.next().is_some() {
        return Err("value table longer than key table".to_string());
    }
    Ok(())
}

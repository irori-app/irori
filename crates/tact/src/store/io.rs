// SPDX-License-Identifier: GPL-3.0-or-later
//! Portable filesystem helpers and on-disk state loader for the CASC data store.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use super::format::{
    ARCHIVE_SIZE, BUCKETS, ENTRY, Extent, HEADER, INDEX_ENTRIES, PREFIX, SHORT, ShortKey, Space,
    check_header, check_object, extent_of, index_size, is_prefix, parse_index, short_key,
};
use super::{Bucket, INDEX_WHAT, State};
use crate::{Error, Key, Result};

pub(crate) fn replace_file(temporary: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        fs::rename(temporary, destination)
    }
    #[cfg(not(unix))]
    {
        match fs::rename(temporary, destination) {
            Ok(()) => Ok(()),
            Err(_) if destination.exists() => {
                fs::remove_file(destination)?;
                fs::rename(temporary, destination)
            }
            Err(error) => Err(error),
        }
    }
}

pub(crate) fn storage(path: &Path, source: io::Error) -> Error {
    Error::Storage {
        path: path.to_owned(),
        source,
    }
}

pub(crate) fn archive_path(dir: &Path, archive: u16) -> PathBuf {
    dir.join(format!("data.{archive:03}"))
}

pub(crate) fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(source) if source.kind() != io::ErrorKind::NotFound => Err(storage(path, source)),
        _ => Ok(()),
    }
}

pub(crate) fn write_at(dir: &Path, at: Extent, bytes: &[u8]) -> Result<()> {
    let path = archive_path(dir, at.archive);
    OpenOptions::new()
        .write(true)
        .open(&path)
        .and_then(|mut file| {
            file.seek(SeekFrom::Start(u64::from(at.offset)))?;
            file.write_all(bytes)
        })
        .map_err(|source| storage(&path, source))
}

pub(crate) fn read_object(dir: &Path, key: &ShortKey, at: Extent) -> Result<Vec<u8>> {
    let path = archive_path(dir, at.archive);
    let mut header = [0u8; HEADER];
    let size = (at.size as usize).saturating_sub(HEADER);
    let mut blte_bytes = vec![0u8; size];
    File::open(&path)
        .and_then(|mut file| {
            file.seek(SeekFrom::Start(u64::from(at.offset)))?;
            file.read_exact(&mut header)?;
            file.read_exact(&mut blte_bytes)
        })
        .map_err(|source| storage(&path, source))?;
    if check_header(&header, key, at).is_none() {
        return Err(Error::format(
            "object in the local storage",
            "its header is damaged",
        ));
    }
    check_object(&blte_bytes, key)?;
    Ok(blte_bytes)
}

pub(crate) fn load(
    dir: &Path,
    versions: [u32; BUCKETS],
    sizes: &BTreeMap<u16, u64>,
) -> Result<State> {
    let mut used = 0u64;
    let mut extents = Vec::new();
    let mut buckets: [Bucket; BUCKETS] = Default::default();

    for (index, (bucket, version)) in buckets.iter_mut().zip(versions).enumerate() {
        if version == 0 {
            continue;
        }
        let path = dir.join(format!("{index:02x}{version:08x}.idx"));
        let bytes = fs::read(&path).map_err(|source| storage(&path, source))?;
        let mut entries = parse_index(&bytes, index).map_err(|detail| Error::DamagedIndex {
            path,
            what: INDEX_WHAT,
            detail,
        })?;
        let count = entries.len();
        entries.retain(|entry| {
            let at = extent_of(entry);
            let fits = at.size as usize >= HEADER && at.end() <= u64::from(ARCHIVE_SIZE);
            fits && sizes.get(&at.archive).is_some_and(|size| at.end() <= *size)
        });
        for entry in &entries {
            let at = extent_of(entry);
            extents.push(at);
            if !is_prefix(at) {
                used = used.saturating_add(u64::from(at.size));
            }
        }
        let is_short = bytes.len() < index_size(INDEX_ENTRIES + count * ENTRY);
        let is_changed = entries.len() != count || is_short;
        *bucket = Bucket {
            version,
            entries: Arc::new(entries),
            is_changed,
            ..Bucket::default()
        };
    }

    let listed: BTreeSet<Extent> = extents
        .iter()
        .copied()
        .filter(|&at| is_prefix(at))
        .collect();
    for &archive in sizes.keys() {
        for (index, bucket) in buckets.iter_mut().enumerate() {
            let at = Extent {
                archive,
                offset: (index * HEADER) as u32,
                size: HEADER as u32,
            };
            if !listed.contains(&at)
                && let Some(key) = prefix_in(dir, at)
            {
                bucket.insert(short_key(&key), at);
                extents.push(at);
            }
        }
    }

    extents.sort_unstable();
    let mut space = Space::default();
    let mut extents = extents.into_iter().peekable();
    for &archive in sizes.keys() {
        let mut end = PREFIX;
        while let Some(at) = extents.next_if(|at| at.archive == archive) {
            if at.offset > end {
                space.add(Extent {
                    archive,
                    offset: end,
                    size: at.offset - end,
                });
            }
            end = end.max(at.offset + at.size);
        }
        space.add(Extent {
            archive,
            offset: end,
            size: ARCHIVE_SIZE - end,
        });
    }

    Ok(State {
        buckets,
        archives: sizes.keys().copied().collect(),
        space,
        released: Vec::new(),
        doomed: BTreeSet::new(),
        unsynced: BTreeSet::new(),
        writing: BTreeMap::new(),
        id: [0; 13],
        used,
    })
}

fn prefix_in(dir: &Path, at: Extent) -> Option<Key> {
    let mut header = [0u8; HEADER];
    let mut file = File::open(archive_path(dir, at.archive)).ok()?;
    file.seek(SeekFrom::Start(u64::from(at.offset))).ok()?;
    file.read_exact(&mut header).ok()?;
    let mut key = [0u8; SHORT];
    for (to, from) in key.iter_mut().zip(header[0..16].iter().rev()) {
        *to = *from;
    }
    check_header(&header, &key, at)
}

pub(crate) fn find_id(dir: &Path, state: &State) -> Option<[u8; 13]> {
    let archive = *state.archives.first()?;
    let full = prefix_in(
        dir,
        Extent {
            archive,
            offset: 0,
            size: HEADER as u32,
        },
    )?;
    let mut id = [0u8; 13];
    id.copy_from_slice(&full.0[3..16]);
    Some(id)
}

pub(crate) fn new_id(dir: &Path) -> [u8; 13] {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seed = Key::md5(format!("{now} {} {}", std::process::id(), dir.display()).as_bytes());
    let mut id = [0u8; 13];
    id.copy_from_slice(&seed.0[0..13]);
    id
}

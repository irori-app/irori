// SPDX-License-Identifier: GPL-3.0-or-later
//! Cross-platform local CASC data storage (`Data/data`, `data.NNN`, `.idx`)
//! and `.build.info` metadata management.

pub mod build_info;
mod format;
mod io;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;

pub use build_info::{BUILD_INFO, BuildInfo, BuildInfoRow};
pub use format::{ShortKey, short_key};

use format::{
    ARCHIVE_SIZE, ARCHIVES, BUCKETS, Entry, Extent, HEADER, PREFIX, Space, archive_name, bucket_of,
    encode_entry, extent_of, index_bytes, index_name, is_prefix, key_of, object_header, prefix_key,
};
pub(crate) use io::replace_file;
use io::{archive_path, find_id, load, new_id, read_object, remove_if_present, storage, write_at};

use crate::blte;
use crate::{Error, Key, Result};

const SHMEM: &str = "shmem";
const LOCK_FILE: &str = ".irori-casc.lock";
pub(crate) const INDEX_WHAT: &str = "index of the local storage";
const VERIFY_THREADS: usize = 8;

#[derive(Default)]
pub(crate) struct Bucket {
    pub(crate) version: u32,
    pub(crate) entries: Arc<Vec<Entry>>,
    pub(crate) fresh: BTreeMap<ShortKey, Extent>,
    pub(crate) is_changed: bool,
}

impl Bucket {
    fn find(&self, key: &ShortKey) -> Option<Extent> {
        if let Some(at) = self.fresh.get(key) {
            return Some(*at);
        }
        let found = self
            .entries
            .binary_search_by(|entry| entry[0..format::SHORT].cmp(&key[..]))
            .ok()?;
        self.entries.get(found).map(extent_of)
    }

    pub(crate) fn insert(&mut self, key: ShortKey, at: Extent) {
        self.fresh.insert(key, at);
        self.is_changed = true;
    }

    fn merge(&mut self) {
        if self.fresh.is_empty() {
            return;
        }
        let mut merged = Vec::with_capacity(self.entries.len() + self.fresh.len());
        let mut fresh = std::mem::take(&mut self.fresh).into_iter().peekable();
        for old in self.entries.iter() {
            while let Some((key, at)) = fresh.next_if(|(key, _)| key[..] < old[0..format::SHORT]) {
                merged.push(encode_entry(&key, at));
            }
            match fresh.next_if(|(key, _)| key[..] == old[0..format::SHORT]) {
                Some((key, at)) => merged.push(encode_entry(&key, at)),
                None => merged.push(*old),
            }
        }
        merged.extend(fresh.map(|(key, at)| encode_entry(&key, at)));
        self.entries = Arc::new(merged);
    }
}

pub(crate) struct State {
    pub(crate) buckets: [Bucket; BUCKETS],
    pub(crate) archives: BTreeSet<u16>,
    pub(crate) space: Space,
    pub(crate) released: Vec<Extent>,
    pub(crate) doomed: BTreeSet<u16>,
    pub(crate) unsynced: BTreeSet<u16>,
    pub(crate) writing: BTreeMap<u16, usize>,
    pub(crate) id: [u8; 13],
    pub(crate) used: u64,
}

impl State {
    fn written(&mut self, at: Extent) {
        if let Some(count) = self.writing.get_mut(&at.archive) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.writing.remove(&at.archive);
            }
        }
    }

    fn add(&mut self, key: &Key, at: Extent) {
        let short = short_key(key);
        let bucket = bucket_of(&short);
        if let Some(old) = self.buckets[bucket].find(&short) {
            self.used = self.used.saturating_sub(u64::from(old.size));
            self.released.push(old);
        }
        self.buckets[bucket].insert(short, at);
        self.used = self.used.saturating_add(u64::from(at.size));
        self.unsynced.insert(at.archive);
    }
}

/// An open local CASC data storage (`Data/data`), locked for exclusive access.
pub struct Store {
    dir: PathBuf,
    state: Mutex<State>,
    flushing: Mutex<()>,
    _lock: File,
}

impl Store {
    /// Opens an existing CASC storage directory or prepares an empty one.
    pub fn open(dir: &Path) -> Result<Self> {
        let failed = |source| storage(dir, source);
        fs::create_dir_all(dir).map_err(failed)?;
        let lock_path = dir.join(LOCK_FILE);
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|source| storage(&lock_path, source))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(Error::StorageBusy(dir.to_owned())),
            Err(TryLockError::Error(source)) => return Err(storage(&lock_path, source)),
        }

        let mut sizes = BTreeMap::new();
        let mut versions = [0u32; BUCKETS];
        for file in fs::read_dir(dir).map_err(failed)? {
            let file = file.map_err(failed)?;
            let name = file.file_name();
            let name = name.to_string_lossy();
            if let Some((bucket, version)) = index_name(&name) {
                versions[bucket] = version.max(versions[bucket]);
            } else if let Some(archive) = archive_name(&name) {
                sizes.insert(archive, file.metadata().map_err(failed)?.len());
            }
        }
        let mut state = load(dir, versions, &sizes)?;
        state.id = find_id(dir, &state).unwrap_or_else(|| new_id(dir));
        Ok(Self {
            dir: dir.to_owned(),
            state: Mutex::new(state),
            flushing: Mutex::default(),
            _lock: lock,
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns whether an object with encoding key `key` is stored.
    pub fn contains(&self, key: &Key) -> bool {
        self.size_of(key).is_some()
    }

    /// Returns the stored BLTE size in bytes of `key`, if present.
    pub fn size_of(&self, key: &Key) -> Option<u32> {
        let at = self.find(key)?;
        Some(at.size.saturating_sub(HEADER as u32))
    }

    pub(crate) fn find(&self, key: &Key) -> Option<Extent> {
        let short = short_key(key);
        let at = self.state().buckets[bucket_of(&short)].find(&short)?;
        (!is_prefix(at)).then_some(at)
    }

    /// Total bytes occupied by stored objects (including their 30-byte headers).
    pub fn used_bytes(&self) -> u64 {
        self.state().used
    }

    /// Reads and verifies the BLTE object stored under `key`.
    pub fn read(&self, key: &Key) -> Result<Vec<u8>> {
        let at = self
            .find(key)
            .ok_or_else(|| Error::NotStored(key.to_hex()))?;
        let blte_bytes = read_object(&self.dir, &short_key(key), at)?;
        blte::verify_encoding_key(&blte_bytes, key)?;
        Ok(blte_bytes)
    }

    /// Verifies and writes a complete BLTE object under `key`.
    pub fn write(&self, key: &Key, blte_bytes: &[u8]) -> Result<()> {
        blte::verify_encoding_key(blte_bytes, key)?;
        let size = (blte_bytes.len() as u64).saturating_add(HEADER as u64);
        let limit = u64::from(ARCHIVE_SIZE - PREFIX);
        if size > limit {
            return Err(Error::TooLarge {
                what: "object for the local storage",
                size,
                limit,
            });
        }
        let at = self.reserve(size as u32)?;
        let mut bytes = Vec::with_capacity(size as usize);
        bytes.extend_from_slice(&object_header(key, at, 0));
        bytes.extend_from_slice(blte_bytes);
        let written = write_at(&self.dir, at, &bytes);

        let mut state = self.state();
        state.written(at);
        if let Err(error) = written {
            state.space.add(at);
            return Err(error);
        }
        state.add(key, at);
        Ok(())
    }

    /// Reserves space for a multi-part write of `size` BLTE bytes.
    pub fn begin(
        &self,
        key: &Key,
        size: u64,
        earlier: Option<(u16, u32)>,
    ) -> Result<(Begun, bool)> {
        let full = size.saturating_add(HEADER as u64);
        let limit = u64::from(ARCHIVE_SIZE - PREFIX);
        if full > limit {
            return Err(Error::TooLarge {
                what: "object for the local storage",
                size: full,
                limit,
            });
        }
        let full = full as u32;
        let again = earlier
            .map(|(archive, offset)| Extent {
                archive,
                offset,
                size: full,
            })
            .filter(|at| {
                let mut state = self.state();
                let taken = state.space.take_at(*at);
                if taken {
                    *state.writing.entry(at.archive).or_default() += 1;
                }
                taken
            });
        let at = match again {
            Some(at) => at,
            None => self.reserve(full)?,
        };
        let path = archive_path(&self.dir, at.archive);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|source| storage(&path, source))?;
        Ok((
            Begun {
                key: *key,
                at,
                file: Mutex::new(file),
                path,
            },
            again.is_some(),
        ))
    }

    /// Commits a multi-part write started with [`Store::begin`].
    pub fn finish(&self, begun: &Begun) -> Result<()> {
        let header = object_header(&begun.key, begun.at, 0);
        {
            let mut file = begun.file.lock().unwrap_or_else(PoisonError::into_inner);
            file.seek(SeekFrom::Start(u64::from(begun.at.offset)))
                .and_then(|_| file.write_all(&header))
                .map_err(|source| storage(&begun.path, source))?;
        }
        let mut state = self.state();
        state.written(begun.at);
        state.add(&begun.key, begun.at);
        Ok(())
    }

    fn reserve(&self, size: u32) -> Result<Extent> {
        let mut state = self.state();
        let at = match state.space.take(size) {
            Some(at) => at,
            None => {
                self.add_archive(&mut state)?;
                state.space.take(size).ok_or(Error::StorageFull)?
            }
        };
        *state.writing.entry(at.archive).or_default() += 1;
        Ok(at)
    }

    fn add_archive(&self, state: &mut State) -> Result<()> {
        let archive = (0..ARCHIVES)
            .find(|n| !state.archives.contains(n) && !state.doomed.contains(n))
            .ok_or(Error::StorageFull)?;
        let mut prefix = Vec::with_capacity(PREFIX as usize);
        let mut entries = Vec::with_capacity(BUCKETS);
        for bucket in 0..BUCKETS {
            let offset = (bucket * HEADER) as u32;
            let at = Extent {
                archive,
                offset,
                size: HEADER as u32,
            };
            let key = prefix_key(&state.id, archive, bucket);
            prefix.extend_from_slice(&object_header(&key, at, 1));
            entries.push((short_key(&key), at));
        }
        let path = archive_path(&self.dir, archive);
        fs::write(&path, &prefix).map_err(|source| storage(&path, source))?;

        for (bucket, (key, at)) in state.buckets.iter_mut().zip(entries) {
            bucket.insert(key, at);
        }
        state.archives.insert(archive);
        state.unsynced.insert(archive);
        state.space.add(Extent {
            archive,
            offset: PREFIX,
            size: ARCHIVE_SIZE - PREFIX,
        });
        Ok(())
    }

    /// Drops objects for which `keep` returns `false`, returning bytes freed.
    pub fn retain(&self, keep: &dyn Fn(&ShortKey) -> bool) -> u64 {
        let mut guard = self.state();
        let state = &mut *guard;
        let mut dropped = 0u64;
        let mut occupied: BTreeSet<u16> = state.writing.keys().copied().collect();
        for bucket in &mut state.buckets {
            bucket.merge();
            let mut kept = Vec::with_capacity(bucket.entries.len());
            for entry in bucket.entries.iter() {
                let at = extent_of(entry);
                if is_prefix(at) {
                    kept.push(*entry);
                } else if keep(&key_of(entry)) {
                    occupied.insert(at.archive);
                    kept.push(*entry);
                } else {
                    dropped = dropped.saturating_add(u64::from(at.size));
                    state.released.push(at);
                }
            }
            if kept.len() != bucket.entries.len() {
                bucket.entries = Arc::new(kept);
                bucket.is_changed = true;
            }
        }
        state.used = state.used.saturating_sub(dropped);

        let mut empty = BTreeSet::new();
        while let Some(&last) = state.archives.last()
            && !occupied.contains(&last)
        {
            state.archives.remove(&last);
            state.space.forget(last);
            empty.insert(last);
        }
        if !empty.is_empty() {
            state.released.retain(|at| !empty.contains(&at.archive));
            for bucket in &mut state.buckets {
                let mut entries = bucket.entries.to_vec();
                entries.retain(|entry| !empty.contains(&extent_of(entry).archive));
                bucket.entries = Arc::new(entries);
                bucket.is_changed = true;
            }
            state.doomed.append(&mut empty);
        }
        dropped
    }

    /// Flushes data files and atomically writes updated `.idx` bucket files.
    pub fn flush(&self) -> Result<()> {
        let _turn = self.flushing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut work = Work::default();
        {
            let mut guard = self.state();
            let state = &mut *guard;
            let newest = state
                .buckets
                .iter()
                .map(|b| b.version)
                .max()
                .unwrap_or_default();
            for (index, bucket) in state.buckets.iter_mut().enumerate() {
                if bucket.is_changed || bucket.version == 0 {
                    bucket.merge();
                    let from = if bucket.version == 0 {
                        newest
                    } else {
                        bucket.version
                    };
                    let version = from.checked_add(1).ok_or(Error::StorageFull)?;
                    work.indexes
                        .push((index, version, Arc::clone(&bucket.entries)));
                    bucket.is_changed = false;
                }
            }
            work.unsynced = std::mem::take(&mut state.unsynced);
            work.released = std::mem::take(&mut state.released);
            work.doomed = state.doomed.clone();
        }

        let done = self.write_work(&work);
        let mut state = self.state();
        match done {
            Ok(()) => {
                for (index, version, _) in work.indexes {
                    state.buckets[index].version = version;
                }
                for free in work.released {
                    if state.archives.contains(&free.archive) {
                        state.space.add(free);
                    }
                }
                for archive in work.doomed {
                    state.doomed.remove(&archive);
                }
                Ok(())
            }
            Err(error) => {
                for (index, ..) in work.indexes {
                    state.buckets[index].is_changed = true;
                }
                state.unsynced.extend(work.unsynced);
                state.released.extend(work.released);
                Err(error)
            }
        }
    }

    fn write_work(&self, work: &Work) -> Result<()> {
        for archive in work.unsynced.difference(&work.doomed) {
            let path = archive_path(&self.dir, *archive);
            OpenOptions::new()
                .write(true)
                .open(&path)
                .and_then(|file| file.sync_data())
                .map_err(|source| storage(&path, source))?;
        }
        if work.indexes.is_empty() {
            return Ok(());
        }
        for (bucket, version, entries) in &work.indexes {
            let path = self.dir.join(format!("{bucket:02x}{version:08x}.idx"));
            let temporary = path.with_extension("idx.tmp");
            let write_result = File::create(&temporary).and_then(|mut file| {
                file.write_all(&index_bytes(*bucket, entries))?;
                file.sync_all()
            });
            if let Err(source) = write_result {
                if fs::remove_file(&temporary).is_err() {
                    // Best-effort temp cleanup; preserve the primary write error.
                }
                return Err(storage(&path, source));
            }
            if let Err(source) = replace_file(&temporary, &path) {
                if fs::remove_file(&temporary).is_err() {
                    // Best-effort temp cleanup; preserve the primary replace error.
                }
                return Err(storage(&path, source));
            }
        }
        self.sync_dir()?;

        remove_if_present(&self.dir.join(SHMEM))?;
        let is_replaced = |name: &str| {
            let (bucket, version) = index_name(name)?;
            work.indexes
                .iter()
                .any(|(index, new_ver, _)| *index == bucket && version < *new_ver)
                .then_some(())
        };
        for file in fs::read_dir(&self.dir).map_err(|source| storage(&self.dir, source))? {
            let file = file.map_err(|source| storage(&self.dir, source))?;
            let name = file.file_name();
            let name = name.to_string_lossy();
            if is_replaced(&name).is_some() || name.ends_with(".idx.tmp") {
                remove_if_present(&file.path())?;
            }
        }
        for archive in &work.doomed {
            remove_if_present(&archive_path(&self.dir, *archive))?;
        }
        self.sync_dir()
    }

    fn sync_dir(&self) -> Result<()> {
        #[cfg(unix)]
        {
            File::open(&self.dir)
                .and_then(|dir| dir.sync_all())
                .map_err(|source| storage(&self.dir, source))
        }
        #[cfg(not(unix))]
        {
            Ok(())
        }
    }

    /// Verifies every stored object in parallel and returns keys of damaged objects.
    pub fn verify(&self, progress: &mut dyn FnMut(u64, u64) -> bool) -> Vec<ShortKey> {
        let mut objects = Vec::new();
        for bucket in &mut self.state().buckets {
            bucket.merge();
            let listed = bucket
                .entries
                .iter()
                .map(|entry| (extent_of(entry), key_of(entry)));
            objects.extend(listed.filter(|(at, _)| !is_prefix(*at)));
        }
        objects.sort_unstable();
        let total: u64 = objects.iter().map(|(at, _)| u64::from(at.size)).sum();
        let (next, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
        let threads = thread::available_parallelism()
            .map_or(1, usize::from)
            .min(VERIFY_THREADS);
        let mut damaged = Vec::new();

        thread::scope(|scope| {
            let (send, results) = mpsc::sync_channel(64);
            for _ in 0..threads {
                let send = send.clone();
                let (objects, next, stop) = (&objects, &next, &stop);
                scope.spawn(move || {
                    while !stop.load(Ordering::Relaxed)
                        && let Some((at, key)) = objects.get(next.fetch_add(1, Ordering::Relaxed))
                    {
                        let is_intact = read_object(&self.dir, key, *at).is_ok();
                        if send.send((*key, at.size, is_intact)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(send);
            let mut done = 0u64;
            for (key, size, is_intact) in results {
                done = done.saturating_add(u64::from(size));
                if !is_intact {
                    damaged.push(key);
                }
                if !progress(done, total) {
                    stop.store(true, Ordering::Relaxed);
                    break;
                }
            }
        });
        damaged.sort_unstable();
        damaged
    }
}

/// Handle for a multi-part object write started with [`Store::begin`].
pub struct Begun {
    key: Key,
    at: Extent,
    file: Mutex<File>,
    path: PathBuf,
}

impl Begun {
    /// Archive number and byte offset, passable back to [`Store::begin`] for resume.
    pub fn spot(&self) -> (u16, u32) {
        (self.at.archive, self.at.offset)
    }

    /// Writes `bytes` of the object's BLTE data starting at offset `from`.
    pub fn write(&self, from: u64, bytes: &[u8]) -> Result<()> {
        let place = self.place(from, bytes.len())?;
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        file.seek(SeekFrom::Start(place))
            .and_then(|_| file.write_all(bytes))
            .map_err(|source| storage(&self.path, source))
    }

    /// Reads previously written bytes from offset `from`.
    pub fn read(&self, from: u64, size: usize) -> Option<Vec<u8>> {
        let place = self.place(from, size).ok()?;
        let mut bytes = vec![0u8; size];
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        file.seek(SeekFrom::Start(place)).ok()?;
        file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }

    fn place(&self, from: u64, size: usize) -> Result<u64> {
        let base = u64::from(self.at.offset).saturating_add(HEADER as u64);
        let place = base.checked_add(from);
        place
            .filter(|p| {
                p.checked_add(size as u64)
                    .is_some_and(|end| end <= self.at.end())
            })
            .ok_or_else(|| Error::format("object for the local storage", "a part is outside of it"))
    }
}

#[derive(Default)]
struct Work {
    indexes: Vec<(usize, u32, Arc<Vec<Entry>>)>,
    unsynced: BTreeSet<u16>,
    released: Vec<Extent>,
    doomed: BTreeSet<u16>,
}

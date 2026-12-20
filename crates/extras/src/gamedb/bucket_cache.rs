//! Bounded in-memory LRU cache for parsed LizardByte GameDB title buckets.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

const MAX_BUCKETS: usize = 16;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_DISK_BYTES: u64 = 16 * 1024 * 1024;
pub(super) const BUCKET_TTL: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(super) struct BucketHit {
    pub(super) name: String,
}

pub(super) type Bucket = BTreeMap<u64, BucketHit>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DiskStamp {
    modified: SystemTime,
    len: u64,
}

impl DiskStamp {
    pub(super) fn read(path: &Path) -> Option<Self> {
        let meta = path.metadata().ok()?;
        Some(Self {
            modified: meta.modified().ok()?,
            len: meta.len(),
        })
    }

    pub(super) fn remaining(self) -> Option<Duration> {
        let remaining = BUCKET_TTL.checked_sub(self.modified.elapsed().ok()?)?;
        (!remaining.is_zero()).then_some(remaining)
    }

    pub(super) fn is_within_limit(self) -> bool {
        self.len <= MAX_DISK_BYTES
    }
}

/// Read and parse a cached bucket from disk off the async runtime.
pub(super) fn read_disk(path: &Path) -> Option<(DiskStamp, Bucket)> {
    let stamp = DiskStamp::read(path)?;
    if !stamp.is_within_limit() || stamp.remaining().is_none() {
        return None;
    }
    let raw = std::fs::read(path).ok()?;
    let rows: Bucket = serde_json::from_slice(&raw).ok()?;
    Some((stamp, rows))
}

struct Entry {
    path: PathBuf,
    stamp: Option<DiskStamp>,
    expires: Instant,
    rows: Arc<Bucket>,
    bytes: usize,
}

pub(super) struct BucketCache {
    entries: VecDeque<Entry>,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl Default for BucketCache {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
            max_entries: MAX_BUCKETS,
            max_bytes: MAX_BYTES,
        }
    }
}

fn estimated_bytes(rows: &Bucket) -> usize {
    rows.values().fold(256usize, |total, row| {
        total.saturating_add(128 + row.name.capacity())
    })
}

impl BucketCache {
    #[cfg(test)]
    pub(super) fn with_limits(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
            max_entries,
            max_bytes,
        }
    }

    fn take(&mut self, path: &Path) -> Option<Entry> {
        let idx = self.entries.iter().position(|e| e.path == path)?;
        self.entries.remove(idx)
    }

    /// Look up an already-parsed bucket in RAM (no disk I/O under the lock).
    pub(super) fn get_mem(&mut self, path: &Path, stamp: Option<DiskStamp>) -> Option<Arc<Bucket>> {
        let now = Instant::now();
        let entry = self.take(path)?;
        if entry.stamp == stamp && now < entry.expires {
            let rows = Arc::clone(&entry.rows);
            self.entries.push_back(entry);
            return Some(rows);
        }
        self.bytes = self.bytes.saturating_sub(entry.bytes);
        None
    }

    pub(super) fn put_with_stamp(
        &mut self,
        path: PathBuf,
        stamp: Option<DiskStamp>,
        expires: Instant,
        rows: Bucket,
    ) -> Arc<Bucket> {
        self.insert(path, stamp, expires, rows)
    }

    fn insert(
        &mut self,
        path: PathBuf,
        stamp: Option<DiskStamp>,
        expires: Instant,
        rows: Bucket,
    ) -> Arc<Bucket> {
        if let Some(old) = self.take(&path) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
        }
        let bytes = estimated_bytes(&rows);
        let rows = Arc::new(rows);
        if bytes > self.max_bytes || self.max_entries == 0 {
            return rows;
        }
        while self.entries.len() >= self.max_entries
            || self.bytes.saturating_add(bytes) > self.max_bytes
        {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(old.bytes);
        }
        self.entries.push_back(Entry {
            path,
            stamp,
            expires,
            rows: Arc::clone(&rows),
            bytes,
        });
        self.bytes += bytes;
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(id: u64, name: &str) -> Bucket {
        let mut b = Bucket::new();
        b.insert(id, BucketHit { name: name.into() });
        b
    }

    #[test]
    fn lru_evicts_oldest_and_promotes_hits() {
        let mut cache = BucketCache::with_limits(2, 1024 * 1024);
        let p1 = PathBuf::from("a.json");
        let p2 = PathBuf::from("b.json");
        let p3 = PathBuf::from("c.json");
        let exp = Instant::now() + Duration::from_secs(60);

        cache.put_with_stamp(p1.clone(), None, exp, bucket(1, "Alpha"));
        cache.put_with_stamp(p2.clone(), None, exp, bucket(2, "Beta"));
        // Touch p1 so p2 becomes least-recently used.
        assert!(cache.get_mem(&p1, None).is_some());
        cache.put_with_stamp(p3.clone(), None, exp, bucket(3, "Gamma"));

        assert!(cache.get_mem(&p1, None).is_some());
        assert!(cache.get_mem(&p2, None).is_none());
        assert!(cache.get_mem(&p3, None).is_some());
    }
}

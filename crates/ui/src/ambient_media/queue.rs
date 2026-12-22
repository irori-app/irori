//! Folder shuffle queue, saved playback positions, and path display helpers.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_kit::SharedString;
use irori_core::GameId;
use irori_services::CategoryRef;

static RNG_SEED: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);

fn next_u64() -> u64 {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let prev = RNG_SEED.fetch_add(0x9e37_79b9_7f4a_7c15 ^ time, Ordering::Relaxed);
    let mut x = prev ^ (prev >> 30);
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum BgmSource {
    Collection(CategoryRef),
    Global,
    Theme(GameId),
}

impl BgmSource {
    pub(super) fn key(&self) -> String {
        match self {
            Self::Collection(CategoryRef::Manual(n)) => format!("col:m:{n}"),
            Self::Collection(CategoryRef::Smart(id)) => format!("col:s:{id}"),
            Self::Global => "global".into(),
            Self::Theme(id) => format!("theme:{}", id.key()),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct SavedPos {
    pub(super) track: PathBuf,
    pub(super) offset: Duration,
    pub(super) duration: Option<Duration>,
}

#[derive(Debug, Clone)]
pub(super) struct FolderQueue {
    pub(super) tracks: Vec<PathBuf>,
    order: Vec<usize>,
    cursor: usize,
    last_played: Option<usize>,
}

impl FolderQueue {
    pub(super) fn new(tracks: Vec<PathBuf>) -> Self {
        let mut q = Self {
            tracks,
            order: Vec::new(),
            cursor: 0,
            last_played: None,
        };
        q.reshuffle();
        q
    }

    fn reshuffle(&mut self) {
        let n = self.tracks.len();
        self.order = (0..n).collect();
        for i in (1..n).rev() {
            let j = (next_u64() as usize) % (i + 1);
            self.order.swap(i, j);
        }
        if n >= 2
            && let (Some(last), Some(&first)) = (self.last_played, self.order.first())
            && first == last
        {
            self.order.swap(0, n - 1);
        }
        self.cursor = 0;
    }

    pub(super) fn next_track(&mut self) -> Option<PathBuf> {
        if self.tracks.is_empty() {
            return None;
        }
        if self.cursor >= self.order.len() {
            self.reshuffle();
        }
        let ix = *self.order.get(self.cursor)?;
        self.cursor += 1;
        self.last_played = Some(ix);
        self.tracks.get(ix).cloned()
    }

    pub(super) fn prev_track(&mut self) -> Option<PathBuf> {
        let n = self.order.len();
        if self.tracks.is_empty() || n == 0 {
            return None;
        }
        self.cursor = if self.cursor >= 2 { self.cursor - 1 } else { n };
        let ix = *self.order.get(self.cursor - 1)?;
        self.last_played = Some(ix);
        self.tracks.get(ix).cloned()
    }
}

/// Format a path's display name (filename or folder name).
pub fn display_name(path: &Path) -> SharedString {
    path.file_name()
        .map(|n| SharedString::from(n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| SharedString::from(path.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_queue_never_repeats_last_track_across_reshuffle() {
        let tracks: Vec<PathBuf> = (0..3).map(|i| PathBuf::from(format!("/{i}.mp3"))).collect();
        let mut q = FolderQueue::new(tracks);
        let mut prev = None;
        for _ in 0..30 {
            let cur = q.next_track().unwrap();
            assert_ne!(prev.as_ref(), Some(&cur));
            prev = Some(cur);
        }
    }
}

//! Local theme music folder ordering shared by ambient playback and previews.
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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

#[derive(Debug, Clone)]
pub struct FolderQueue {
    tracks: Vec<PathBuf>,
    order: Vec<usize>,
    cursor: usize,
    last_played: Option<usize>,
}

impl FolderQueue {
    pub fn tracks(&self) -> &[PathBuf] {
        &self.tracks
    }
    pub fn into_tracks(self) -> Vec<PathBuf> {
        self.tracks
    }

    pub fn new(tracks: Vec<PathBuf>) -> Self {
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

    pub fn contains_file_name(&self, file_name: &str) -> bool {
        self.find_file_name(file_name).is_some()
    }

    fn find_file_name(&self, file_name: &str) -> Option<usize> {
        self.tracks
            .iter()
            .position(|p| p.file_name().and_then(|n| n.to_str()) == Some(file_name))
    }

    /// Pin `file_name` as the first track and shuffle the remaining tracks so
    /// the next track is guaranteed to differ (when `len >= 2`). Falls back to
    /// normal shuffle when `file_name` is missing.
    pub fn start_with_main_track(&mut self, file_name: &str) -> Option<PathBuf> {
        self.reshuffle();
        if let Some(main_ix) = self.find_file_name(file_name)
            && let Some(ix) = self.order.iter().position(|&i| i == main_ix)
        {
            self.order.swap(0, ix);
        }
        self.next_track()
    }

    pub fn next_track(&mut self) -> Option<PathBuf> {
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

    pub fn prev_track(&mut self) -> Option<PathBuf> {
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

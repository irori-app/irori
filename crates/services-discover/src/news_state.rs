//! Persistent per-post read state for `Stores -> News -> Updates`
//! (`<data>/news-state.json`).
//!
//! Backward-compatible with legacy `news-state.json` files that stored only
//! `last_visited_at`. Writes are serialized through an in-process mutex and
//! persisted atomically via [`json_store`].

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use irori_core::{Paths, json_store};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::Svc;

/// Maximum per-post read GIDs retained above the watermark.
const MAX_READ_GIDS: usize = 500;
/// Maximum explicit per-post unread overrides retained below the watermark.
const MAX_UNREAD_OVERRIDES: usize = 100;
/// Default initial watermark lookback (7 days) on first News visit so recent
/// posts surface as unread without flooding old history.
const INITIAL_WATERMARK_LOOKBACK_SECS: u64 = 7 * 86_400;

/// Serializes read-modify-write updates to `news-state.json`.
static STATE_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn state_file() -> PathBuf {
    Paths::get().data.join("news-state.json")
}

/// Persistent read state for `Stores -> News -> Updates` (`<data>/news-state.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewsState {
    pub scope: crate::NewsScope,
    pub press: Arc<PressPreferences>,
    /// Watermark timestamp; posts at or before this time are read unless listed
    /// in `unread_override_gids`.
    pub last_visited_at: u64,
    /// Post GIDs newer than `last_visited_at` that the user already opened.
    pub read_gids: Vec<String>,
    /// Keep filtered batches separate so even a large batch never evicts
    /// individually read posts from other games. Shared with the UI filter cache.
    pub batch_read_gids: Arc<BTreeSet<String>>,
    /// Post GIDs explicitly marked unread by the user.
    pub unread_override_gids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PressPreferences {
    pub latest: bool,
    pub read: Vec<String>,
    pub hidden: Vec<String>,
    pub muted_games: BTreeSet<String>,
    pub muted_sources: BTreeSet<String>,
    pub interests: std::collections::BTreeMap<String, i32>,
}

impl NewsState {
    /// True when an announcement (`date`, `gid`) should display as unread.
    pub fn is_update_unread(&self, date: u64, gid: &str) -> bool {
        if self.unread_override_gids.iter().any(|g| g == gid) {
            return true;
        }
        self.last_visited_at > 0
            && date > self.last_visited_at
            && !self.batch_read_gids.contains(gid)
            && !self.read_gids.iter().any(|g| g == gid)
    }

    /// Mark a single announcement GID as read. Returns `true` if state changed.
    pub fn mark_update_read(&mut self, gid: &str) -> bool {
        if gid.is_empty() {
            return false;
        }
        let mut changed = Arc::make_mut(&mut self.batch_read_gids).remove(gid);
        let before = self.unread_override_gids.len();
        self.unread_override_gids.retain(|g| g != gid);
        if self.unread_override_gids.len() != before {
            changed = true;
        }
        if !self.batch_read_gids.contains(gid) && !self.read_gids.iter().any(|g| g == gid) {
            self.read_gids.push(gid.to_owned());
            if self.read_gids.len() > MAX_READ_GIDS {
                let excess = self.read_gids.len() - MAX_READ_GIDS;
                self.read_gids.drain(0..excess);
            }
            changed = true;
        }
        changed
    }

    /// Explicitly mark a single announcement GID as unread. Returns `true` if changed.
    pub fn mark_update_unread(&mut self, gid: &str) -> bool {
        if gid.is_empty() {
            return false;
        }
        let mut changed = Arc::make_mut(&mut self.batch_read_gids).remove(gid);
        let before = self.read_gids.len();
        self.read_gids.retain(|g| g != gid);
        if self.read_gids.len() != before {
            changed = true;
        }
        if !self.unread_override_gids.iter().any(|g| g == gid) {
            self.unread_override_gids.push(gid.to_owned());
            if self.unread_override_gids.len() > MAX_UNREAD_OVERRIDES {
                let excess = self.unread_override_gids.len() - MAX_UNREAD_OVERRIDES;
                self.unread_override_gids.drain(0..excess);
            }
            changed = true;
        }
        changed
    }

    /// Mark matching posts without advancing the global watermark. Undo only needs
    /// explicit overrides for old posts, even for batches over MAX_UNREAD_OVERRIDES.
    pub fn set_matching_read(&mut self, posts: &[(String, u64)], read: bool) {
        for (gid, date) in posts {
            if gid.is_empty() {
                continue;
            }
            let recent = self.last_visited_at != 0 && *date > self.last_visited_at;
            if read {
                self.unread_override_gids.retain(|g| g != gid);
                if recent && !self.read_gids.contains(gid) {
                    Arc::make_mut(&mut self.batch_read_gids).insert(gid.clone());
                }
            } else if recent {
                Arc::make_mut(&mut self.batch_read_gids).remove(gid);
            } else {
                self.mark_update_unread(gid);
            }
        }
    }

    /// Advance the watermark to `now` and clear per-post read/unread sets.
    pub fn mark_all_updates_read(&mut self, now: u64) {
        self.last_visited_at = now.max(self.last_visited_at);
        self.read_gids.clear();
        self.batch_read_gids = Arc::default();
        self.unread_override_gids.clear();
    }

    /// Initialize the watermark once for first-time visitors (looking back 7 days
    /// so recent updates start unread without marking months of history).
    pub fn ensure_watermark(&mut self, now: u64) -> bool {
        if self.last_visited_at == 0 {
            self.last_visited_at = now.saturating_sub(INITIAL_WATERMARK_LOOKBACK_SECS);
            return true;
        }
        false
    }
}

fn read_state_unlocked() -> NewsState {
    json_store::read_or_default::<NewsState>(&state_file())
}

fn write_state_unlocked(state: &NewsState) {
    if let Err(e) = json_store::write(&state_file(), state) {
        tracing::warn!("saving news state: {e:#}");
    }
}

impl Svc<'_> {
    pub fn save_news_preferences(&self, scope: crate::NewsScope, press: Arc<PressPreferences>) {
        let _guard = STATE_LOCK.lock();
        let mut state = read_state_unlocked();
        state.scope = scope;
        state.press = press;
        write_state_unlocked(&state);
    }

    /// Read the persisted `Stores -> News` state from disk.
    pub fn news_state(&self) -> NewsState {
        let _guard = STATE_LOCK.lock();
        read_state_unlocked()
    }

    /// Ensure first-time visitors have a sane initial watermark and return the
    /// current [`NewsState`].
    pub fn ensure_news_watermark(&self) -> NewsState {
        let _guard = STATE_LOCK.lock();
        let mut state = read_state_unlocked();
        if state.ensure_watermark(now_unix()) {
            write_state_unlocked(&state);
        }
        state
    }

    /// Mark one Steam announcement GID as read and persist.
    pub fn mark_update_read(&self, gid: &str) -> NewsState {
        let _guard = STATE_LOCK.lock();
        let mut state = read_state_unlocked();
        if state.mark_update_read(gid) {
            write_state_unlocked(&state);
        }
        state
    }

    /// Mark one Steam announcement GID as unread and persist.
    pub fn mark_update_unread(&self, gid: &str) -> NewsState {
        let _guard = STATE_LOCK.lock();
        let mut state = read_state_unlocked();
        if state.mark_update_unread(gid) {
            write_state_unlocked(&state);
        }
        state
    }

    /// Persist an entire filtered selection in one serialized write.
    pub fn set_matching_updates_read(&self, posts: &[(String, u64)], read: bool) {
        let _guard = STATE_LOCK.lock();
        let mut state = read_state_unlocked();
        state.set_matching_read(posts, read);
        write_state_unlocked(&state);
    }

    /// Mark all current updates read by advancing the watermark and clearing sets.
    pub fn mark_all_updates_read(&self) -> NewsState {
        let _guard = STATE_LOCK.lock();
        let mut state = read_state_unlocked();
        state.mark_all_updates_read(now_unix());
        write_state_unlocked(&state);
        state
    }

    /// Unix timestamp of the last News watermark.
    pub fn news_last_visited(&self) -> u64 {
        self.news_state().last_visited_at
    }

    /// Advance the News watermark to now and return the previous timestamp.
    pub fn mark_news_visited(&self) -> u64 {
        let _guard = STATE_LOCK.lock();
        let mut state = read_state_unlocked();
        let prev = state.last_visited_at;
        state.mark_all_updates_read(now_unix());
        write_state_unlocked(&state);
        prev
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_matching_posts_preserves_hidden_and_later_reads() {
        let mut state = NewsState {
            last_visited_at: 10,
            ..NewsState::default()
        };
        state.mark_update_unread("old");
        state.mark_update_read("other-game");
        let mut batch: Vec<_> = (0..MAX_READ_GIDS + 1)
            .map(|i| (i.to_string(), 12))
            .collect();
        batch.push(("old".into(), 2));
        state.set_matching_read(&batch, true);
        assert!(
            batch
                .iter()
                .all(|(id, date)| !state.is_update_unread(*date, id))
        );
        assert!(state.is_update_unread(11, "hidden"));
        assert!(!state.is_update_unread(11, "other-game"));
        let json = serde_json::to_string(&state).unwrap();
        let mut state: NewsState = serde_json::from_str(&json).unwrap();
        assert!(!state.is_update_unread(12, "0"));
        state.mark_update_read("later");
        state.set_matching_read(&batch, false);
        assert!(
            batch
                .iter()
                .all(|(id, date)| state.is_update_unread(*date, id))
        );
        assert!(!state.is_update_unread(12, "later"));
        assert!(!state.is_update_unread(11, "other-game"));
        assert!(state.batch_read_gids.is_empty());
    }

    #[test]
    fn migrates_legacy_last_visited_json() {
        let legacy = r#"{"last_visited_at":1700000000}"#;
        let state: NewsState = serde_json::from_str(legacy).unwrap();
        assert_eq!(state.last_visited_at, 1_700_000_000);
        assert!(state.read_gids.is_empty());
        assert!(state.is_update_unread(1_700_000_500, "g1"));
        assert!(!state.is_update_unread(1_699_999_000, "g0"));
    }

    #[test]
    fn tracks_per_post_read_unread_and_fifo_cap() {
        let mut state = NewsState {
            last_visited_at: 1_000,
            ..NewsState::default()
        };
        assert!(state.is_update_unread(2_000, "post-1"));
        assert!(state.mark_update_read("post-1"));
        assert!(!state.is_update_unread(2_000, "post-1"));

        // Explicit mark unread works even on posts older than the watermark.
        assert!(!state.is_update_unread(500, "old-1"));
        assert!(state.mark_update_unread("old-1"));
        assert!(state.is_update_unread(500, "old-1"));

        // FIFO cap keeps the most recent MAX_READ_GIDS entries.
        for i in 0..(MAX_READ_GIDS + 25) {
            state.mark_update_read(&format!("gid-{i}"));
        }
        assert_eq!(state.read_gids.len(), MAX_READ_GIDS);
        assert_eq!(state.read_gids.last().map(String::as_str), Some("gid-524"));

        state.mark_all_updates_read(5_000);
        assert_eq!(state.last_visited_at, 5_000);
        assert!(state.read_gids.is_empty());
        assert!(state.unread_override_gids.is_empty());
    }
}

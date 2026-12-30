//! Pure headless ProtonDB and Steam Deck compatibility badge model and
//! bounded fetch queue for library covers and the List view's "On Linux" column.
//!
//! Fetches run off the UI thread with at most [`MAX_CONCURRENT`] lookups at a
//! time, checking the on-disk cache (`Backend::cached_compat`) first before
//! falling back to `Backend::fetch_compat` when online. Turning the setting off
//! cancels all queued and in-flight work.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use irori_core::{GameId, GameInfo, Runner};
use irori_extras::wiki::{ProtonDbTier, SteamCompat, SteamDeckCompat};

/// Maximum concurrent compatibility lookups in flight.
pub const MAX_CONCURRENT: usize = 2;

/// Maximum queued (not yet started) lookups kept in memory. When scrolling
/// rapidly through a large library, oldest off-screen requests are evicted so
/// currently visible covers stay at the front of the queue.
pub const MAX_PENDING: usize = 64;

/// Maximum cached compatibility results kept in memory.
pub const MAX_ENTRIES: usize = 2048;

/// Displayable compatibility summary for a single game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompatBadge {
    pub tier: Option<ProtonDbTier>,
    pub deck_verified: bool,
}

impl CompatBadge {
    /// Extract displayable ProtonDB tier (ignoring `Pending`/`Unknown`) and
    /// Steam Deck Verified status from `compat`. Returns `None` when nothing
    /// meaningful can be shown.
    pub fn from_compat(compat: &SteamCompat) -> Option<Self> {
        let tier = compat
            .protondb
            .filter(|t| !matches!(t, ProtonDbTier::Pending | ProtonDbTier::Unknown));
        let deck_verified = compat.steam_deck == Some(SteamDeckCompat::Verified);
        (tier.is_some() || deck_verified).then_some(Self {
            tier,
            deck_verified,
        })
    }
}

/// Bounded queue and in-memory cache of per-game compatibility badges.
#[derive(Debug, Default)]
pub struct CompatQueue {
    pub entries: HashMap<GameId, Option<CompatBadge>>,
    order: VecDeque<GameId>,
    pending: VecDeque<Arc<GameInfo>>,
    queued: HashSet<GameId>,
    in_flight: HashSet<GameId>,
    /// Games skipped due to offline mode (disk cache miss while offline);
    /// cleared when returning online so they are retried without poisoning
    /// `entries`.
    offline_skipped: HashSet<GameId>,
    generation: u64,
}

impl CompatQueue {
    /// Cached badge for `id`, if loaded and displayable.
    pub fn get(&self, id: &GameId) -> Option<CompatBadge> {
        self.entries.get(id).copied().flatten()
    }

    /// Enqueue `game` if it is eligible and not already cached, queued, in
    /// flight, or skipped while offline. Cover badges pass
    /// `allow_installed = false`; the List view's "On Linux" column passes
    /// `allow_installed = true`.
    pub fn request(&mut self, game: &Arc<GameInfo>, allow_installed: bool) -> bool {
        if (!allow_installed && game.is_installed) || game.runner() == Runner::Emulation {
            return false;
        }
        let id = game.id();
        if self.entries.contains_key(&id)
            || self.queued.contains(&id)
            || self.in_flight.contains(&id)
            || self.offline_skipped.contains(&id)
        {
            return false;
        }
        while self.pending.len() >= MAX_PENDING {
            if let Some(evicted) = self.pending.pop_front() {
                self.queued.remove(&evicted.id());
            } else {
                break;
            }
        }
        self.queued.insert(id);
        self.pending.push_back(game.clone());
        true
    }

    /// Pop up to `MAX_CONCURRENT - in_flight` most recently requested
    /// (currently visible) games to start fetching now.
    pub fn take_next(&mut self) -> (u64, Vec<Arc<GameInfo>>) {
        let mut batch = Vec::new();
        while self.in_flight.len() < MAX_CONCURRENT {
            let Some(game) = self.pending.pop_back() else {
                break;
            };
            let id = game.id();
            self.queued.remove(&id);
            self.in_flight.insert(id);
            batch.push(game);
        }
        (self.generation, batch)
    }

    /// Record the finished lookup for `id`. Stale completions from before a
    /// [`Self::cancel_all`] are ignored and return `false`.
    pub fn finish(&mut self, generation: u64, id: &GameId, compat: Option<SteamCompat>) -> bool {
        if generation != self.generation {
            return false;
        }
        self.in_flight.remove(id);
        let badge = compat.as_ref().and_then(CompatBadge::from_compat);
        self.insert_entry(id.clone(), badge);
        true
    }

    /// Record that `id` missed the disk cache while offline: avoids infinite
    /// re-queuing while offline without poisoning [`Self::entries`], so going
    /// back online can fetch it once [`Self::clear_offline_skips`] is called.
    pub fn finish_offline(&mut self, generation: u64, id: &GameId) -> bool {
        if generation != self.generation {
            return false;
        }
        self.in_flight.remove(id);
        self.offline_skipped.insert(id.clone());
        true
    }

    /// Allow games previously skipped while offline to be fetched again.
    pub fn clear_offline_skips(&mut self) {
        self.offline_skipped.clear();
    }

    /// Cancel all queued and in-flight requests (for example when the user
    /// turns compatibility badges off or switches to a layout that does not
    /// show them). Cached entries are kept so turning it back on is instant.
    pub fn cancel_all(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending.clear();
        self.queued.clear();
        self.in_flight.clear();
        self.offline_skipped.clear();
    }

    fn insert_entry(&mut self, id: GameId, badge: Option<CompatBadge>) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.entries.entry(id.clone()) {
            e.insert(badge);
            return;
        }
        while self.entries.len() >= MAX_ENTRIES {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(id.clone());
        self.entries.insert(id, badge);
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }
}

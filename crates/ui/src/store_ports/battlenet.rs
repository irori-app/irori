//! Narrow Battle.net Friends and presence capability port.

use std::time::{Duration, Instant};

use anyhow::Result;

/// How long cached Battle.net friends remain fresh before re-fetching.
const FRIENDS_MAX_AGE: Duration = Duration::from_secs(60);

/// Online presence state of a Battle.net friend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BattleNetOnlineState {
    Online,
    Away,
    Busy,
    #[default]
    Offline,
}

/// One Battle.net friend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BattleNetFriend {
    pub account_id: u64,
    pub battle_tag: String,
    pub full_name: Option<String>,
    pub state: BattleNetOnlineState,
    pub playing: Option<String>,
    pub favorite: bool,
    pub note: Option<String>,
}

/// Cached Battle.net friends list.
#[derive(Debug, Clone)]
pub struct BattleNetFriends {
    pub list: Vec<BattleNetFriend>,
    pub read_at: Instant,
}

impl BattleNetFriends {
    pub fn is_fresh(&self) -> bool {
        self.read_at.elapsed() < FRIENDS_MAX_AGE
    }
}

/// Capability trait exposing Battle.net Friends, presence, and local install
/// discovery to feature UI crates without depending on `irori-store-battlenet`.
#[irori_core::async_trait]
pub trait BattleNetPort: Send + Sync {
    fn friends_enabled(&self) -> bool;
    async fn friends(&self, force: bool) -> Result<Option<BattleNetFriends>>;
    async fn rescan_local(&self) -> Result<bool> {
        Ok(false)
    }
    async fn adopt_prefix(&self, _prefix: std::path::PathBuf) -> Result<usize> {
        Ok(0)
    }
}

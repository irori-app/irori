// SPDX-License-Identifier: GPL-3.0-or-later
//! Opt-in Battle.net Friends and presence snapshot caching for [`BattleNetStore`].
//!
//! Fetches on demand via `irori_battlenet_api::bgs::fetch_friends_snapshot` only
//! when Battle.net support, Battle.net login services, Battle.net friends, and
//! an authorized `ST` token are all active. Snapshots are cached in memory for
//! 60 seconds and cleared immediately on logout, token revocation, or opt-out.

use std::cmp::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use irori_battlenet_api::bgs::{self, BgsFriend, BgsOnlineState, FriendsSnapshotResult};
use irori_core::{LoginApproval, Runner, SessionExpired, Store as _};

use crate::BattleNetStore;

/// How long a cached Battle.net friends snapshot remains fresh before re-fetching.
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

/// One Battle.net friend returned by [`BattleNetStore::friends`].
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

/// Cached on-demand Battle.net friends snapshot.
#[derive(Debug, Clone)]
pub struct BattleNetFriends {
    pub list: Vec<BattleNetFriend>,
    pub read_at: Instant,
}

impl BattleNetFriends {
    /// Whether this snapshot is still within the 60-second cache TTL.
    pub fn is_fresh(&self) -> bool {
        self.read_at.elapsed() < FRIENDS_MAX_AGE
    }
}

impl BattleNetStore {
    /// Immediately drop any cached Battle.net friends snapshot from memory.
    pub fn clear_friends_cache(&self) {
        *self.friends_cache.write() = None;
    }

    /// Whether opt-in Battle.net Friends is active and authorized for the
    /// current account.
    pub fn friends_enabled(&self) -> bool {
        self.enabled()
            && self.services_enabled()
            && (self.settings)().battlenet_friends
            && self.auto_login_authorized()
    }

    /// Fetch the Battle.net friends and presence snapshot on demand, serving
    /// the in-memory 60-second cache when `!force` and still fresh.
    pub async fn friends(&self, force: bool) -> Result<Option<BattleNetFriends>> {
        if !self.friends_enabled() {
            self.clear_friends_cache();
            return Ok(None);
        }

        if !force
            && let Some(cached) = self.friends_cache.read().as_ref()
            && cached.is_fresh()
        {
            return Ok(Some(cached.clone()));
        }

        if let Some(url) = self.bgs_gate.write().active_checkpoint() {
            return Err(anyhow::Error::new(LoginApproval::new(url)));
        }

        if !force && self.bgs_gate.write().in_error_backoff() {
            if let Some(cached) = self.friends_cache.read().as_ref() {
                return Ok(Some(cached.clone()));
            }
            bail!(
                "Battle.net friends temporarily backed off after a recent connection error. \
                 Try refreshing again shortly."
            );
        }

        let auth_gen = self.current_auth_generation();
        let st_token = {
            let state = self.state.read();
            let Some(auth) = state.auth.as_ref() else {
                self.clear_friends_cache();
                return Ok(None);
            };
            let Some(token) = auth.parsed_st_token() else {
                self.clear_friends_cache();
                return Ok(None);
            };
            token
        };
        let region = self.region();

        let snapshot_res = match &self.endpoints.bgs_ws_url {
            Some(ws_url) => bgs::fetch_friends_snapshot_at(ws_url, &st_token).await,
            None => bgs::fetch_friends_snapshot(region, &st_token).await,
        };

        match snapshot_res {
            Ok(FriendsSnapshotResult::Loaded { friends, .. }) => {
                self.bgs_gate.write().clear();
                if self.current_auth_generation() != auth_gen || !self.friends_enabled() {
                    self.clear_friends_cache();
                    return Ok(None);
                }
                let mut list: Vec<BattleNetFriend> =
                    friends.into_iter().map(map_bgs_friend).collect();
                sort_friends(&mut list);
                let snapshot = BattleNetFriends {
                    list,
                    read_at: Instant::now(),
                };
                *self.friends_cache.write() = Some(snapshot.clone());
                Ok(Some(snapshot))
            }
            Ok(FriendsSnapshotResult::Refused) => {
                if let Err(err) = self.clear_st_token().await {
                    tracing::warn!("clearing refused Battle.net st_token failed: {err:#}");
                }
                Err(anyhow::Error::new(SessionExpired::new(
                    Runner::BattleNet,
                    "Battle.net services token expired or was refused. Sign in again.",
                )))
            }
            Ok(FriendsSnapshotResult::Checkpoint(url)) => {
                self.bgs_gate.write().record_checkpoint(url.clone());
                Err(anyhow::Error::new(LoginApproval::new(url)))
            }
            Err(err) => {
                self.bgs_gate.write().record_error();
                Err(anyhow::Error::new(err).context("Could not load Battle.net friends"))
            }
        }
    }
}

fn map_online_state(state: BgsOnlineState) -> BattleNetOnlineState {
    match state {
        BgsOnlineState::Online => BattleNetOnlineState::Online,
        BgsOnlineState::Away => BattleNetOnlineState::Away,
        BgsOnlineState::Busy => BattleNetOnlineState::Busy,
        BgsOnlineState::Offline => BattleNetOnlineState::Offline,
    }
}

fn map_bgs_friend(friend: BgsFriend) -> BattleNetFriend {
    BattleNetFriend {
        account_id: friend.account_id,
        battle_tag: friend.battle_tag,
        full_name: friend.full_name,
        state: map_online_state(friend.state),
        playing: friend.playing,
        favorite: friend.favorite,
        note: friend.note,
    }
}

fn sort_tier(friend: &BattleNetFriend) -> u8 {
    if friend.state != BattleNetOnlineState::Offline
        && friend
            .playing
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty())
    {
        0
    } else {
        match friend.state {
            BattleNetOnlineState::Online => 1,
            BattleNetOnlineState::Busy => 2,
            BattleNetOnlineState::Away => 3,
            BattleNetOnlineState::Offline => 4,
        }
    }
}

fn cmp_ascii_case_insensitive(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
        .then_with(|| a.cmp(b))
}

fn sort_friends(friends: &mut [BattleNetFriend]) {
    friends.sort_by(|a, b| {
        sort_tier(a)
            .cmp(&sort_tier(b))
            .then_with(|| (!a.favorite).cmp(&(!b.favorite)))
            .then_with(|| cmp_ascii_case_insensitive(&a.battle_tag, &b.battle_tag))
            .then_with(|| a.account_id.cmp(&b.account_id))
    });
}

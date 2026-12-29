//! Battle.net store port backed by `MultiAccountStore<irori_battlenet::BattleNetStore>`.
use anyhow::Result;
use irori_battlenet::{BattleNetOnlineState as S, BattleNetStore};
use irori_services::MultiAccountStore;
use irori_ui::store_ports::battlenet::{self as p, BattleNetOnlineState as P};
use parking_lot::Mutex;
use std::sync::{Arc, Weak};

type Identity = (String, u64);

struct Port {
    stores: Arc<MultiAccountStore<BattleNetStore>>,
    previous: Mutex<Weak<BattleNetStore>>,
}

pub(super) fn new(s: Arc<MultiAccountStore<BattleNetStore>>) -> Arc<dyn p::BattleNetPort> {
    Arc::new(Port {
        stores: s,
        previous: Mutex::default(),
    })
}

impl Port {
    /// MultiAccountStore yields the user's chosen default first.
    fn selected(&self) -> Option<(Arc<BattleNetStore>, Identity)> {
        select_account(&*self.stores, &mut self.previous.lock())
    }
}

fn select_account(
    stores: impl IntoIterator<Item = Arc<BattleNetStore>>,
    previous: &mut Weak<BattleNetStore>,
) -> Option<(Arc<BattleNetStore>, Identity)> {
    let selected = stores.into_iter().find_map(|store| {
        let identity = store.friends_identity()?;
        Some((store, identity))
    });
    if let Some(old) = previous.upgrade()
        && selected
            .as_ref()
            .is_none_or(|(store, _)| !Arc::ptr_eq(&old, store))
    {
        old.clear_friends_cache();
    }
    *previous = selected
        .as_ref()
        .map(|(store, _)| Arc::downgrade(store))
        .unwrap_or_default();
    selected
}

#[irori_core::async_trait]
impl p::BattleNetPort for Port {
    fn friends_enabled(&self) -> bool {
        self.selected().is_some()
    }
    fn friends_identity(&self) -> Option<(String, u64)> {
        self.selected().map(|(_, identity)| identity)
    }
    async fn friends(&self, force: bool) -> Result<Option<p::BattleNetFriends>> {
        let Some((store, identity)) = self.selected() else {
            return Ok(None);
        };
        let result = store.friends(force).await;
        if self.friends_identity() != Some(identity) {
            return Ok(None);
        }
        Ok(result?.map(|s| p::BattleNetFriends {
            list: s.list.into_iter().map(friend).collect(),
            read_at: s.read_at,
        }))
    }
}
fn friend(f: irori_battlenet::BattleNetFriend) -> p::BattleNetFriend {
    let state = match f.state {
        S::Online => P::Online,
        S::Away => P::Away,
        S::Busy => P::Busy,
        S::Offline => P::Offline,
    };
    p::BattleNetFriend {
        account_id: f.account_id,
        battle_tag: f.battle_tag,
        // Real IDs and private notes never enter the UI.
        full_name: None,
        state,
        playing: f.playing,
        favorite: f.favorite,
        note: None,
    }
}

#[cfg(test)]
mod tests;

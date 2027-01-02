//! Battle.net store port backed by `MultiAccountStore<irori_battlenet::BattleNetStore>`.
use anyhow::Result;
use irori_battlenet::{BattleNetOnlineState as S, BattleNetStore};
use irori_core::Store as _;
use irori_services::MultiAccountStore;
use irori_ui::store_ports::battlenet::{self as p, BattleNetOnlineState as P};
use std::path::PathBuf;
use std::sync::Arc;
struct Port(Arc<MultiAccountStore<BattleNetStore>>);
pub(super) fn new(s: Arc<MultiAccountStore<BattleNetStore>>) -> Arc<dyn p::BattleNetPort> {
    Arc::new(Port(s))
}
#[irori_core::async_trait]
impl p::BattleNetPort for Port {
    fn friends_enabled(&self) -> bool {
        (&*self.0).into_iter().any(|s| s.friends_enabled())
    }
    async fn friends(&self, force: bool) -> Result<Option<p::BattleNetFriends>> {
        let s = (&*self.0).into_iter().find(|s| s.friends_enabled());
        let s = s.unwrap_or_else(|| self.0.main());
        Ok(s.friends(force).await?.map(|s| p::BattleNetFriends {
            list: s.list.into_iter().map(friend).collect(),
            read_at: s.read_at,
        }))
    }
    async fn rescan_local(&self) -> Result<bool> {
        self.0.rescan_local().await
    }
    async fn adopt_prefix(&self, prefix: PathBuf) -> Result<usize> {
        self.0.main().adopt_prefix(&prefix).await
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
        full_name: f.full_name,
        state,
        playing: f.playing,
        favorite: f.favorite,
        note: f.note,
    }
}

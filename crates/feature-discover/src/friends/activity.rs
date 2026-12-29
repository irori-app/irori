//! Stable identity, per-provider snapshots and selection shared by both surfaces.
use std::sync::Arc;

use gpui_kit::{App, Context};
use irori_ui::store_ports::{
    battlenet::BattleNetPort,
    launchers::{LauncherKind, LaunchersPort},
    steam::SteamPort,
};

use super::{
    FriendsDialog, FriendsSource as Source, Load, battlenet, first_tab, steam, tabs, xbox,
};

#[derive(PartialEq, Eq)]
pub(super) struct Owners {
    pub steam: Option<(u64, u64)>,
    xbox: Option<(String, u64)>,
    xbox_available: bool,
    battlenet: Option<(String, u64)>,
    enabled: bool,
    pub offline: bool,
}

impl Owners {
    pub fn read(
        steam: &Option<Arc<dyn SteamPort>>,
        xbox: &Option<Arc<dyn LaunchersPort>>,
        battle: &Option<Arc<dyn BattleNetPort>>,
        cx: &App,
    ) -> Self {
        Self {
            steam: steam.as_ref().and_then(|s| s.friends_identity()),
            xbox: xbox.as_ref().and_then(|x| x.xbox_friends_identity()),
            xbox_available: xbox
                .as_ref()
                .is_some_and(|x| x.xbox_account_status().available),
            battlenet: battle.as_ref().and_then(|b| b.friends_identity()),
            enabled: battle.as_ref().is_some_and(|b| b.friends_enabled()),
            offline: cx.try_global::<irori_ui::Models>().is_some()
                && irori_ui::models::working_offline(cx),
        }
    }

    pub fn tabs(&self, hub: bool, steam: bool) -> Vec<Source> {
        let mut sources = tabs(steam, self.xbox_available, self.enabled);
        if hub {
            sources.insert(0, Source::All);
        }
        sources
    }

    pub fn connected(&self) -> Vec<Source> {
        let mut sources = tabs(self.steam.is_some(), self.xbox.is_some(), self.enabled);
        sources.pop();
        sources
    }
}

#[derive(Default)]
pub(super) struct Apps {
    pub xbox: bool,
    pub battle: bool,
}

/// Local launcher detection can touch the filesystem and registry.
pub(super) fn probe_apps(port: Arc<dyn LaunchersPort>, cx: &mut Context<FriendsDialog>) {
    let task = irori_ui::state::run_infallible(cx, async move {
        let app = port.xbox_status();
        Apps {
            xbox: app.supported && app.app_installed,
            battle: port
                .statuses()
                .iter()
                .any(|s| s.launcher == LauncherKind::BattleNet && s.installed),
        }
    });
    cx.spawn(async move |this, cx| {
        if let Some(apps) = task.await {
            this.update(cx, |this, cx| {
                this.apps = apps;
                cx.notify();
            })
            .ok();
        }
    })
    .detach();
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Key {
    Steam(u64),
    Xbox(String),
    Battle(u64),
}

impl Key {
    pub fn network(&self) -> &'static str {
        match self {
            Self::Steam(_) => "Steam",
            Self::Xbox(_) => "Xbox",
            Self::Battle(_) => "Battle.net",
        }
    }
}

pub(super) struct Row {
    pub key: Key,
    pub index: usize,
    rank: u8,
    name: String,
}

#[derive(Default)]
pub(super) struct Activity {
    pub rows: Vec<Row>,
    pub selected: usize,
    pub online: usize,
    pub total: usize,
}

impl Activity {
    fn push(&mut self, key: Key, index: usize, name: &str, game: Option<&str>, online: bool) {
        let rank = if game.is_some() {
            0
        } else if online {
            1
        } else {
            2
        };
        self.rows.push(Row {
            key,
            index,
            rank,
            name: name.to_lowercase(),
        });
    }

    fn filter(&mut self, needle: &str, only_online: bool, previous: Option<&Key>) {
        self.total = self.rows.len();
        self.online = self.rows.iter().filter(|r| r.rank < 2).count();
        self.rows
            .retain(|r| (!only_online || r.rank < 2) && r.name.contains(needle));
        self.rows
            .sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.name.cmp(&b.name)));
        self.selected = previous
            .and_then(|key| self.rows.iter().position(|r| r.key == *key))
            .unwrap_or(0);
    }

    pub fn current(&self) -> Option<&Row> {
        self.rows.get(self.selected)
    }
}

impl FriendsDialog {
    /// Rebuild at snapshot/filter boundaries, never during a normal frame.
    pub(super) fn rebuild(&mut self, cx: &App) {
        let mut a = Activity::default();
        if matches!(self.tab, Source::Steam | Source::All)
            && let Load::Ready(data) = &self.steam_friends
        {
            for (i, f) in data.list.iter().enumerate() {
                a.push(
                    Key::Steam(f.steamid),
                    i,
                    &f.name,
                    f.playing.as_ref().map(|g| g.1.as_str()),
                    steam::is_online(f),
                );
            }
        }
        if matches!(self.tab, Source::Xbox | Source::All)
            && let Load::Ready(data) = &self.xbox_friends
        {
            for (i, f) in data.list.iter().enumerate() {
                a.push(
                    Key::Xbox(f.xuid.clone()),
                    i,
                    &f.gamertag,
                    f.playing.as_deref(),
                    xbox::is_online(f),
                );
            }
        }
        if matches!(self.tab, Source::BattleNet | Source::All)
            && let Load::Ready(data) = &self.battlenet_friends
        {
            for (i, f) in data.list.iter().enumerate() {
                a.push(
                    Key::Battle(f.account_id),
                    i,
                    &f.battle_tag,
                    f.playing.as_deref(),
                    battlenet::is_online(f),
                );
            }
        }
        a.filter(
            &self.search.read(cx).value().trim().to_lowercase(),
            self.online,
            self.activity.current().map(|r| &r.key),
        );
        self.activity = a;
    }

    /// Discard outstanding responses and sensitive content on an account boundary.
    pub(super) fn sync_accounts(&mut self, cx: &mut Context<Self>) -> bool {
        let next = Owners::read(&self.steam, &self.xbox, &self.battlenet, cx);
        if next == self.owners {
            return false;
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.requests.clear();
        self.refreshing.clear();
        self.keyboard = None;
        self.chat = None;
        self.steam_friends = Load::Idle;
        self.xbox_friends = Load::Idle;
        self.battlenet_friends = Load::Idle;
        self.activity = Activity::default();
        self.tabs = next.tabs(self.hub, self.steam.is_some());
        self.tab = first_tab(&self.tabs, self.tab);
        self.owners = next;
        self.reload(self.tab, false, cx);
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friends_same_name_keep_distinct_networks_and_selection() {
        let mut a = Activity::default();
        a.push(Key::Steam(12), 0, "DVA", None, false);
        a.push(Key::Xbox("12".into()), 0, "Dva", None, true);
        a.push(Key::Battle(12), 0, "Dva#1234", Some("Overwatch"), true);
        a.filter("dva", false, Some(&Key::Steam(12)));
        assert_eq!((a.online, a.total, a.selected), (2, 3, 2));
        assert!(matches!(
            a.rows.first().map(|r| &r.key),
            Some(Key::Battle(12))
        ));
        a.filter("dva", true, Some(&Key::Steam(12)));
        assert_eq!((a.rows.len(), a.selected), (2, 0));
    }
}

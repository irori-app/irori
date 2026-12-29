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

impl FriendsDialog {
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
        self.reset_groups(cx);
        self.reload_visible(false, cx);
        cx.notify();
        true
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Key {
    Group(Source),
    Steam(u64),
    Xbox(String),
    Battle(u64),
}

impl Key {
    pub fn source(&self) -> Source {
        match self {
            Self::Group(s) => *s,
            Self::Steam(_) => Source::Steam,
            Self::Xbox(_) => Source::Xbox,
            Self::Battle(_) => Source::BattleNet,
        }
    }
}

pub(super) struct Row {
    pub key: Key,
    // Index into the current provider snapshot, or Activity::groups for headings.
    pub index: usize,
}

#[derive(Default)]
pub(super) struct Group {
    pub total: usize,
    pub online: usize,
    pub shown: usize,
    pub expanded: bool,
}

#[derive(Default)]
pub(super) struct Activity {
    pub rows: Vec<Row>,
    groups: Vec<Group>,
    pub selected: usize,
    pub online: usize,
    pub total: usize,
}

#[derive(Default)]
struct Members {
    stats: Group,
    ranked: Vec<(u8, String, Row)>,
}

impl Members {
    fn push(&mut self, key: Key, index: usize, name: &str, playing: bool, online: bool) {
        let rank = if playing {
            0
        } else if online {
            1
        } else {
            2
        };
        self.stats.total += 1;
        self.stats.online += usize::from(rank < 2);
        self.ranked
            .push((rank, name.to_lowercase(), Row { key, index }));
    }
}

impl Activity {
    fn append(
        &mut self,
        source: Source,
        mut group: Members,
        needle: &str,
        online: bool,
        expanded: bool,
    ) {
        self.total += group.stats.total;
        self.online += group.stats.online;
        group
            .ranked
            .retain(|(rank, name, _)| (!online || *rank < 2) && name.contains(needle));
        if group.ranked.is_empty() && (!needle.is_empty() || online) {
            return;
        }
        group.stats.shown = group.ranked.len();
        group.stats.expanded = expanded;
        self.rows.push(Row {
            key: Key::Group(source),
            index: self.groups.len(),
        });
        self.groups.push(group.stats);
        if expanded {
            group
                .ranked
                .sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            self.rows
                .extend(group.ranked.into_iter().map(|(_, _, row)| row));
        }
    }

    pub fn current(&self) -> Option<&Row> {
        self.rows.get(self.selected)
    }

    pub fn group(&self, row: &Row) -> Option<&Group> {
        if matches!(row.key, Key::Group(_)) {
            self.groups.get(row.index)
        } else {
            None
        }
    }

    pub fn heading(&self, source: Source) -> Option<usize> {
        self.rows.iter().position(|r| r.key == Key::Group(source))
    }

    fn restore(&mut self, previous: &Key) {
        self.selected = self
            .rows
            .iter()
            .position(|r| r.key == *previous)
            .or_else(|| self.heading(previous.source()))
            .unwrap_or_default();
    }

    pub fn any_open(&self) -> bool {
        self.groups.iter().any(|g| g.expanded)
    }

    pub fn jump(&mut self, backwards: bool) {
        let Some(source) = self.current().map(|r| r.key.source()) else {
            return;
        };
        let Some(i) = self.heading(source) else {
            return;
        };
        let mut indices = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(idx, row)| matches!(row.key, Key::Group(_)).then_some(idx));
        self.selected = if backwards {
            indices
                .clone()
                .rfind(|&idx| idx < i)
                .or_else(|| indices.next_back())
                .unwrap_or(i)
        } else {
            indices.find(|&idx| idx > i).unwrap_or_default()
        };
    }
}

impl FriendsDialog {
    fn members(&self, source: Source) -> Members {
        let mut group = Members::default();
        match source {
            Source::Steam => {
                if let Load::Ready(data) = &self.steam_friends {
                    for (i, f) in data.list.iter().enumerate() {
                        group.push(
                            Key::Steam(f.steamid),
                            i,
                            &f.name,
                            f.playing.is_some(),
                            steam::is_online(f),
                        );
                    }
                }
            }
            Source::Xbox => {
                if let Load::Ready(data) = &self.xbox_friends {
                    for (i, f) in data.list.iter().enumerate() {
                        group.push(
                            Key::Xbox(f.xuid.clone()),
                            i,
                            &f.gamertag,
                            f.playing.is_some(),
                            xbox::is_online(f),
                        );
                    }
                }
            }
            Source::BattleNet => {
                if let Load::Ready(data) = &self.battlenet_friends {
                    for (i, f) in data.list.iter().enumerate() {
                        group.push(
                            Key::Battle(f.account_id),
                            i,
                            &f.battle_tag,
                            f.playing.is_some(),
                            battlenet::is_online(f),
                        );
                    }
                }
            }
            Source::All | Source::Other => {}
        }
        group
    }

    fn has_section(&self, source: Source) -> bool {
        self.tabs.contains(&source)
            || (self.hub && source == Source::BattleNet && self.battlenet.is_some())
    }

    pub(super) fn reset_groups(&mut self, cx: &App) {
        let connected = self.owners.connected();
        self.collapsed = [Source::Steam, Source::Xbox, Source::BattleNet]
            .into_iter()
            .filter(|s| self.has_section(*s))
            .filter(|s| {
                if self.hub {
                    self.owners.offline || !connected.contains(s)
                } else {
                    self.tab != *s
                }
            })
            .collect();
        self.filtered_collapsed.clear();
        self.info = self.tab == Source::Other;
        self.rebuild(cx);
        if let Some(index) = self.activity.heading(self.tab) {
            self.activity.selected = index;
        }
        self.scroll
            .scroll_to_item(self.activity.selected, gpui_kit::ScrollStrategy::Top);
    }

    pub(super) fn filters_available(&self) -> bool {
        !self.owners.offline
            && (self.owners.steam.is_some()
                || self.owners.xbox.is_some()
                || self.owners.enabled
                || matches!(self.steam_friends, Load::Ready(_))
                || matches!(self.xbox_friends, Load::Ready(_))
                || matches!(self.battlenet_friends, Load::Ready(_)))
    }

    pub(super) fn filtering(&self, cx: &App) -> bool {
        self.filters_available() && (self.online || !self.search.read(cx).value().trim().is_empty())
    }

    /// Keep a single virtual scroll across stores. Rebuild only on changes to
    /// snapshots, filters or disclosures, never on a normal render.
    pub(super) fn rebuild(&mut self, cx: &App) {
        // A hidden search field must never filter out the sign-in guidance.
        let (needle, online, closed) = if self.filtering(cx) {
            (
                self.search.read(cx).value().trim().to_lowercase(),
                self.online,
                &self.filtered_collapsed,
            )
        } else {
            (String::new(), false, &self.collapsed)
        };
        let mut next = Activity::default();
        for source in [Source::Steam, Source::Xbox, Source::BattleNet] {
            let members = self.members(source);
            if self.has_section(source) || members.stats.total > 0 {
                next.append(source, members, &needle, online, !closed.contains(&source));
            }
        }
        if let Some(previous) = self.activity.current() {
            next.restore(&previous.key);
        }
        self.activity = next;
        self.sizes = Default::default();
    }

    pub(super) fn toggle_all(&mut self, cx: &mut Context<Self>) {
        let close = self.activity.any_open();
        let closed = if self.filtering(cx) {
            &mut self.filtered_collapsed
        } else {
            &mut self.collapsed
        };
        closed.clear();
        if close {
            closed.extend(self.activity.rows.iter().filter_map(|r| match r.key {
                Key::Group(source) => Some(source),
                _ => None,
            }));
        }
        self.rebuild(cx);
        self.activity.selected = 0;
        self.scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    pub(super) fn toggle_group(&mut self, source: Source, cx: &mut Context<Self>) {
        let Some(header) = self.activity.heading(source) else {
            return;
        };
        self.activity.selected = header;
        let closed = if self.filtering(cx) {
            &mut self.filtered_collapsed
        } else {
            &mut self.collapsed
        };
        if closed.contains(&source) {
            closed.retain(|s| *s != source);
        } else {
            closed.push(source);
        }
        self.rebuild(cx);
        self.scroll
            .scroll_to_item(self.activity.selected, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roster(needle: &str, online: bool, steam_open: bool) -> Activity {
        let mut a = Activity::default();
        let mut steam = Members::default();
        steam.push(Key::Steam(12), 0, "DVA", false, false);
        steam.push(Key::Steam(5), 1, "Zed", true, true);
        a.append(Source::Steam, steam, needle, online, steam_open);
        let mut xbox = Members::default();
        xbox.push(Key::Xbox("12".into()), 0, "Dva", false, true);
        a.append(Source::Xbox, xbox, needle, online, true);
        a
    }

    #[test]
    fn friends_rank_within_each_store_and_keep_distinct_keys() {
        let mut a = roster("", false, true);
        assert_eq!((a.online, a.total), (2, 3));
        assert_eq!(
            a.rows.iter().map(|r| r.key.clone()).collect::<Vec<_>>(),
            [
                Key::Group(Source::Steam),
                Key::Steam(5),
                Key::Steam(12),
                Key::Group(Source::Xbox),
                Key::Xbox("12".into())
            ]
        );
        a.restore(&Key::Steam(12));
        assert_eq!(a.selected, 2);
        a.jump(false);
        assert_eq!(a.selected, 3);
        a.jump(true);
        assert_eq!(a.selected, 0);
        let filtered = roster("dva", true, true);
        assert_eq!(filtered.rows.len(), 2);
        assert_eq!(filtered.rows[0].key, Key::Group(Source::Xbox));
    }

    #[test]
    fn friends_collapsing_retains_totals_and_falls_back_to_own_header() {
        let mut a = roster("", false, false);
        a.restore(&Key::Steam(12));
        assert_eq!(a.selected, 0);
        assert_eq!((a.online, a.total, a.rows.len()), (2, 3, 3));
        a.restore(&Key::Xbox("12".into()));
        assert_eq!(a.selected, 2);
    }
}

//! Stable identity, per-provider snapshots and selection shared by both surfaces.
use std::{collections::BTreeMap, sync::Arc};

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
    pub(super) xbox: Option<(String, u64)>,
    xbox_available: bool,
    pub(super) battlenet: Option<(String, u64)>,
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
        self.social = Default::default();
        self.chat_drafts.clear();
        self.steam_friends = Load::Idle;
        self.xbox_friends = Load::Idle;
        self.battlenet_friends = Load::Idle;
        self.activity = Activity::default();
        self.artwork = Default::default();
        self.chosen_title = None;
        self.filter = Presence::All;
        self.filter_focus = false;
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
    Offline(Source),
    Steam(u64),
    Xbox(String),
    Battle(u64),
}

impl Key {
    pub fn source(&self) -> Source {
        match self {
            Self::Group(s) | Self::Offline(s) => *s,
            Self::Steam(_) => Source::Steam,
            Self::Xbox(_) => Source::Xbox,
            Self::Battle(_) => Source::BattleNet,
        }
    }
}

pub(super) struct Row {
    // A shortcut is another view of the same store snapshot. Keep its
    // navigation target separate without introducing a second identity.
    pub pinned: bool,
    pub key: Key,
    // Index in the provider snapshot or Activity::groups for section headings.
    pub index: usize,
}

impl Row {
    pub fn section(&self) -> Source {
        if self.pinned {
            Source::All
        } else {
            self.key.source()
        }
    }
}

#[derive(Default)]
pub(super) struct Group {
    pub total: usize,
    pub online: usize,
    pub shown: usize,
    pub expanded: bool,
    pub offline_count: usize,
    pub offline_expanded: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Presence {
    #[default]
    All,
    Online,
    Playing,
}

impl Presence {
    pub const OPTIONS: [Self; 3] = [Self::All, Self::Online, Self::Playing];

    pub fn step(self, backwards: bool) -> Self {
        let count = Self::OPTIONS.len();
        let next = (self as usize + if backwards { count - 1 } else { 1 }) % count;
        Self::OPTIONS.get(next).copied().unwrap_or_default()
    }
}

/// One activity per reported title, independent of platform. This does not
/// imply the players share a lobby or can play together.
pub(super) struct Game {
    pub steam: super::artwork::AppId,
    pub title: String,
    pub count: usize,
    pub names: Vec<String>,
    pub stores: Vec<Source>,
}

#[derive(Default)]
pub(super) struct Activity {
    pub games: Vec<Game>,
    pub playing: usize,
    pub rows: Vec<Row>,
    groups: Vec<Group>,
    pub selected: usize,
    pub online: usize,
    pub total: usize,
}

#[derive(Default)]
struct Members {
    stats: Group,
    ranked: Vec<Member>,
}

struct Member {
    row: Row,
    name: String,
    title: Option<String>,
    availability: Availability,
    favorite: bool,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Availability {
    Online,
    Unknown,
    Offline,
}

impl Availability {
    fn known(online: bool) -> Self {
        if online { Self::Online } else { Self::Offline }
    }
}

impl Members {
    fn exclude_pins(&mut self) {
        self.ranked.retain(|m| {
            if m.row.pinned {
                self.stats.total -= 1;
                self.stats.online -= usize::from(m.availability == Availability::Online);
                self.stats.offline_count -= usize::from(m.availability == Availability::Offline);
            }
            !m.row.pinned
        });
    }

    fn push(
        &mut self,
        key: Key,
        index: usize,
        name: &str,
        game: Option<&str>,
        availability: Availability,
        favorite: bool,
    ) {
        let availability = if game.is_some() {
            Availability::Online
        } else {
            availability
        };
        self.stats.total += 1;
        self.stats.online += usize::from(availability == Availability::Online);
        self.stats.offline_count += usize::from(availability == Availability::Offline);
        self.ranked.push(Member {
            row: Row {
                key,
                index,
                pinned: false,
            },
            name: name.to_lowercase(),
            title: game.map(|title| title.trim().to_lowercase()),
            availability,
            favorite,
        });
    }
}

impl Activity {
    /// Lift contacts out of their store only while Favorites is open.
    /// Collapsing Favorites, filtering and searching show the full store lists.
    fn append_pins(&mut self, mut pins: Vec<&Member>, expanded: bool) {
        if pins.is_empty() {
            return;
        }
        let online = pins
            .iter()
            .filter(|m| m.availability == Availability::Online)
            .count();
        self.rows.push(Row {
            key: Key::Group(Source::All),
            index: self.groups.len(),
            pinned: false,
        });
        self.groups.push(Group {
            total: pins.len(),
            shown: pins.len(),
            online,
            expanded,
            ..Default::default()
        });
        if expanded {
            self.total += pins.len();
            self.online += online;
            self.playing += pins.iter().filter(|m| m.title.is_some()).count();
            pins.sort_by(|a, b| {
                a.availability
                    .cmp(&b.availability)
                    .then_with(|| b.title.is_some().cmp(&a.title.is_some()))
                    .then_with(|| a.name.cmp(&b.name))
            });
            self.rows.extend(pins.into_iter().map(|m| Row {
                key: m.row.key.clone(),
                index: m.row.index,
                pinned: true,
            }));
        }
    }

    fn append(
        &mut self,
        source: Source,
        mut group: Members,
        needle: &str,
        filter: Presence,
        exact_game: bool,
        expanded: bool,
    ) {
        self.total += group.stats.total;
        self.online += group.stats.online;
        self.playing += group.ranked.iter().filter(|m| m.title.is_some()).count();
        group.ranked.retain(|m| {
            let included = match filter {
                Presence::All => true,
                Presence::Online => m.availability == Availability::Online,
                Presence::Playing => m.title.is_some(),
            };
            if exact_game {
                return included && m.title.as_deref() == Some(needle);
            }
            included
                && (m.name.contains(needle) || m.title.as_ref().is_some_and(|g| g.contains(needle)))
        });
        if group.ranked.is_empty() && (!needle.is_empty() || filter != Presence::All) {
            return;
        }
        group.stats.shown = group.ranked.len();
        group.stats.expanded = expanded;
        self.rows.push(Row {
            pinned: false,
            key: Key::Group(source),
            index: self.groups.len(),
        });
        // A short offline list fits inline. Long lists get their own toggle
        // so a large Steam roster cannot bury the next store. Searches reveal
        // matches directly, without changing the stored disclosure state.
        let fold_offline =
            group.stats.offline_count >= 4 && filter == Presence::All && needle.is_empty();
        let offline_expanded = group.stats.offline_expanded;
        self.groups.push(group.stats);
        if expanded {
            // Keep people playing the same title together, then surface the
            // store's own favorites within each status or game.
            group.ranked.sort_by(|a, b| {
                a.availability
                    .cmp(&b.availability)
                    .then_with(|| b.title.is_some().cmp(&a.title.is_some()))
                    .then_with(|| a.title.cmp(&b.title))
                    .then_with(|| b.favorite.cmp(&a.favorite))
                    .then_with(|| a.name.cmp(&b.name))
            });
            if fold_offline {
                let start = group
                    .ranked
                    .partition_point(|m| m.availability != Availability::Offline);
                self.rows.extend(group.ranked.drain(..start).map(|m| m.row));
                self.rows.push(Row {
                    pinned: false,
                    key: Key::Offline(source),
                    index: self.groups.len() - 1,
                });
                if !offline_expanded {
                    return;
                }
            }
            self.rows.extend(group.ranked.into_iter().map(|m| m.row));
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

    pub fn offline_group(&self, row: &Row) -> Option<&Group> {
        if matches!(row.key, Key::Offline(_)) {
            self.groups.get(row.index)
        } else {
            None
        }
    }

    pub fn heading(&self, source: Source) -> Option<usize> {
        self.rows.iter().position(|r| r.key == Key::Group(source))
    }

    fn restore(&mut self, previous: &Key, pinned: bool) {
        self.selected = self
            .rows
            .iter()
            .position(|r| r.key == *previous && r.pinned == pinned)
            .or_else(|| self.rows.iter().position(|r| r.key == *previous))
            .or_else(|| self.heading(previous.source()))
            .unwrap_or_default();
    }

    pub fn any_open(&self) -> bool {
        self.groups.iter().any(|g| g.expanded)
    }

    pub fn jump(&mut self, backwards: bool) {
        let Some(source) = self.current().map(Row::section) else {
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
    fn members(&self, source: Source, games: &mut BTreeMap<String, Game>) -> Members {
        let mut record = |title: Option<&str>, name: &str, app: Option<u32>| {
            let Some(title) = title.map(str::trim).filter(|g| !g.is_empty()) else {
                return;
            };
            let game = games.entry(title.to_lowercase()).or_insert_with(|| Game {
                title: title.to_owned(),
                steam: Default::default(),
                count: 0,
                names: Vec::new(),
                stores: Vec::new(),
            });
            game.steam.note(app);
            if !game.stores.contains(&source) {
                game.stores.push(source);
            }
            game.count += 1;
            if game.names.len() < 3 {
                game.names.push(name.to_owned());
            }
        };
        let mut group = Members::default();
        group.stats.offline_expanded = self.offline_open.contains(&source);
        match source {
            Source::Steam => {
                if let Load::Ready(data) = &self.steam_friends {
                    for (i, f) in data.list.iter().enumerate() {
                        if let Some(app) = self.steam_game
                            && !matches!(f.playing,Some((id,_)) if id==app && id!=0)
                        {
                            continue;
                        }
                        let title = f.playing.as_ref().map(|(_, title)| title.as_str());
                        record(title, &f.name, f.playing.as_ref().map(|(app, _)| *app));
                        group.push(
                            Key::Steam(f.steamid),
                            i,
                            &f.name,
                            title,
                            Availability::known(steam::is_online(f)),
                            false,
                        );
                    }
                }
            }
            Source::Xbox => {
                if let Load::Ready(data) = &self.xbox_friends {
                    for (i, f) in data.list.iter().enumerate() {
                        let title = f.playing.as_deref();
                        record(title, &f.gamertag, None);
                        group.push(
                            Key::Xbox(f.xuid.clone()),
                            i,
                            &f.gamertag,
                            title,
                            if f.state == irori_ui::store_ports::launchers::XboxOnlineState::Unknown
                            {
                                Availability::Unknown
                            } else {
                                Availability::known(xbox::is_online(f))
                            },
                            f.favorite,
                        );
                    }
                }
            }
            Source::BattleNet => {
                if let Load::Ready(data) = &self.battlenet_friends {
                    for (i, f) in data.list.iter().enumerate() {
                        let title = f.playing.as_deref();
                        record(title, &f.battle_tag, None);
                        group.push(
                            Key::Battle(f.account_id),
                            i,
                            &f.battle_tag,
                            title,
                            Availability::known(battlenet::is_online(f)),
                            f.favorite,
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
                    self.owners.offline
                        || !connected.contains(s)
                        || (self.mini && connected.first() != Some(s))
                } else {
                    self.tab != *s
                }
            })
            .collect();
        self.filtered_collapsed.clear();
        self.offline_open.clear();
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
        self.filters_available()
            && (self.filter != Presence::All || !self.search.read(cx).value().trim().is_empty())
    }

    /// Keep a single virtual scroll across stores. Rebuild only on changes to
    /// snapshots, filters or disclosures, never on a normal render.
    pub(super) fn rebuild(&mut self, cx: &App) {
        // A hidden search field must never filter out the sign-in guidance.
        let (needle, filter, closed) = if self.filtering(cx) {
            (
                self.search.read(cx).value().trim().to_lowercase(),
                self.filter,
                &self.filtered_collapsed,
            )
        } else {
            (String::new(), Presence::All, &self.collapsed)
        };
        let mut next = Activity::default();
        let mut games = BTreeMap::new();
        let mut by_store: Vec<_> = [Source::Steam, Source::Xbox, Source::BattleNet]
            .into_iter()
            .filter(|source| self.steam_game.is_none() || *source == Source::Steam)
            .map(|source| (source, self.members(source, &mut games)))
            .collect();
        if self.hub && self.steam_game.is_none() && filter == Presence::All && needle.is_empty() {
            let expanded = !closed.contains(&Source::All);
            let mut pins = Vec::new();
            for (_, group) in &mut by_store {
                for member in &mut group.ranked {
                    if self.is_favorite(&member.row.key) {
                        member.row.pinned = expanded;
                        pins.push(&*member);
                    }
                }
            }
            next.append_pins(pins, expanded);
        }
        for (source, mut members) in by_store {
            if !self.has_section(source) && members.stats.total == 0 {
                continue;
            }
            // Do not turn a fully pinned store into a signed-out/empty state.
            if members.stats.total > 0 {
                members.exclude_pins();
                if members.ranked.is_empty() {
                    continue;
                }
            }
            next.append(
                source,
                members,
                &needle,
                filter,
                self.chosen_title.is_some() && !needle.is_empty(),
                !closed.contains(&source),
            );
        }
        next.games = games.into_values().collect();
        next.games.sort_by_key(|game| std::cmp::Reverse(game.count));
        if let Some(previous) = self.activity.current() {
            next.restore(&previous.key, previous.pinned);
        }
        self.activity = next;
        self.sizes = Default::default();
    }

    pub(super) fn toggle_offline(&mut self, source: Source, cx: &mut Context<Self>) {
        let Some(index) = self
            .activity
            .rows
            .iter()
            .position(|r| r.key == Key::Offline(source))
        else {
            return;
        };
        self.filter_focus = false;
        self.activity.selected = index;
        if self.offline_open.contains(&source) {
            self.offline_open.retain(|s| *s != source);
        } else {
            self.offline_open.push(source);
        }
        self.rebuild(cx);
        self.scroll
            .scroll_to_item(self.activity.selected, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    pub(super) fn toggle_all(&mut self, cx: &mut Context<Self>) {
        self.filter_focus = false;
        let close = self.activity.any_open();
        if !self.filtering(cx) {
            self.offline_open.clear();
            if !close {
                self.offline_open
                    .extend(self.activity.rows.iter().map(|r| r.key.source()));
            }
        }
        let closed = if self.filtering(cx) {
            &mut self.filtered_collapsed
        } else {
            &mut self.collapsed
        };
        closed.clear();
        if close {
            // A fully pinned group may reappear when the favorites fold.
            if self.activity.heading(Source::All).is_some() {
                closed.extend([Source::All, Source::Steam, Source::Xbox, Source::BattleNet]);
            } else {
                closed.extend(self.activity.rows.iter().filter_map(|r| match r.key {
                    Key::Group(source) => Some(source),
                    _ => None,
                }));
            }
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
        self.filter_focus = false;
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
        let presence = if online {
            Presence::Online
        } else {
            Presence::All
        };
        let mut steam = Members::default();
        steam.push(Key::Steam(12), 0, "DVA", None, Availability::Offline, false);
        steam.push(
            Key::Steam(5),
            1,
            "Zed",
            Some("Quake"),
            Availability::Online,
            false,
        );
        a.append(Source::Steam, steam, needle, presence, false, steam_open);
        let mut xbox = Members::default();
        xbox.push(
            Key::Xbox("12".into()),
            0,
            "Dva",
            None,
            Availability::Online,
            false,
        );
        a.append(Source::Xbox, xbox, needle, presence, false, true);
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
        a.restore(&Key::Steam(12), false);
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
        a.restore(&Key::Steam(12), false);
        assert_eq!(a.selected, 0);
        assert_eq!((a.online, a.total, a.rows.len()), (2, 3, 3));
        a.restore(&Key::Xbox("12".into()), false);
        assert_eq!(a.selected, 2);
    }
}

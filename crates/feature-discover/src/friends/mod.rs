//! Shared Friends page and controller dialog. The aggregate view only queries
//! accounts already connected. Per-network views keep their sign-in guidance.
//! Requests and the optional Steam chat session belong to this view.

mod actions;
mod activity;
mod artwork;
mod battlenet;
mod chat;
mod controls;
mod favorites;
pub mod floating;
#[cfg(test)]
mod friends_tests;
mod groups;
#[cfg(test)]
mod hub_tests;
mod mini;
mod other;
mod panel;
mod person;
#[cfg(test)]
mod pin_tests;
mod pins;
mod playing;
mod scenery;
mod social;
mod steam;
mod xbox;

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::VirtualListScrollHandle;

use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, Pixels, SharedString, Size, Subscription,
    Task, Window, px,
};
use irori_core::{LoginApproval, SessionExpired};
use irori_ui::art::{LruImageCache, art_store};
use irori_ui::components::{ModalShellSpec, open_modal_shell};
use irori_ui::i18n::t;
use irori_ui::store_ports::battlenet::{BattleNetFriends, BattleNetPort};
use irori_ui::store_ports::launchers::{LaunchersPort, XboxFriends};
use irori_ui::store_ports::steam::{FriendLink, Friends, SteamPort};

use crate::common::notify_error;
use activity::{Activity, Owners};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AnyView, FocusHandle};
use irori_ui::gamepad::text_entry::Keyboard;

/// How often an open window asks its source again.
const REFRESH_EVERY: Duration = Duration::from_secs(3 * 60);

const ROW_REMS: f32 = 3.2;
const AVATAR_REMS: f32 = 2.35;

/// Give the management screens the Steam port, enabling its friends.
pub fn install_steam_store(store: Arc<dyn SteamPort>, cx: &mut App) {
    irori_ui::store_ports::install_steam_port(Some(store), cx);
}

pub(crate) fn steam_store(cx: &App) -> Option<Arc<dyn SteamPort>> {
    irori_ui::store_ports::steam_port(cx)
}

/// The requested starting point for the grouped friends list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FriendsSource {
    All,
    Steam,
    Xbox,
    BattleNet,
    /// Why other services' friends aren't listed.
    Other,
}

/// A Steam account is signed in.
pub fn steam_friends_available(cx: &App) -> bool {
    steam_store(cx).is_some_and(|s| s.has_account())
}

/// An Xbox account is signed in.
pub fn xbox_friends_available(cx: &App) -> bool {
    irori_ui::store_ports::launchers_port(cx).is_some_and(|s| s.has_xbox_account())
}

/// Opt-in Battle.net Friends is enabled and authorized.
pub fn battlenet_friends_available(cx: &App) -> bool {
    irori_ui::store_ports::battlenet_port(cx).is_some_and(|p| p.friends_enabled())
}

/// Whether the friends window has friends to show.
pub fn friends_available(cx: &App) -> bool {
    steam_friends_available(cx) || xbox_friends_available(cx) || battlenet_friends_available(cx)
}

fn make_view(source: FriendsSource, window: &mut Window, cx: &mut App) -> Entity<FriendsDialog> {
    let steam = steam_store(cx);
    let xbox = irori_ui::store_ports::launchers_port(cx);
    let battlenet = irori_ui::store_ports::battlenet_port(cx);
    cx.new(|cx| FriendsDialog::new(steam, xbox, battlenet, source, window, cx))
}

/// Desktop destination. Dropping the page cancels refresh and chat.
pub fn friends_page(window: &mut Window, cx: &mut App) -> AnyView {
    let view = make_view(FriendsSource::All, window, cx);
    view.update(cx, |v, _| v.page = true);
    floating::page_opened(&view, window, cx);
    view.into()
}

/// Open the friends window with Steam expanded.
pub fn open_steam_friends_dialog(window: &mut Window, cx: &mut App) {
    open_friends_dialog(FriendsSource::Steam, window, cx);
}

/// Open the friends window at the requested store.
pub fn open_friends_dialog(source: FriendsSource, window: &mut Window, cx: &mut App) {
    open_dialog(source, None, window, cx);
}

pub(super) fn open_game_friends(app: u32, window: &mut Window, cx: &mut App) {
    if app != 0 {
        open_dialog(FriendsSource::All, Some(app), window, cx);
    }
}

fn open_dialog(source: FriendsSource, game: Option<u32>, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let view = if let Some(app) = game {
        // A game-specific dialog only needs the Steam port. No launcher
        // probing or other networks' rosters are needed for this route.
        let steam = steam_store(cx);
        cx.new(|cx| {
            let mut v = FriendsDialog::new(steam, None, None, source, window, cx);
            v.steam_game = Some(app);
            v
        })
    } else {
        make_view(source, window, cx)
    };
    let focus = view.read(cx).focus.clone();
    open_modal_shell(
        ModalShellSpec {
            icon: Some((
                gpui_kit::assets::IconName::Users,
                irori_ui::components::PillTone::Primary,
            )),
            ..ModalShellSpec::new(
                if game.is_some() {
                    t("manage.friends.now_playing")
                } else {
                    t("manage.friends.title")
                },
                46.,
            )
        },
        Rc::new(move |_, _| view.clone().into_any_element()),
        None,
        window,
        cx,
    );
    window.defer(cx, move |w, cx| focus.focus(w, cx));
}

/// Available entry points. "Other sources" is always last.
pub(crate) fn tabs(steam: bool, xbox: bool, battlenet: bool) -> Vec<FriendsSource> {
    let mut tabs = Vec::new();
    if steam {
        tabs.push(FriendsSource::Steam);
    }
    if xbox {
        tabs.push(FriendsSource::Xbox);
    }
    if battlenet {
        tabs.push(FriendsSource::BattleNet);
    }
    tabs.push(FriendsSource::Other);
    tabs
}

/// Start at the requested source if available, otherwise the first one.
pub(crate) fn first_tab(tabs: &[FriendsSource], wanted: FriendsSource) -> FriendsSource {
    if tabs.contains(&wanted) {
        wanted
    } else {
        tabs.first().copied().unwrap_or(FriendsSource::Other)
    }
}

enum Load<T> {
    Idle,
    Loading,
    Ready(T),
    Failed(SharedString),
}

impl<T> Load<T> {
    fn failure(&self) -> Option<SharedString> {
        match self {
            Load::Failed(message) => Some(message.clone()),
            _ => None,
        }
    }
}

pub(crate) struct FriendsDialog {
    social: social::Social,
    steam: Option<Arc<dyn SteamPort>>,
    xbox: Option<Arc<dyn LaunchersPort>>,
    battlenet: Option<Arc<dyn BattleNetPort>>,
    pub(super) tabs: Vec<FriendsSource>,
    tab: FriendsSource,
    steam_friends: Load<Friends>,
    xbox_friends: Load<XboxFriends>,
    battlenet_friends: Load<BattleNetFriends>,
    page: bool,
    mini: bool,
    detached: bool,
    hub: bool,
    focus: FocusHandle,
    scroll: VirtualListScrollHandle,
    search: Entity<InputState>,
    language: irori_ui::i18n::LanguageStamp,
    filter: activity::Presence,
    filter_focus: bool,
    chosen_title: Option<String>,
    owners: Owners,
    epoch: u64,
    activity: Activity,
    artwork: artwork::RailArt,
    chat: Option<chat::Chat>,
    chat_drafts: std::collections::VecDeque<(u64, String)>,
    favorites: favorites::Favorites,
    steam_game: Option<u32>,
    keyboard: Option<Box<dyn Keyboard>>,
    apps: activity::Apps,
    /// Sources being asked now.
    refreshing: Vec<FriendsSource>,
    requests: std::collections::HashMap<FriendsSource, Task<()>>,
    sizes: Rc<Vec<Size<Pixels>>>,
    sized_for: Pixels,
    compact_rows: bool,
    collapsed: Vec<FriendsSource>,
    offline_open: Vec<FriendsSource>,
    filtered_collapsed: Vec<FriendsSource>,
    info: bool,
    images: Entity<LruImageCache>,
    refresh: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl FriendsDialog {
    pub(crate) fn new(
        steam: Option<Arc<dyn SteamPort>>,
        xbox: Option<Arc<dyn LaunchersPort>>,
        battlenet: Option<Arc<dyn BattleNetPort>>,
        source: FriendsSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        // Xbox requires sign-in support. Direct access to Battle.net Friends
        // requires opt-in, but the hub can still show its setup instructions.
        let owners = Owners::read(&steam, &xbox, &battlenet, cx);
        let hub = source == FriendsSource::All;
        let tabs = owners.tabs(hub, steam.is_some());
        let tab = first_tab(&tabs, source);
        let refresh = cx.spawn_in(window, async move |this, cx| {
            let mut force = false;
            loop {
                if this
                    .update(cx, |this, cx| {
                        if !force {
                            this.reload_visible(false, cx);
                        } else {
                            this.tick_auto_refresh(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
                force = true;
                cx.background_executor().timer(REFRESH_EVERY).await;
            }
        });
        let art = art_store(cx);
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.friends.search")));
        let mut subscriptions = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    if this.chosen_title.as_deref() != Some(input.read(cx).value().as_ref()) {
                        this.chosen_title = None;
                    }
                    this.filtered_collapsed.clear();
                    this.rebuild(cx);
                    this.scroll
                        .scroll_to_item(this.activity.selected, gpui_kit::ScrollStrategy::Top);
                    cx.notify();
                }
            }),
        ];
        if let Some(models) = cx.try_global::<irori_ui::Models>().cloned() {
            subscriptions.push(cx.observe(&models.library, |this, _, cx| {
                if (this.page || this.mini || this.detached) && !this.activity.games.is_empty() {
                    cx.notify();
                }
            }));
            subscriptions.push(cx.observe(&models.accounts, |this, _, cx| {
                this.sync_accounts(cx);
            }));
            subscriptions.push(cx.observe(&models.settings, |this, _, cx| {
                if !this.sync_accounts(cx) && (this.page || this.mini || this.detached) {
                    cx.notify();
                }
            }));
        }
        if let Some(store) = xbox.clone() {
            activity::probe_apps(store, cx);
        }
        let mut view = Self {
            page: false,
            mini: false,
            detached: false,
            hub,
            focus: cx.focus_handle(),
            scroll: VirtualListScrollHandle::new(),
            search,
            language: Default::default(),
            filter: activity::Presence::All,
            filter_focus: false,
            chosen_title: None,
            owners,
            epoch: 0,
            activity: Activity::default(),
            artwork: Default::default(),
            chat: None,
            social: Default::default(),
            chat_drafts: Default::default(),
            favorites: favorites::Favorites::read(cx),
            steam_game: None,
            keyboard: None,
            apps: activity::Apps::default(),
            steam,
            xbox,
            battlenet,
            tabs,
            tab,
            steam_friends: Load::Idle,
            xbox_friends: Load::Idle,
            battlenet_friends: Load::Idle,
            refreshing: Vec::new(),
            requests: Default::default(),
            sizes: Rc::default(),
            sized_for: px(0.),
            compact_rows: false,
            collapsed: Vec::new(),
            offline_open: Vec::new(),
            filtered_collapsed: Vec::new(),
            info: false,
            images: LruImageCache::new(48, cx),
            refresh: Some(refresh),
            _subscriptions: subscriptions,
        };
        view.reset_groups(cx);
        view
    }

    fn reload_visible(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.refresh.is_none() {
            return;
        }
        self.reload(FriendsSource::All, force, cx);
        if !self.hub && !self.owners.connected().contains(&self.tab) {
            self.reload(self.tab, force, cx);
        }
    }

    /// Whether automatic periodic refreshes are paused for `source`.
    /// Battle.net pauses on any failure (checkpoint, expired token, opt-out,
    /// or network error) so an open dialog never hammers BGS until the user
    /// clicks Refresh.
    pub(crate) fn auto_refresh_paused(&self, source: FriendsSource) -> bool {
        source == FriendsSource::BattleNet && matches!(self.battlenet_friends, Load::Failed(_))
    }

    pub(crate) fn tick_auto_refresh(&mut self, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) {
            return;
        }
        for source in self.owners.connected() {
            if !self.auto_refresh_paused(source) {
                self.reload(source, true, cx);
            }
        }
    }

    /// Ask `source` for its friends (again, with `force`).
    fn reload(&mut self, source: FriendsSource, force: bool, cx: &mut Context<Self>) {
        if self.owners.offline || self.refreshing.contains(&source) {
            return;
        }
        match source {
            FriendsSource::All => {
                for s in self.owners.connected() {
                    if force || !self.auto_refresh_paused(s) {
                        self.reload(s, force, cx);
                    }
                }
                return;
            }
            FriendsSource::Steam => {
                let Some(store) = self.steam.clone() else {
                    return;
                };
                if matches!(self.steam_friends, Load::Idle) {
                    self.steam_friends = Load::Loading;
                }
                let task = irori_ui::run(cx, async move { store.friends(force).await });
                self.finish(source, cx, task, |this, result| {
                    if let Ok(snapshot) = &result
                        && this.chat.as_ref().is_some_and(|chat| {
                            !snapshot.as_ref().is_some_and(|data| {
                                data.list.iter().any(|row| row.steamid == chat.friend)
                            })
                        })
                    {
                        this.chat = None;
                        this.keyboard = None;
                    }
                    this.steam_friends = match result {
                        Ok(Some(friends)) => Load::Ready(friends),
                        Ok(None) => Load::Failed(t("manage.friends.signed_out")),
                        Err(_) => Load::Failed(t("manage.friends.failed")),
                    }
                });
            }
            FriendsSource::Xbox => {
                let Some(store) = self.xbox.clone() else {
                    return;
                };
                if matches!(self.xbox_friends, Load::Idle) {
                    self.xbox_friends = Load::Loading;
                }
                let task = irori_ui::run(cx, async move { store.xbox_friends(force).await });
                self.finish(source, cx, task, |this, result| {
                    this.xbox_friends = match result {
                        Ok(Some(friends)) => Load::Ready(friends),
                        Ok(None) => Load::Failed(t("manage.friends.xbox.signed_out")),
                        Err(_) => Load::Failed(t("manage.friends.failed")),
                    }
                });
            }
            FriendsSource::BattleNet => {
                let Some(store) = self.battlenet.clone() else {
                    return;
                };
                if matches!(self.battlenet_friends, Load::Idle | Load::Failed(_)) {
                    self.battlenet_friends = Load::Loading;
                }
                let task = irori_ui::run(cx, async move { store.friends(force).await });
                self.finish(source, cx, task, |this, result| {
                    this.battlenet_friends = match result {
                        Ok(Some(friends)) => Load::Ready(friends),
                        Ok(None) => Load::Failed(t("manage.friends.battlenet.signed_out")),
                        Err(e) => Load::Failed(battlenet_error_message(&e)),
                    }
                });
            }
            FriendsSource::Other => return,
        }
        self.refreshing.push(source);
        cx.notify();
    }

    fn finish<T: 'static>(
        &mut self,
        source: FriendsSource,
        cx: &mut Context<Self>,
        task: irori_ui::BackendTask<anyhow::Result<T>>,
        apply: impl FnOnce(&mut Self, anyhow::Result<T>) + 'static,
    ) {
        let epoch = self.epoch;
        let task = task.abort_on_drop();
        let request = cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.epoch != epoch || this.sync_accounts(cx) {
                    return;
                }
                this.refreshing.retain(|s| *s != source);
                apply(this, result);
                this.rebuild(cx);
                cx.notify();
            })
            .ok();
        });
        self.requests.insert(source, request);
    }

    /// Show `friends` as if Steam had sent them (tests).
    #[cfg(test)]
    pub(crate) fn show(&mut self, friends: Friends, cx: &mut Context<Self>) {
        self.steam_friends = Load::Ready(friends);
        self.rebuild(cx);
        cx.notify();
    }

    /// Show `friends` as if Xbox had sent them (tests).
    #[cfg(test)]
    pub(crate) fn show_xbox(&mut self, friends: XboxFriends, cx: &mut Context<Self>) {
        self.xbox_friends = Load::Ready(friends);
        self.rebuild(cx);
        cx.notify();
    }

    /// Show `friends` as if Battle.net had sent them (tests).
    #[cfg(test)]
    pub(crate) fn show_battlenet(&mut self, friends: BattleNetFriends, cx: &mut Context<Self>) {
        self.battlenet_friends = Load::Ready(friends);
        self.rebuild(cx);
        cx.notify();
    }

    /// Switch tabs (tests).
    #[cfg(test)]
    pub(crate) fn show_tab(&mut self, tab: FriendsSource, cx: &mut Context<Self>) {
        self.info = tab == FriendsSource::Other;
        cx.notify();
    }

    /// The tabs and the one shown (tests).
    #[cfg(test)]
    pub(crate) fn shown_tabs(&self) -> (Vec<FriendsSource>, FriendsSource) {
        (self.tabs.clone(), self.tab)
    }

    /// Trigger a manual refresh of the active tab (tests).
    #[cfg(test)]
    pub(crate) fn manual_refresh(&mut self, cx: &mut Context<Self>) {
        self.reload(self.tab, true, cx);
    }

    /// The error the shown tab explains, if any (tests).
    #[cfg(test)]
    pub(crate) fn failure(&self) -> Option<SharedString> {
        match self.tab {
            FriendsSource::Steam => self.steam_friends.failure(),
            FriendsSource::Xbox => self.xbox_friends.failure(),
            FriendsSource::BattleNet => self.battlenet_friends.failure(),
            FriendsSource::All | FriendsSource::Other => None,
        }
    }

    fn open_steam_link(&self, link: FriendLink, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = self.steam.clone() else {
            return;
        };
        let owner = self.owners.steam;
        let task = irori_ui::run(cx, async move {
            anyhow::ensure!(store.friends_identity() == owner, "Steam account changed");
            store.open_friend_link(link).await
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await {
                cx.update(|window, cx| {
                    notify_error(t("manage.friends.open_failed"), &e, window, cx)
                })
                .ok();
            }
        })
        .detach();
    }
}

/// Format a Battle.net friends failure for display without leaking internal
/// WebSocket/protobuf chains or showing Microsoft-specific approval wording.
pub(super) fn battlenet_error_message(err: &anyhow::Error) -> SharedString {
    if LoginApproval::of(err).is_some() {
        t("manage.friends.battlenet.checkpoint")
    } else if SessionExpired::of(err).is_some() {
        t("manage.friends.battlenet.expired")
    } else {
        t("manage.friends.battlenet.load_failed")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_follow_the_stores_irori_has() {
        use FriendsSource::*;
        assert_eq!(tabs(true, true, true), [Steam, Xbox, BattleNet, Other]);
        assert_eq!(tabs(true, true, false), [Steam, Xbox, Other]);
        assert_eq!(tabs(false, true, false), [Xbox, Other]);
        assert_eq!(tabs(false, false, true), [BattleNet, Other]);
        assert_eq!(tabs(false, false, false), [Other]);
        assert_eq!(first_tab(&tabs(true, true, true), BattleNet), BattleNet);
        assert_eq!(first_tab(&tabs(true, true, false), Xbox), Xbox);
        assert_eq!(first_tab(&tabs(false, true, false), Steam), Xbox);
        assert_eq!(first_tab(&tabs(false, false, false), Steam), Other);
    }

    #[test]
    fn every_other_source_is_explained() {
        let ids: Vec<&str> = other::SOURCES.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, ["discord", "epic", "gog", "launchers"]);
    }
}

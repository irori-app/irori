//! The friends window: the friends of the accounts Irori reaches through a
//! service that lets other programs read them, one tab each, and "Other
//! sources" saying why the rest aren't listed.
//!
//! * Steam: the signed-in account's friends, their online state and game,
//!   with Steam's own ways to reach them (its friends list, a chat, joining
//!   a lobby or server Steam reports).
//! * Xbox: the people the Xbox account follows, through Microsoft's
//!   documented Xbox Live social, profile and presence services. Read only.
//! * Battle.net: opt-in read-only friends list via on-demand BGS snapshots
//!   while this window is open (when Login services and Friends are enabled).
//!
//! A source is asked when its tab shows, on Refresh and every
//! [`REFRESH_EVERY`] while the window stays open on it; closing it stops
//! that. The stores keep an answer for a minute in memory and drop it at
//! sign-out, so reopening at once asks nothing.

mod battlenet;
#[cfg(test)]
mod friends_tests;
mod other;
mod steam;
mod xbox;

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
    v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Hsla, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Pixels, Render, SharedString, Size, Styled as _,
    StyledImage as _, Subscription, Task, Window, div, px, rems, size,
};
use irori_core::{LoginApproval, SessionExpired};
use irori_ui::art::{LruImageCache, art_store};
use irori_ui::components::{ModalShellSpec, art_img, open_modal_shell, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::battlenet::{BattleNetFriends, BattleNetPort};
use irori_ui::store_ports::launchers::{LaunchersPort, XboxFriends};
use irori_ui::store_ports::steam::{FriendLink, Friends, SteamPort};

use crate::common::notify_error;

/// How often an open window asks its source again.
const REFRESH_EVERY: Duration = Duration::from_secs(3 * 60);

const ROW_REMS: f32 = 3.5;
const AVATAR_REMS: f32 = 2.25;

/// Give the management screens the Steam port, enabling its friends.
pub fn install_steam_store(store: Arc<dyn SteamPort>, cx: &mut App) {
    irori_ui::store_ports::install_steam_port(Some(store), cx);
}

pub(crate) fn steam_store(cx: &App) -> Option<Arc<dyn SteamPort>> {
    irori_ui::store_ports::steam_port(cx)
}

/// Where friends come from: a tab of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FriendsSource {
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

/// Open the friends window on Steam's tab.
pub fn open_steam_friends_dialog(window: &mut Window, cx: &mut App) {
    open_friends_dialog(FriendsSource::Steam, window, cx);
}

/// Open the friends window on `source`'s tab (or the first one there is).
pub fn open_friends_dialog(source: FriendsSource, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let steam = steam_store(cx);
    let xbox = irori_ui::store_ports::launchers_port(cx);
    let battlenet = irori_ui::store_ports::battlenet_port(cx);
    let view = cx.new(|cx| FriendsDialog::new(steam, xbox, battlenet, source, window, cx));
    open_modal_shell(
        ModalShellSpec::new(t("manage.friends.title"), 34.),
        Rc::new(move |_, _| view.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

/// The tabs for the stores Irori has: a store that can't show friends
/// (no Steam store, no Microsoft app to sign in to Xbox with, Battle.net
/// friends not enabled) has none. "Other sources" is always last.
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

/// The tab to open on: the one asked for when shown, else the first.
pub(crate) fn first_tab(tabs: &[FriendsSource], wanted: FriendsSource) -> FriendsSource {
    if tabs.contains(&wanted) {
        wanted
    } else {
        tabs[0]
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
    steam: Option<Arc<dyn SteamPort>>,
    xbox: Option<Arc<dyn LaunchersPort>>,
    battlenet: Option<Arc<dyn BattleNetPort>>,
    pub(super) tabs: Vec<FriendsSource>,
    tab: FriendsSource,
    steam_friends: Load<Friends>,
    xbox_friends: Load<XboxFriends>,
    battlenet_friends: Load<BattleNetFriends>,
    /// Sources being asked now.
    refreshing: Vec<FriendsSource>,
    sizes: Rc<Vec<Size<Pixels>>>,
    sized_for: (FriendsSource, usize, Pixels),
    images: Entity<LruImageCache>,
    _refresh: Task<()>,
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
        // Xbox has a tab when Irori can sign in to it at all; Battle.net has
        // a tab only when opt-in Friends is enabled and authorized.
        let xbox = xbox.filter(|x| x.xbox_account_status().available);
        let battlenet = battlenet.filter(|b| b.friends_enabled());
        let tabs = tabs(steam.is_some(), xbox.is_some(), battlenet.is_some());
        let tab = first_tab(&tabs, source);
        let refresh = cx.spawn_in(window, async move |this, cx| {
            let mut force = false;
            loop {
                if this
                    .update(cx, |this, cx| {
                        if !force {
                            this.reload(this.tab, false, cx);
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
        Self {
            steam,
            xbox,
            battlenet,
            tabs,
            tab,
            steam_friends: Load::Idle,
            xbox_friends: Load::Idle,
            battlenet_friends: Load::Idle,
            refreshing: Vec::new(),
            sizes: Rc::default(),
            sized_for: (FriendsSource::Other, usize::MAX, px(0.)),
            images: LruImageCache::new(48, cx),
            _refresh: refresh,
            _subscriptions: vec![cx.observe(&art, |_, _, cx| cx.notify())],
        }
    }

    fn select(&mut self, tab: FriendsSource, cx: &mut Context<Self>) {
        self.tab = tab;
        let idle = match tab {
            FriendsSource::Steam => matches!(self.steam_friends, Load::Idle),
            FriendsSource::Xbox => matches!(self.xbox_friends, Load::Idle),
            FriendsSource::BattleNet => matches!(self.battlenet_friends, Load::Idle),
            FriendsSource::Other => false,
        };
        if idle {
            self.reload(tab, false, cx);
        }
        cx.notify();
    }

    /// Whether automatic periodic refreshes are paused for `source`.
    /// Battle.net pauses on any failure (checkpoint, expired token, opt-out,
    /// or network error) so an open dialog never hammers BGS until the user
    /// clicks Refresh.
    pub(crate) fn auto_refresh_paused(&self, source: FriendsSource) -> bool {
        source == FriendsSource::BattleNet && matches!(self.battlenet_friends, Load::Failed(_))
    }

    pub(crate) fn tick_auto_refresh(&mut self, cx: &mut Context<Self>) {
        if !self.auto_refresh_paused(self.tab) {
            self.reload(self.tab, true, cx);
        }
    }

    /// Ask `source` for its friends (again, with `force`).
    fn reload(&mut self, source: FriendsSource, force: bool, cx: &mut Context<Self>) {
        if self.refreshing.contains(&source) {
            return;
        }
        match source {
            FriendsSource::Steam => {
                let Some(store) = self.steam.clone() else {
                    return;
                };
                if matches!(self.steam_friends, Load::Idle) {
                    self.steam_friends = Load::Loading;
                }
                let task = irori_ui::run(cx, async move { store.friends(force).await });
                self.finish(source, cx, task, |this, result| {
                    this.steam_friends = match result {
                        Ok(Some(friends)) => Load::Ready(friends),
                        Ok(None) => Load::Failed(t("manage.friends.signed_out")),
                        Err(e) => Load::Failed(format!("{e:#}").into()),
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
                        Err(e) => Load::Failed(format!("{e:#}").into()),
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
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.refreshing.retain(|s| *s != source);
                apply(this, result);
                cx.notify();
            });
        })
        .detach();
    }

    /// Show `friends` as if Steam had sent them (tests).
    #[cfg(test)]
    pub(crate) fn show(&mut self, friends: Friends, cx: &mut Context<Self>) {
        self.steam_friends = Load::Ready(friends);
        cx.notify();
    }

    /// Show `friends` as if Xbox had sent them (tests).
    #[cfg(test)]
    pub(crate) fn show_xbox(&mut self, friends: XboxFriends, cx: &mut Context<Self>) {
        self.xbox_friends = Load::Ready(friends);
        cx.notify();
    }

    /// Show `friends` as if Battle.net had sent them (tests).
    #[cfg(test)]
    pub(crate) fn show_battlenet(&mut self, friends: BattleNetFriends, cx: &mut Context<Self>) {
        self.battlenet_friends = Load::Ready(friends);
        cx.notify();
    }

    /// Switch tabs (tests).
    #[cfg(test)]
    pub(crate) fn show_tab(&mut self, tab: FriendsSource, cx: &mut Context<Self>) {
        self.select(tab, cx);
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
            FriendsSource::Other => None,
        }
    }

    fn open_steam_link(&self, link: FriendLink, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = self.steam.clone() else {
            return;
        };
        let task = irori_ui::run(cx, async move { store.open_friend_link(link).await });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    notify_error(t("manage.friends.open_failed"), &e, window, cx)
                });
            }
        })
        .detach();
    }

    /// Rows of the shown tab, and how many are online.
    fn counts(&self) -> Option<(usize, usize)> {
        match self.tab {
            FriendsSource::Steam => match &self.steam_friends {
                Load::Ready(f) => Some((
                    f.list.len(),
                    f.list.iter().filter(|f| steam::is_online(f)).count(),
                )),
                _ => None,
            },
            FriendsSource::Xbox => match &self.xbox_friends {
                Load::Ready(f) => Some((
                    f.list.len(),
                    f.list.iter().filter(|f| xbox::is_online(f)).count(),
                )),
                _ => None,
            },
            FriendsSource::BattleNet => match &self.battlenet_friends {
                Load::Ready(f) => Some((
                    f.list.len(),
                    f.list.iter().filter(|f| battlenet::is_online(f)).count(),
                )),
                _ => None,
            },
            FriendsSource::Other => None,
        }
    }

    pub(super) fn render_friend_row(
        &self,
        row_id: String,
        (avatar_url, name, status, dot): (&str, String, SharedString, Hsla),
        trailing: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let avatar_size = rems(AVATAR_REMS);
        let avatar = (!avatar_url.is_empty())
            .then(|| art_img(avatar_url, physical_width(avatar_size, window), false, cx))
            .flatten();
        let theme = cx.theme();
        let selector = row_id.clone();
        h_flex()
            .id(ElementId::Name(row_id.into()))
            .debug_selector(move || selector.clone())
            .h(rems(ROW_REMS))
            .gap_3()
            .px_2()
            .items_center()
            .child(
                div()
                    .relative()
                    .size(avatar_size)
                    .flex_shrink_0()
                    .rounded(theme.radius)
                    .overflow_hidden()
                    .bg(theme.muted)
                    .when_some(avatar, |d, img| {
                        d.child(img.size_full().object_fit(ObjectFit::Cover))
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().min_w_0().truncate().font_medium().child(name))
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_1p5()
                            .items_center()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(div().size_2().flex_shrink_0().rounded_full().bg(dot))
                            .child(div().min_w_0().truncate().child(status)),
                    ),
            )
            .children(trailing)
            .into_any_element()
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match self.tab {
            FriendsSource::Steam => match &self.steam_friends {
                Load::Ready(f) => {
                    let rows = f.list[range.start..range.end.min(f.list.len())].to_vec();
                    rows.iter()
                        .map(|f| self.render_steam_row(f, window, cx))
                        .collect()
                }
                _ => Vec::new(),
            },
            FriendsSource::Xbox => match &self.xbox_friends {
                Load::Ready(f) => {
                    let rows = f.list[range.start..range.end.min(f.list.len())].to_vec();
                    rows.iter()
                        .map(|f| self.render_xbox_row(f, window, cx))
                        .collect()
                }
                _ => Vec::new(),
            },
            FriendsSource::BattleNet => match &self.battlenet_friends {
                Load::Ready(f) => {
                    let rows = f.list[range.start..range.end.min(f.list.len())].to_vec();
                    rows.iter()
                        .map(|f| self.render_battlenet_row(f, window, cx))
                        .collect()
                }
                _ => Vec::new(),
            },
            FriendsSource::Other => Vec::new(),
        }
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.tabs.len() > 1).then(|| {
            let selected = self.tabs.iter().position(|t| *t == self.tab).unwrap_or(0);
            TabBar::new("friends-sources")
                .segmented()
                .small()
                .selected_index(selected)
                .children(self.tabs.iter().map(|tab| {
                    Tab::new().label(match tab {
                        FriendsSource::Steam => SharedString::from("Steam"),
                        FriendsSource::Xbox => SharedString::from("Xbox"),
                        FriendsSource::BattleNet => SharedString::from("Battle.net"),
                        FriendsSource::Other => t("manage.friends.other.tab"),
                    })
                }))
                .on_click(cx.listener(|this, ix: &usize, _, cx| {
                    if let Some(tab) = this.tabs.get(*ix).copied() {
                        this.select(tab, cx);
                    }
                }))
                .into_any_element()
        })
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let tab = self.tab;
        let refreshing = self.refreshing.contains(&tab);
        h_flex()
            .gap_2()
            .items_center()
            .child(div().flex_1().min_w_0().text_sm().text_color(muted).child(
                match self.counts() {
                    Some((count, online)) => t_args(
                        "manage.friends.summary",
                        &[
                            ("online", &online.to_string()),
                            ("count", &count.to_string()),
                        ],
                    ),
                    None => SharedString::default(),
                },
            ))
            .child(
                Button::new("friends-refresh")
                    .small()
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .label(t("manage.friends.refresh"))
                    .loading(refreshing)
                    .disabled(refreshing)
                    .on_click(cx.listener(move |this, _, _, cx| this.reload(tab, true, cx))),
            )
            .when(tab == FriendsSource::Steam, |row| {
                row.child(
                    Button::new("friends-open-steam")
                        .small()
                        .outline()
                        .icon(IconName::Users)
                        .label(t("manage.friends.open_steam"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_steam_link(FriendLink::FriendsList, window, cx)
                        })),
                )
            })
            .into_any_element()
    }

    fn render_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (loading, failure) = match self.tab {
            FriendsSource::Steam => (
                matches!(self.steam_friends, Load::Idle | Load::Loading),
                self.steam_friends.failure(),
            ),
            FriendsSource::Xbox => (
                matches!(self.xbox_friends, Load::Idle | Load::Loading),
                self.xbox_friends.failure(),
            ),
            FriendsSource::BattleNet => (
                matches!(self.battlenet_friends, Load::Idle | Load::Loading),
                self.battlenet_friends.failure(),
            ),
            FriendsSource::Other => (false, None),
        };
        let count = self.counts().map_or(0, |(count, _)| count);
        let row_h = window.rem_size() * ROW_REMS;
        if self.sized_for != (self.tab, count, row_h) {
            self.sizes = Rc::new(vec![size(px(0.), row_h); count]);
            self.sized_for = (self.tab, count, row_h);
        }
        if loading {
            return h_flex()
                .h(rems(6.))
                .justify_center()
                .items_center()
                .child(Spinner::new())
                .into_any_element();
        }
        if let Some(message) = failure {
            return Alert::error("friends-error", message)
                .title(t("manage.friends.failed"))
                .into_any_element();
        }
        if count == 0 {
            return div()
                .py_4()
                .text_sm()
                .text_color(muted)
                .child(match self.tab {
                    FriendsSource::Xbox => t("manage.friends.xbox.empty"),
                    FriendsSource::BattleNet => t("manage.friends.battlenet.empty"),
                    _ => t("manage.friends.empty"),
                })
                .into_any_element();
        }
        div()
            .image_cache(self.images.clone())
            .child(
                v_virtual_list(
                    cx.entity(),
                    "friends-list",
                    self.sizes.clone(),
                    |this, range, window, cx| this.render_rows(range, window, cx),
                )
                .h(rems((count.min(8) as f32) * ROW_REMS))
                .w_full(),
            )
            .into_any_element()
    }
}

impl Render for FriendsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let tabs = self.render_tabs(cx);
        if self.tab == FriendsSource::Other {
            return v_flex()
                .gap_3()
                .children(tabs)
                .child(self.render_other_sources(cx));
        }
        let hint = match self.tab {
            FriendsSource::Xbox => t("manage.friends.xbox.hint"),
            FriendsSource::BattleNet => t("manage.friends.battlenet.hint"),
            _ => t("manage.friends.invite_hint"),
        };
        v_flex()
            .gap_3()
            .children(tabs)
            .child(self.render_toolbar(cx))
            .child(self.render_list(window, cx))
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .text_xs()
                    .text_color(muted)
                    .child(Icon::new(IconName::Info).xsmall())
                    .child(div().flex_1().min_w_0().child(hint)),
            )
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
        tracing::warn!("Could not load Battle.net friends: {err:#}");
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

//! Irori Discover feature: free claims and regional Deals, News & release
//! calendar, and the Steam, Xbox and Battle.net Friends panel.

use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Window};
use irori_ui::hooks::{CacheableTabHandle, DealsTabHandle, FriendsSourceKind};

mod deals;
mod friends;
mod game_friends;
mod i18n;
mod news;
#[cfg(test)]
mod test_ports;
#[cfg(test)]
mod ui_tests;

pub(crate) use irori_ui::manage_common as common;
pub(crate) use irori_ui::popovers;

pub use deals::set_deals_shown;
pub use friends::floating as friends_desktop;
pub use friends::{
    FriendsSource, battlenet_friends_available, friends_available, friends_page,
    install_steam_store, open_friends_dialog, open_steam_friends_dialog, steam_friends_available,
    xbox_friends_available,
};
pub use game_friends::watch_game_friends;
pub use news::set_news_shown;

/// Register `manage.` translations for Deals, News, and Friends.
pub fn init(_cx: &mut App) {
    i18n::register();
}

/// Drop cached Deals payloads and anti-cheat metadata from memory.
pub fn clear_deals_cache(cx: &mut App) {
    deals::clear_deals_cache(cx);
    irori_extras::anticheat::clear_cache();
}

/// Open the Friends dialog using the hook-layer [`FriendsSourceKind`].
pub fn open_friends_dialog_kind(source: FriendsSourceKind, window: &mut Window, cx: &mut App) {
    let mapped = match source {
        FriendsSourceKind::SteamGame(app) => return friends::open_game_friends(app, window, cx),
        FriendsSourceKind::All => FriendsSource::All,
        FriendsSourceKind::Steam => FriendsSource::Steam,
        FriendsSourceKind::Xbox => FriendsSource::Xbox,
        FriendsSourceKind::BattleNet => FriendsSource::BattleNet,
    };
    open_friends_dialog(mapped, window, cx);
}

/// Build an opaque [`DealsTabHandle`] for embedding inside `StoresView`.
pub fn deals_tab_handle(window: &mut Window, cx: &mut App) -> DealsTabHandle {
    let entity = cx.new(|cx| deals::DealsSection::embedded(window, cx));
    let view = entity.clone().into();
    let e_wish = entity.clone();
    let e_clear = entity.clone();
    let e_actions = entity;
    DealsTabHandle {
        view,
        open_wishlist: Rc::new(move |window, cx| {
            e_wish.update(cx, |d, cx| d.open_wishlist(window, cx));
        }),
        clear_image_cache: Rc::new(move |window, cx| {
            e_clear.update(cx, |d, cx| d.clear_image_cache(window, cx));
        }),
        render_hub_actions: Rc::new(move |window, cx| {
            e_actions.read(cx).render_hub_actions(window, cx)
        }),
    }
}

/// Build an opaque [`CacheableTabHandle`] for the News tab inside `StoresView`.
pub fn news_tab_handle(window: &mut Window, cx: &mut App) -> CacheableTabHandle {
    let entity = cx.new(|cx| news::NewsSection::embedded(window, cx));
    let view = entity.clone().into();
    let e_clear = entity.clone();
    let e_actions = entity;
    CacheableTabHandle {
        view,
        clear_image_cache: Rc::new(move |window, cx| {
            e_clear.update(cx, |n, cx| n.clear_image_cache(window, cx));
        }),
        render_hub_actions: Rc::new(move |_window, cx| {
            news::NewsSection::render_hub_subtabs(&e_actions, cx)
        }),
    }
}

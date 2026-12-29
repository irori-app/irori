//! Xbox friends' rows: gamerpic, gamertag and what they do. Read only:
//! Microsoft documents no link that opens a chat or an invite, so the
//! window points to the Xbox app for those.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, Context, SharedString, Window};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::launchers::{XboxFriend, XboxOnlineState};

use super::FriendsDialog;

/// What a friend does, worded for the user.
pub(super) fn state_text(friend: &XboxFriend) -> SharedString {
    match (&friend.playing, friend.state) {
        (Some(game), _) => t_args("manage.friends.playing", &[("game", game)]),
        (None, XboxOnlineState::Online) => t("manage.friends.online"),
        (None, XboxOnlineState::Away) => t("manage.friends.away"),
        (None, XboxOnlineState::Offline) => t("manage.friends.offline"),
        (None, XboxOnlineState::Unknown) => t("manage.friends.unknown"),
    }
}

/// Counted as online in the summary.
pub(super) fn is_online(friend: &XboxFriend) -> bool {
    matches!(
        friend.state,
        XboxOnlineState::Online | XboxOnlineState::Away
    )
}

impl FriendsDialog {
    pub(super) fn xbox_person<'a>(
        friend: &'a XboxFriend,
        pinned: bool,
        cx: &gpui_kit::App,
    ) -> super::person::Person<'a> {
        let theme = cx.theme();
        let dot = match (&friend.playing, friend.state) {
            (Some(_), _) => theme.success,
            (None, XboxOnlineState::Online) => theme.info,
            (None, XboxOnlineState::Away) => theme.warning,
            (None, XboxOnlineState::Offline | XboxOnlineState::Unknown) => theme.muted_foreground,
        };
        super::person::Person {
            brand: pinned.then_some(super::FriendsSource::Xbox),
            selector: format!("xbox-friend-{}", friend.xuid),
            avatar: &friend.picture,
            name: friend.gamertag.clone(),
            status: state_text(friend),
            game: friend.playing.as_deref(),
            color: dot,
            favorite: friend.favorite,
            steam: None,
        }
    }

    pub(super) fn render_xbox_row(
        &self,
        friend: &XboxFriend,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_friend_row(
            Self::xbox_person(friend, pinned, cx),
            self.network_actions(true, friend.gamertag.clone(), friend.xuid.clone(), cx),
            window,
            cx,
        )
    }
}

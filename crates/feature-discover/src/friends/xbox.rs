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
    pub(super) fn render_xbox_row(
        &self,
        friend: &XboxFriend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let dot = match (&friend.playing, friend.state) {
            (Some(_), _) => theme.success,
            (None, XboxOnlineState::Online) => theme.info,
            (None, XboxOnlineState::Away) => theme.warning,
            (None, XboxOnlineState::Offline | XboxOnlineState::Unknown) => theme.muted_foreground,
        };
        self.render_friend_row(
            format!("xbox-friend-{}", friend.xuid),
            (
                &friend.picture,
                friend.gamertag.clone(),
                state_text(friend),
                dot,
                friend.favorite,
            ),
            self.network_actions(true, friend.gamertag.clone(), friend.xuid.clone(), cx),
            window,
            cx,
        )
    }
}

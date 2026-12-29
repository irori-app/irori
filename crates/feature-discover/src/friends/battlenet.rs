//! Battle.net friends' rows: public BattleTag and
//! current status or game. Read only: chat and game invites stay in the
//! Battle.net app.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, Context, SharedString, Window};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::battlenet::{BattleNetFriend, BattleNetOnlineState};

use super::FriendsDialog;

/// What a friend does, worded for the user.
pub(super) fn state_text(friend: &BattleNetFriend) -> SharedString {
    match (&friend.playing, friend.state) {
        (Some(game), _) if !game.is_empty() => t_args("manage.friends.playing", &[("game", game)]),
        (Some(_), _) => t("manage.friends.in_game"),
        (None, BattleNetOnlineState::Online) => t("manage.friends.online"),
        (None, BattleNetOnlineState::Busy) => t("manage.friends.busy"),
        (None, BattleNetOnlineState::Away) => t("manage.friends.away"),
        (None, BattleNetOnlineState::Offline) => t("manage.friends.offline"),
    }
}

/// Counted as online in the summary.
pub(super) fn is_online(friend: &BattleNetFriend) -> bool {
    friend.state != BattleNetOnlineState::Offline || friend.playing.is_some()
}

fn display_name(friend: &BattleNetFriend) -> String {
    if friend.battle_tag.trim().is_empty() {
        format!("#{}", friend.account_id)
    } else {
        friend.battle_tag.clone()
    }
}

impl FriendsDialog {
    pub(super) fn battlenet_person<'a>(
        friend: &'a BattleNetFriend,
        pinned: bool,
        cx: &gpui_kit::App,
    ) -> super::person::Person<'a> {
        let theme = cx.theme();
        let dot = match (&friend.playing, friend.state) {
            (Some(_), _) => theme.success,
            (None, BattleNetOnlineState::Online) => theme.info,
            (None, BattleNetOnlineState::Busy) => theme.danger,
            (None, BattleNetOnlineState::Away) => theme.warning,
            (None, BattleNetOnlineState::Offline) => theme.muted_foreground,
        };
        super::person::Person {
            brand: pinned.then_some(super::FriendsSource::BattleNet),
            selector: format!("battlenet-friend-{}", friend.account_id),
            avatar: "",
            name: display_name(friend),
            status: state_text(friend),
            game: friend.playing.as_deref(),
            color: dot,
            favorite: friend.favorite,
            steam: None,
        }
    }

    pub(super) fn render_battlenet_row(
        &self,
        friend: &BattleNetFriend,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let trailing = self.network_actions(
            false,
            friend.battle_tag.clone(),
            friend.account_id.to_string(),
            cx,
        );
        self.render_friend_row(
            Self::battlenet_person(friend, pinned, cx),
            trailing,
            window,
            cx,
        )
    }
}

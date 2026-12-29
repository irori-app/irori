//! Battle.net friends' rows: public BattleTag and
//! current status or game. Read only: chat and game invites stay in the
//! Battle.net app.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div,
};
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
    pub(super) fn render_battlenet_row(
        &self,
        friend: &BattleNetFriend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let star_color = theme.warning;
        let dot = match (&friend.playing, friend.state) {
            (Some(_), _) => theme.success,
            (None, BattleNetOnlineState::Online) => theme.info,
            (None, BattleNetOnlineState::Busy) => theme.danger,
            (None, BattleNetOnlineState::Away) => theme.warning,
            (None, BattleNetOnlineState::Offline) => theme.muted_foreground,
        };
        let status = state_text(friend);
        let mut trailing = self.network_actions(
            false,
            friend.battle_tag.clone(),
            friend.account_id.to_string(),
            cx,
        );
        if friend.favorite {
            let id = friend.account_id;
            trailing.push(
                div()
                    .debug_selector(move || format!("battlenet-friend-fav-{id}"))
                    .flex_shrink_0()
                    .child(
                        Icon::new(IconName::StarFill)
                            .xsmall()
                            .text_color(star_color),
                    )
                    .into_any_element(),
            );
        }
        self.render_friend_row(
            format!("battlenet-friend-{}", friend.account_id),
            ("", display_name(friend), status, dot),
            trailing,
            window,
            cx,
        )
    }
}

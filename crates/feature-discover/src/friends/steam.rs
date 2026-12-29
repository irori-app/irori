//! Steam friends' rows: avatar, name, what they do, and Steam's own links
//! (join their lobby or server when Steam reports one, chat, profile).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Window, div,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::steam::{FriendState, SteamFriend};

use super::FriendsDialog;

/// What a friend does, worded for the user.
pub(super) fn state_text(friend: &SteamFriend) -> SharedString {
    match (&friend.playing, friend.state) {
        (Some((_, game)), _) if !game.is_empty() => {
            t_args("manage.friends.playing", &[("game", game)])
        }
        (Some(_), _) => t("manage.friends.in_game"),
        (None, FriendState::Online) => t("manage.friends.online"),
        (None, FriendState::Busy) => t("manage.friends.busy"),
        (None, FriendState::Away) => t("manage.friends.away"),
        (None, FriendState::Offline) => t("manage.friends.offline"),
    }
}

/// Counted as online in the summary.
pub(super) fn is_online(friend: &SteamFriend) -> bool {
    friend.state != FriendState::Offline || friend.playing.is_some()
}

impl FriendsDialog {
    pub(super) fn render_steam_row(
        &self,
        friend: &SteamFriend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let dot = match (&friend.playing, friend.state) {
            (Some(_), _) => theme.success,
            (None, FriendState::Online) => theme.info,
            (None, FriendState::Busy | FriendState::Away) => theme.warning,
            (None, FriendState::Offline) => theme.muted_foreground,
        };
        let id = friend.steamid;
        let mut actions: Vec<AnyElement> = Vec::with_capacity(3);
        if let Some(link) = friend.join {
            actions.push(
                div()
                    .debug_selector(move || format!("friend-join-{id}"))
                    .child(
                        Button::new(ElementId::Name(format!("friend-join-{id}").into()))
                            .small()
                            .primary()
                            .icon(IconName::Play)
                            .label(t("manage.friends.join"))
                            .tooltip(t("manage.friends.join_hint"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.join(id, link, window, cx)
                            })),
                    )
                    .into_any_element(),
            );
        }
        actions.push(
            Button::new(ElementId::Name(format!("friend-chat-{id}").into()))
                .small()
                .ghost()
                .icon(IconName::MessageSquare)
                .selected(self.chat.as_ref().is_some_and(|chat| chat.friend == id))
                .tooltip(t("manage.friends.message"))
                .accessibility_label(t("manage.friends.message"))
                .on_click(cx.listener(move |this, _, window, cx| this.message(id, window, cx)))
                .into_any_element(),
        );
        if let Some(url) = irori_ui::web_url(&friend.profile) {
            actions.push(
                Button::new(ElementId::Name(format!("friend-profile-{id}").into()))
                    .small()
                    .ghost()
                    .icon(IconName::ExternalLink)
                    .tooltip(t("manage.friends.profile"))
                    .accessibility_label(t("manage.friends.profile"))
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .into_any_element(),
            );
        }
        self.render_friend_row(
            format!("friend-{id}"),
            (
                &friend.avatar,
                friend.name.clone(),
                state_text(friend),
                dot,
                false,
            ),
            actions,
            window,
            cx,
        )
    }
}

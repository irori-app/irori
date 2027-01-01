//! Steam friends' rows: avatar, name, what they do, and Steam's own links
//! (join their lobby or server when Steam reports one, chat, profile).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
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
    pub(super) fn steam_presence(friend: &SteamFriend, cx: &gpui_kit::App) -> gpui_kit::Hsla {
        let theme = cx.theme();
        match (&friend.playing, friend.state) {
            (Some(_), _) => theme.success,
            (None, FriendState::Online) => theme.info,
            (None, FriendState::Busy | FriendState::Away) => theme.warning,
            (None, FriendState::Offline) => theme.muted_foreground,
        }
    }

    pub(super) fn steam_person<'a>(
        friend: &'a SteamFriend,
        pinned: bool,
        cx: &gpui_kit::App,
    ) -> super::person::Person<'a> {
        let dot = Self::steam_presence(friend, cx);
        let id = friend.steamid;
        super::person::Person {
            brand: pinned.then_some(super::FriendsSource::Steam),
            selector: format!("friend-{id}"),
            avatar: &friend.avatar,
            name: friend.name.clone(),
            status: state_text(friend),
            game: friend.playing.as_ref().map(|(_, title)| title.as_str()),
            color: dot,
            favorite: false,
            steam: Some(id),
        }
    }

    pub(super) fn render_steam_row(
        &self,
        friend: &SteamFriend,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let show_draft = self
            .chat_drafts
            .iter()
            .any(|(id, text)| *id == friend.steamid && !text.trim().is_empty());
        let accent = theme.primary;
        let muted = theme.muted_foreground;
        let id = friend.steamid;
        let unread = super::floating::unread(id, cx);
        let label = t("manage.friends.chat.saved_draft");
        let tip = t("manage.friends.message");
        let title = if show_draft {
            format!("{label} · {tip}")
        } else {
            tip.to_string()
        };
        let active = self.chat.as_ref().is_some_and(|chat| chat.friend == id);
        let action = Button::new(ElementId::Name(format!("friend-chat-{id}").into()))
            .small()
            .rounded_full()
            .ghost()
            .icon(
                Icon::new(if show_draft {
                    IconName::Pencil
                } else {
                    IconName::MessageSquare
                })
                .text_color(if show_draft || active { accent } else { muted }),
            )
            .when(unread > 0, |b| b.label(unread.to_string()))
            .when(
                unread == 0 && show_draft && self.has_side_column(window),
                |b| b.label(label),
            )
            .selected(active)
            .tooltip(title.clone())
            .accessibility_label(title)
            .on_click(cx.listener(move |this, _, window, cx| this.message(id, window, cx)));
        let mut actions: Vec<AnyElement> = Vec::with_capacity(2);
        if let Some(link) = friend.join {
            actions.push(
                div()
                    .debug_selector(move || format!("friend-join-{id}"))
                    .child(
                        Button::new(ElementId::Name(format!("friend-join-{id}").into()))
                            .small()
                            .outline()
                            .rounded_full()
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
            div()
                .when(show_draft, |d| {
                    d.debug_selector(move || format!("friend-draft-{id}"))
                })
                .child(action)
                .into_any_element(),
        );
        self.render_friend_row(Self::steam_person(friend, pinned, cx), actions, window, cx)
    }
}

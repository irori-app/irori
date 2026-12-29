//! External actions never infer recipient links from display names.
use super::{FriendsDialog, Load};
use crate::common::{notify_info, notify_success};
use gpui_kit::Styled as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::{AnyElement, App, ClipboardItem, Context, ElementId, IntoElement, Window};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::{
    launchers::LauncherKind,
    steam::{FriendLink, Friends},
};

pub(super) fn copy_tag(tag: &str, window: &mut Window, cx: &mut App) {
    if !tag.trim().is_empty() {
        cx.write_to_clipboard(ClipboardItem::new_string(tag.to_owned()));
        notify_success(t("manage.addons.slot.copied"), window, cx);
    }
}

fn same_session(data: &Friends, id: u64, link: FriendLink) -> bool {
    data.is_fresh()
        && data
            .list
            .iter()
            .any(|f| f.steamid == id && f.join == Some(link))
}

impl FriendsDialog {
    pub(super) fn join(
        &mut self,
        id: u64,
        link: FriendLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sync_accounts(cx) || self.owners.offline {
            return;
        }
        if let Load::Ready(data) = &self.steam_friends
            && same_session(data, id, link)
        {
            self.open_steam_link(link, window, cx);
            return;
        }
        let Some(store) = self.steam.clone() else {
            return;
        };
        let owner = self.owners.steam;
        let task = irori_ui::run(cx, async move { store.friends(false).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            cx.update(|window, cx| {
                if let Some(view) = this.upgrade() {
                    view.update(cx, |this, cx| {
                        if this.sync_accounts(cx) || owner != this.owners.steam {
                            return;
                        }
                        let valid = result.as_ref().is_ok_and(|v| {
                            v.as_ref().is_some_and(|data| same_session(data, id, link))
                        });
                        if let Ok(Some(data)) = result {
                            this.steam_friends = Load::Ready(data);
                            this.rebuild(cx);
                            cx.notify();
                        }
                        if valid {
                            this.open_steam_link(link, window, cx);
                        } else {
                            notify_info(t("manage.friends.join_changed"), window, cx);
                        }
                    });
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn network_actions(
        &self,
        xbox: bool,
        tag: String,
        id: String,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut actions = Vec::new();
        let network = if xbox { "Xbox" } else { "Battle.net" };
        if !tag.trim().is_empty() && (!xbox || tag != id) {
            actions.push(
                Button::new(ElementId::Name(
                    format!("friend-copy-{network}-{id}").into(),
                ))
                .small()
                .ghost()
                .icon(
                    gpui_kit::component::Icon::new(IconName::Copy)
                        .text_color(cx.theme().muted_foreground),
                )
                .accessibility_label(t("ui.logs.copy"))
                .tooltip(t("ui.logs.copy"))
                .on_click(move |_, window, cx| copy_tag(&tag, window, cx))
                .into_any_element(),
            );
        }
        if (xbox && self.apps.xbox) || (!xbox && self.apps.battle) {
            actions.push(
                Button::new(ElementId::Name(format!("friend-app-{network}-{id}").into()))
                    .small()
                    .outline()
                    .icon(IconName::ExternalLink)
                    .tooltip(t("manage.launchers.open"))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open_app(xbox, window, cx)),
                    )
                    .into_any_element(),
            );
        }
        actions
    }

    pub(super) fn open_app(&self, xbox: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(port) = self.xbox.clone() else {
            return;
        };
        if !(if xbox {
            self.apps.xbox
        } else {
            self.apps.battle
        }) {
            return;
        }
        let task = irori_ui::run(cx, async move {
            if xbox {
                port.open_xbox_app().await
            } else {
                port.open(LauncherKind::BattleNet).await
            }
        });
        cx.spawn_in(window, async move |_, cx| {
            if task.await.is_err() {
                let name = if xbox { "Xbox" } else { "Battle.net" };
                cx.update(|w, cx| {
                    notify_info(
                        t_args("manage.launchers.open_failed", &[("launcher", name)]),
                        w,
                        cx,
                    )
                })
                .ok();
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_ui::store_ports::steam::{FriendState, SteamFriend};
    use std::time::{Duration, Instant};

    #[test]
    fn friends_join_requires_fresh_link_for_the_same_friend() {
        let link = FriendLink::JoinLobby {
            app: 1,
            lobby: 2,
            friend: 3,
        };
        let mut data = Friends {
            list: vec![SteamFriend {
                steamid: 3,
                name: String::new(),
                avatar: String::new(),
                profile: String::new(),
                state: FriendState::Online,
                playing: None,
                join: Some(link),
            }],
            read_at: Some(Instant::now()),
        };
        assert!(same_session(&data, 3, link));
        assert!(!same_session(&data, 4, link));
        assert!(!same_session(
            &data,
            3,
            FriendLink::JoinLobby {
                app: 1,
                lobby: 7,
                friend: 3
            }
        ));
        data.read_at = Instant::now().checked_sub(Duration::from_secs(61));
        assert!(!same_session(&data, 3, link));
    }
}

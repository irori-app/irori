//! Transient conversation signals follow the chat across window handoffs.
use super::*;
use crate::friends::FriendsSource;
use irori_ui::i18n::t_args;
use std::time::{Duration, Instant};

impl Chat {
    pub(in crate::friends) fn latest(&mut self) {
        self.anchor = None;
        self.unread = 0;
        self.scroll.scroll_to_bottom();
    }

    pub(super) fn at_end(&self) -> bool {
        self.scroll.max_offset().y + self.scroll.offset().y <= gpui_kit::px(1.)
    }

    pub(super) fn receive(
        &mut self,
        event: Option<SteamChatEvent>,
        cx: &mut Context<FriendsDialog>,
    ) {
        match &event {
            Some(SteamChatEvent::Typing) => {
                let mut destination = self.destination.subscribe();
                let timer = cx.background_executor().timer(Duration::from_secs(6));
                // Replacing the task cancels the previous deadline.
                self.typing = Some(cx.spawn(async move |_, cx| {
                    timer.await;
                    let Some(view) = transfer::recipient(&mut destination).await else {
                        return;
                    };
                    if view
                        .update(cx, |view, cx| {
                            if let Some(chat) = &mut view.chat {
                                chat.typing = None;
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        tracing::debug!("Chat closed before typing expired");
                    }
                }));
                return;
            }
            Some(SteamChatEvent::GameInvite) => {
                if self.at_end() {
                    self.latest();
                }
                self.invited = Some(Instant::now());
                return;
            }
            Some(SteamChatEvent::Message(m)) if !m.from_self => {
                self.typing = None;
                if !self.at_end() {
                    self.unread = (self.unread + 1).min(MAX_MESSAGES);
                }
            }
            None => {
                self.typing = None;
                self.invited = None;
                self.unread = 0;
            }
            _ => {}
        }
        let follow = self.at_end();
        // Remember the visible row across evictions. Several messages can
        // arrive before the next layout, including while changing windows.
        let old = &self.thread.messages;
        let removed = match &event {
            Some(SteamChatEvent::Message(_)) => (old.len() + 1).saturating_sub(MAX_MESSAGES),
            Some(SteamChatEvent::History(new)) => new
                .first()
                .and_then(|first| old.iter().position(|m| m == first))
                .unwrap_or(0),
            _ => 0,
        };
        if !follow && removed > 0 {
            let (row, offset) = self.anchor.unwrap_or_else(|| {
                let (index, y) = self.scroll.logical_scroll_top();
                let spacer = self.scroll.children_count().saturating_sub(old.len());
                (index.saturating_sub(spacer), y)
            });
            self.anchor = Some(if row < removed {
                (0, gpui_kit::Pixels::ZERO)
            } else {
                (row - removed, offset)
            });
        }
        let changed = matches!(
            event,
            Some(SteamChatEvent::Message(_) | SteamChatEvent::History(_))
        );
        self.thread.accept(event);
        if changed && follow {
            self.latest();
        }
    }

    pub(in crate::friends) fn invite_link(&self, roster: &Load<Friends>) -> Option<FriendLink> {
        let received = self.invited?;
        let Load::Ready(data) = roster else {
            return None;
        };
        if !data.is_fresh() || data.read_at? < received {
            return None;
        }
        let peer = data.list.iter().find(|f| f.steamid == self.friend)?;
        match peer.join? {
            link @ FriendLink::JoinLobby { app, friend, .. }
                if friend == self.friend && peer.playing.as_ref()?.0 == app =>
            {
                Some(link)
            }
            link @ FriendLink::Connect(_) if peer.playing.is_some() => Some(link),
            _ => None,
        }
    }

    pub(in crate::friends) fn unread_label(&self) -> gpui_kit::SharedString {
        t_args(
            "manage.friends.chat.new",
            &[("count", &self.unread.to_string())],
        )
    }

    pub(super) fn latest_button(&self, cx: &Context<FriendsDialog>) -> AnyElement {
        div()
            .debug_selector(|| "friends-latest".into())
            .child(
                Button::new("friends-latest")
                    .outline()
                    .rounded_full()
                    .icon(IconName::ArrowDown)
                    .label(self.unread.to_string())
                    .tooltip(self.unread_label())
                    .accessibility_label(self.unread_label())
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Some(chat) = &mut view.chat {
                            chat.latest();
                            cx.notify();
                        }
                    })),
            )
            .into_any_element()
    }

    pub(super) fn invite_row(
        &self,
        roster: &Load<Friends>,
        refreshing: bool,
        cx: &Context<FriendsDialog>,
    ) -> AnyElement {
        let link = self.invite_link(roster);
        let friend = self.friend;
        let status = match roster {
            Load::Failed(_) => t("manage.friends.failed"),
            Load::Ready(data)
                if link.is_none() && data.is_fresh() && data.read_at >= self.invited =>
            {
                t("manage.friends.unknown")
            }
            _ => t("manage.friends.chat.invite"),
        };
        let label = if link.is_some() {
            t("manage.friends.chat.current")
        } else {
            t("manage.friends.refresh")
        };
        h_flex()
            .debug_selector(|| "friends-invite".into())
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(div().min_w_0().flex_1().truncate().text_sm().child(status))
            .child(
                Button::new("friends-invite-action")
                    .loading(refreshing)
                    .disabled(refreshing)
                    .outline()
                    .rounded_full()
                    .label(label)
                    .on_click(cx.listener(move |view, _, w, cx| {
                        if view.chat.as_ref().is_some_and(|chat| chat.friend == friend) {
                            view.invite_action(link, w, cx);
                        }
                    })),
            )
            .child(
                Button::new("friends-invite-close")
                    .ghost()
                    .rounded_full()
                    .icon(IconName::X)
                    .accessibility_label(t("manage.deals.close"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Some(chat) = &mut view.chat {
                            chat.invited = None;
                            cx.notify();
                        }
                    })),
            )
            .into_any_element()
    }
}

impl FriendsDialog {
    pub(in crate::friends) fn invite_action(
        &mut self,
        target: Option<FriendLink>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sync_accounts(cx)
            || self.owners.offline
            || self.refreshing.contains(&FriendsSource::Steam)
        {
            return;
        }
        let Some(chat) = &self.chat else { return };
        if chat.invited.is_none() {
            return;
        }
        if let Some(link) = target
            && chat.invite_link(&self.steam_friends) == Some(link)
        {
            self.join(chat.friend, link, w, cx);
        } else {
            self.reload(FriendsSource::Steam, true, cx);
        }
    }
}

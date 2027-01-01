//! Move one authorized Aurelia session without reconnecting. Only editor state
//! and its window-local focus/subscription are rebuilt at the destination.
use super::{Chat, FriendsDialog, Load, MAX_DRAFT_BYTES, MAX_DRAFTS};
use crate::friends::floating;
use gpui_kit::assets::IconName;
use gpui_kit::{AnyElement, Context, IntoElement, Subscription, WeakEntity, Window};
use irori_ui::i18n::{LanguageStamp, t};
use irori_ui::store_ports::steam::SteamFriend;
use tokio::sync::watch;

pub(in crate::friends) struct Handoff {
    owner: (u64, u64),
    chat: Chat,
}

impl Handoff {
    pub fn identity(&self) -> (u64, u64) {
        self.owner
    }
    pub fn friend(&self) -> u64 {
        self.chat.friend
    }
}

/// Pause the receiver briefly while a window is being created. No copies of
/// messages, pending sends or extra unbounded event queues are needed.
pub(super) async fn recipient(
    target: &mut watch::Receiver<Option<WeakEntity<FriendsDialog>>>,
) -> Option<WeakEntity<FriendsDialog>> {
    target
        .wait_for(Option::is_some)
        .await
        .ok()?
        .as_ref()
        .cloned()
}

impl FriendsDialog {
    // The floating surfaces already observe their own window activation.
    // Cover the full desktop page as well when the user restores Irori.
    pub(super) fn page_activation(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Subscription> {
        self.page.then(|| {
            cx.observe_window_activation(window, |this, w, cx| {
                if w.is_window_active()
                    && w.is_visible()
                    && !this.info
                    && !this.social.open
                    && let Some(chat) = &this.chat
                    && chat.connected()
                {
                    floating::chat_seen(chat.friend, cx);
                }
            })
        })
    }

    pub(in crate::friends) fn contact(&self, id: u64) -> Option<&SteamFriend> {
        if let Load::Ready(data) = &self.steam_friends {
            return data.list.iter().find(|friend| friend.steamid == id);
        }
        self.chat
            .as_ref()?
            .profile
            .as_ref()
            .filter(|f| f.steamid == id)
    }

    /// Before parking, retain one profile, never the entire Steam roster.
    pub(in crate::friends) fn remember_profile(&mut self) {
        if let Some(chat) = &mut self.chat
            && let Load::Ready(data) = &self.steam_friends
        {
            chat.profile = data.list.iter().find(|f| f.steamid == chat.friend).cloned();
        }
    }

    pub(in crate::friends) fn unread_profile(&self) -> Option<(u64, String)> {
        let friend = self.chat.as_ref()?.friend;
        let avatar = self
            .contact(friend)
            .map(|f| f.avatar.clone())
            .unwrap_or_default();
        Some((friend, avatar))
    }

    pub(super) fn remember_draft(&mut self, chat: Chat, cx: &Context<Self>) {
        let text = chat.draft.read(cx).value();
        if !text.is_empty() && text.len() <= MAX_DRAFT_BYTES {
            self.chat_drafts.retain(|(id, _)| *id != chat.friend);
            if self.chat_drafts.len() == MAX_DRAFTS {
                self.chat_drafts.pop_front();
            }
            self.chat_drafts.push_back((chat.friend, text.to_string()));
        }
    }

    pub(in crate::friends) fn take_chat(&mut self, cx: &mut Context<Self>) -> Option<Handoff> {
        if self.sync_accounts(cx) {
            return None;
        }
        let owner = self.owners.steam?;
        self.remember_profile();
        let chat = self.chat.take()?;
        chat.destination.send_modify(|target| *target = None);
        self.keyboard = None;
        cx.notify();
        Some(Handoff { owner, chat })
    }

    fn current_conversation(&mut self, handoff: &Handoff, cx: &mut Context<Self>) -> bool {
        !self.sync_accounts(cx)
            && self.owners.steam == Some(handoff.owner)
            && !self.owners.offline
            && (!matches!(self.steam_friends, Load::Ready(_))
                || self.contact(handoff.friend()).is_some())
    }

    pub(in crate::friends) fn receive_draft(&mut self, handoff: Handoff, cx: &mut Context<Self>) {
        if self.current_conversation(&handoff, cx) {
            self.remember_draft(handoff.chat, cx);
            cx.notify();
        }
    }

    pub(in crate::friends) fn receive_chat(
        &mut self,
        handoff: Handoff,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.current_conversation(&handoff, cx) {
            return false;
        }
        self.release_chat(cx);
        self.filter_focus = false;
        let mut chat = handoff.chat;
        let text = chat.draft.read(cx).value().to_string();
        (chat.draft, chat._subscription) = Self::new_chat_editor(text, window, cx);
        chat._page_activation = self.page_activation(window, cx);
        chat.language = LanguageStamp::new();
        chat.focus = cx.focus_handle();
        chat.focus.focus(window, cx);
        chat.destination
            .send_modify(|target| *target = Some(cx.weak_entity()));
        if chat.connected() {
            floating::chat_seen(chat.friend, cx);
        }
        self.chat = Some(chat);
        cx.notify();
        true
    }

    pub(super) fn dock_chat_button(detached: bool, cx: &mut Context<Self>) -> AnyElement {
        let (icon, label) = if detached {
            (IconName::ArrowDownLeft, t("manage.friends.chat.attach"))
        } else {
            (IconName::ArrowUpRight, t("manage.friends.chat.detach"))
        };
        crate::friends::mini::action("friends-chat-dock", icon, label, cx)
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(chat) = this.take_chat(cx) {
                    if this.detached {
                        floating::attach(chat, window, cx);
                    } else {
                        this.focus.focus(window, cx);
                        floating::detach(chat, window, cx);
                    }
                }
            }))
            .into_any_element()
    }
}

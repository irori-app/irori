//! A private one-to-one conversation. Only the explicit Send path can write
//! to the session. History, the composer and pending state live with this view.
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    spinner::Spinner,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription,
    Task, Window, div, rems,
};
use irori_core::process::CancellationToken;
use irori_ui::i18n::{LanguageStamp, t};
use irori_ui::store_ports::steam::{
    FriendLink, SteamChat, SteamChatEvent, SteamChatMessage, valid_chat_message,
};
use tokio::sync::mpsc::Sender;

use super::{FriendsDialog, Load};

const MAX_MESSAGES: usize = 80;

#[derive(Default)]
struct Thread {
    messages: Vec<SteamChatMessage>,
    pending: bool,
    uncertain: bool,
    outgoing: Option<Sender<String>>,
}

impl Thread {
    fn send(&mut self, text: &str) -> bool {
        if self.pending || !valid_chat_message(text) {
            return false;
        }
        let Some(tx) = &self.outgoing else {
            return false;
        };
        if tx.try_send(text.trim().to_owned()).is_err() {
            return false;
        }
        self.pending = true;
        self.uncertain = false;
        true
    }

    fn accept(&mut self, event: Option<SteamChatEvent>) {
        match event {
            Some(SteamChatEvent::History(messages)) => {
                self.messages = messages;
                self.pending = false;
                self.uncertain = false;
            }
            Some(SteamChatEvent::Message(message)) => self.messages.push(message),
            Some(SteamChatEvent::Unconfirmed) => {
                self.pending = false;
                self.uncertain = true;
            }
            None => {
                self.outgoing = None;
                self.messages.clear();
                self.uncertain |= self.pending;
                self.pending = false;
            }
        }
        let excess = self.messages.len().saturating_sub(MAX_MESSAGES);
        self.messages.drain(..excess);
    }
}

pub(super) struct Chat {
    pub friend: u64,
    name: String,
    cancel: CancellationToken,
    pub draft: Entity<InputState>,
    _subscription: Subscription,
    _stream: Option<Task<()>>,
    language: LanguageStamp,
    scroll: ScrollHandle,
    thread: Thread,
    pub loading: bool,
    attempted: bool,
}

impl Drop for Chat {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Chat {
    pub fn scroll_messages(&self, down: bool, window: &Window) {
        let mut offset = self.scroll.offset();
        let distance = window.rem_size() * 3.;
        offset.y = if down {
            offset.y - distance
        } else {
            offset.y + distance
        };
        self.scroll.set_offset(offset);
    }

    pub fn connected(&self) -> bool {
        self.thread.outgoing.is_some()
    }
}

impl FriendsDialog {
    pub(super) fn message(&mut self, friend: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) {
            return;
        }
        let Load::Ready(data) = &self.steam_friends else {
            return;
        };
        let Some(row) = data.list.iter().find(|f| f.steamid == friend) else {
            return;
        };
        if !self
            .steam
            .as_ref()
            .is_some_and(|store| store.chat_available())
        {
            self.open_steam_link(FriendLink::Message(friend), window, cx);
            return;
        }
        let draft =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.friends.chat.draft")));
        let subscription = cx.subscribe_in(
            &draft,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if this.chat.as_ref().is_none_or(|chat| &chat.draft != input) {
                    return;
                }
                if matches!(event, InputEvent::PressEnter { .. }) && this.keyboard.is_none() {
                    this.send_message(window, cx);
                }
                cx.notify();
            },
        );
        self.chat = Some(Chat {
            friend,
            name: row.name.clone(),
            draft,
            cancel: CancellationToken::new(),
            _subscription: subscription,
            scroll: ScrollHandle::new(),
            thread: Thread::default(),
            _stream: None,
            language: LanguageStamp::new(),
            loading: false,
            attempted: false,
        });
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keyboard = None;
        self.chat = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn external_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) {
            return;
        }
        if let Some(chat) = &self.chat {
            let link = FriendLink::Message(chat.friend);
            self.close_chat(window, cx);
            self.open_steam_link(link, window, cx);
        }
    }

    pub(super) fn connect_chat(&mut self, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) {
            return;
        }
        let (Some(store), Some(identity), Some(chat)) =
            (&self.steam, self.owners.steam, &mut self.chat)
        else {
            return;
        };
        if chat.loading || chat.connected() {
            return;
        }
        chat.loading = true;
        chat.attempted = true;
        let current = chat.cancel.clone();
        let cancel = current.clone();
        let friend = chat.friend;
        let store = Arc::clone(store);
        let open = irori_ui::run(cx, async move {
            store.open_chat(identity, friend, cancel).await
        });
        chat._stream = Some(cx.spawn(async move |this, cx| {
            let result = open.await;
            let Ok(Some(mut events)) = this.update(cx, |this, cx| {
                if current.is_cancelled() || this.sync_accounts(cx) {
                    return None;
                }
                let chat = this.chat.as_mut().filter(|c| c.friend == friend)?;
                chat.loading = false;
                cx.notify();
                let SteamChat {
                    messages,
                    outgoing,
                    events,
                } = result.ok()?;
                chat.thread.accept(Some(SteamChatEvent::History(messages)));
                chat.thread.outgoing = Some(outgoing);
                chat.scroll.scroll_to_bottom();
                Some(events)
            }) else {
                return;
            };
            loop {
                let event = events.recv().await;
                let ended = event.is_none();
                let updated = this.update(cx, |this, cx| {
                    if current.is_cancelled() || this.sync_accounts(cx) {
                        return;
                    }
                    if let Some(chat) = this.chat.as_mut().filter(|c| c.friend == friend) {
                        if ended {
                            this.keyboard = None;
                        }
                        chat.thread.accept(event);
                        chat.scroll.scroll_to_bottom();
                        cx.notify();
                    }
                });
                if ended || updated.is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(super) fn send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) {
            return;
        }
        let Some(chat) = self.chat.as_mut() else {
            return;
        };
        if chat.thread.send(&chat.draft.read(cx).value()) {
            chat.draft
                .update(cx, |input, cx| input.set_value("", window, cx));
            cx.notify();
        }
    }

    pub(super) fn chat_view(
        &mut self,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(chat) = self.chat.as_mut() else {
            return div().into_any_element();
        };
        if chat.language.changed() {
            chat.draft.update(cx, |s, cx| {
                s.set_placeholder(t("manage.friends.chat.draft"), window, cx)
            });
        }
        let theme = cx.theme();
        let (muted, primary, bg, radius) = (
            theme.muted_foreground,
            theme.primary,
            theme.muted,
            theme.radius,
        );
        let body = v_flex()
            .gap_3()
            .w_full()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("friends-return")
                            .ghost()
                            .icon(IconName::ArrowLeft)
                            .tooltip(t("ui.controller_hint.back"))
                            .on_click(cx.listener(|this, _, w, cx| this.close_chat(w, cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_semibold()
                            .child(chat.name.clone()),
                    )
                    .child(
                        Button::new("friends-external")
                            .outline()
                            .icon(IconName::ExternalLink)
                            .label(t("manage.friends.open_steam"))
                            .on_click(cx.listener(|this, _, w, cx| this.external_chat(w, cx))),
                    ),
            )
            .when(chat.thread.uncertain, |v| {
                v.child(div().text_sm().child(t("manage.friends.chat.uncertain")))
            });
        if chat.loading {
            return body.child(Spinner::new()).into_any_element();
        }
        if !chat.connected() {
            let explanation = if chat.attempted {
                t("manage.friends.chat.unavailable")
            } else {
                t("manage.friends.chat.pilot")
            };
            return body
                .child(
                    v_flex()
                        .py_4()
                        .gap_3()
                        .items_center()
                        .child(explanation)
                        .child(
                            Button::new("friends-chat-consent")
                                .primary()
                                .label(t("manage.friends.chat.open"))
                                .on_click(cx.listener(|this, _, _, cx| this.connect_chat(cx))),
                        ),
                )
                .into_any_element();
        }
        let text = chat.draft.read(cx).value();
        let valid = valid_chat_message(&text);
        let messages = chat.thread.messages.iter().map(|msg| {
            let time = i64::try_from(msg.timestamp)
                .ok()
                .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
                .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string());
            h_flex()
                .w_full()
                .when(msg.from_self, |v| v.justify_end())
                .child(
                    v_flex()
                        .max_w(gpui_kit::relative(0.85))
                        .min_w_0()
                        .rounded(radius)
                        .px_3()
                        .py_2()
                        .bg(if msg.from_self {
                            primary.opacity(0.16)
                        } else {
                            bg
                        })
                        .child(div().min_w_0().child(msg.text.clone()))
                        .when_some(time, |d, time| {
                            d.child(div().text_xs().text_color(muted).child(time))
                        }),
                )
        });
        body.child(
            v_flex()
                .id("friends-messages")
                .w_full()
                .h(rems(height))
                .gap_2()
                .overflow_y_scroll()
                .track_scroll(&chat.scroll)
                .children(messages),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .child(div().min_w_0().flex_1().child(Input::new(&chat.draft)))
                .child(
                    Button::new("friends-send")
                        .primary()
                        .label(t("manage.friends.chat.send"))
                        .disabled(!valid || chat.thread.pending)
                        .loading(chat.thread.pending)
                        .on_click(cx.listener(|this, _, w, cx| this.send_message(w, cx))),
                ),
        )
        .when(!text.trim().is_empty() && !valid, |v| {
            v.child(div().text_sm().child(t("manage.friends.chat.limit")))
        })
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_only_explicit_valid_sends_and_no_retries_on_uncertain_delivery() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        let mut state = Thread {
            outgoing: Some(tx),
            ..Default::default()
        };
        assert!(!state.send("  "));
        assert!(!state.send("a\nb"));
        assert!(state.send(" Olá "));
        assert_eq!(rx.try_recv().as_deref(), Ok("Olá"));
        assert!(!state.send("repeat"));
        state.accept(Some(SteamChatEvent::Unconfirmed));
        assert!(state.uncertain && !state.pending);
        assert!(rx.try_recv().is_err());
        state.accept(None);
        assert!(!state.send("disconnected"));
        assert!(state.messages.is_empty());
    }
}

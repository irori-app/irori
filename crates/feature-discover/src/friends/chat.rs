//! A private one-to-one conversation. Only the explicit Send path can write
//! to the session. History, the composer and pending state live with this view.
mod compact;
mod history;
mod live;
mod transfer;

pub(super) use transfer::Handoff;

use std::sync::Arc;

use gpui_kit::Focusable as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Escape, Input, InputEvent, InputState},
    spinner::Spinner,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, ScrollHandle, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, Window, div, rems,
};
use irori_core::process::CancellationToken;
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{LanguageStamp, t};
use irori_ui::store_ports::steam::{
    FriendLink, Friends, STEAM_CHAT_MAX_BYTES, SteamChat, SteamChatEvent, SteamChatMessage,
    valid_chat_message,
};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;
use tokio::sync::{mpsc::Sender, watch};

use super::{FriendsDialog, Load};

const MAX_MESSAGES: usize = 80;
const MAX_DRAFTS: usize = 32;
// Leave room to edit and correct an overlong paste before sending.
const MAX_DRAFT_BYTES: usize = STEAM_CHAT_MAX_BYTES * 4;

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
            Some(SteamChatEvent::Typing | SteamChatEvent::GameInvite) => return,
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
    pub focus: FocusHandle,
    pub(super) name: String,
    cancel: CancellationToken,
    pub draft: Entity<InputState>,
    _subscription: Subscription,
    _page_activation: Option<Subscription>,
    _stream: Option<Task<()>>,
    // Only the UI recipient changes when the same conversation moves between windows.
    destination: watch::Sender<Option<gpui_kit::WeakEntity<FriendsDialog>>>,
    profile: Option<irori_ui::store_ports::steam::SteamFriend>,
    language: LanguageStamp,
    typing: Option<Task<()>>,
    pub(super) invited: Option<std::time::Instant>,
    pub(super) unread: usize,
    anchor: Option<(usize, gpui_kit::Pixels)>,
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
    /// Only unsent text survives switching conversations. The old stream
    /// and history always drop immediately. Account changes clear all drafts.
    fn release_chat(&mut self, cx: &Context<Self>) {
        self.keyboard = None;
        if let Some(chat) = self.chat.take() {
            self.remember_draft(chat, cx);
        }
    }

    pub(super) fn message(&mut self, friend: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) {
            return;
        }
        if let Some(chat) = self.chat.as_ref().filter(|chat| chat.friend == friend) {
            chat.focus.focus(window, cx);
            if chat.connected() && (self.page || self.mini || self.detached) {
                super::floating::chat_seen(friend, cx);
            }
            return;
        }
        if (self.page || self.mini)
            && let Some(identity) = self.owners.steam
            && super::floating::focus_chat(identity, friend, cx)
        {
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
        self.start_chat(friend, row.name.clone(), window, cx);
    }

    fn start_chat(
        &mut self,
        friend: u64,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = self
            .chat_drafts
            .iter()
            .position(|(id, _)| *id == friend)
            .and_then(|i| self.chat_drafts.remove(i))
            .map(|(_, text)| text)
            .unwrap_or_default();
        self.release_chat(cx);
        self.filter_focus = false;
        let key = super::activity::Key::Steam(friend);
        if !self.activity.current().is_some_and(|row| row.key == key)
            && let Some(index) = self.activity.rows.iter().position(|row| row.key == key)
        {
            self.activity.selected = index;
        }
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let (draft, subscription) = Self::new_chat_editor(initial, window, cx);
        let (destination, _) = watch::channel(Some(cx.weak_entity()));
        let profile = self.contact(friend).cloned();
        self.chat = Some(Chat {
            friend,
            focus,
            name,
            draft,
            cancel: CancellationToken::new(),
            _subscription: subscription,
            _page_activation: self.page_activation(window, cx),
            typing: None,
            invited: None,
            unread: 0,
            anchor: None,
            scroll: ScrollHandle::new(),
            thread: Thread::default(),
            _stream: None,
            destination,
            profile,
            language: LanguageStamp::new(),
            loading: false,
            attempted: false,
        });
        cx.notify();
    }

    fn new_chat_editor(
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let draft = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(initial)
                .validate(|text, _| text.len() <= MAX_DRAFT_BYTES)
                .placeholder(t("manage.friends.chat.draft"))
        });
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
        (draft, subscription)
    }

    pub(super) fn close_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detached {
            super::floating::close_detached(window, cx);
            return;
        }
        self.release_chat(cx);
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
        let mut destination = chat.destination.subscribe();
        chat._stream = Some(cx.spawn(async move |_, cx| {
            let result = open.await;
            let Some(this) = transfer::recipient(&mut destination).await else {
                return;
            };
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
                if this.page || this.mini || this.detached {
                    super::floating::chat_seen(friend, cx);
                }
                Some(events)
            }) else {
                return;
            };
            loop {
                let event = events.recv().await;
                let ended = event.is_none();
                let incoming = match &event {
                    Some(SteamChatEvent::Message(msg)) if !msg.from_self => Some(msg.timestamp),
                    _ => None,
                };
                let Some(this) = transfer::recipient(&mut destination).await else {
                    return;
                };
                let updated = this.update(cx, |this, cx| {
                    if current.is_cancelled() || this.sync_accounts(cx) {
                        return;
                    }
                    if let Some(chat) = this.chat.as_mut().filter(|c| c.friend == friend) {
                        if ended {
                            this.keyboard = None;
                        }
                        chat.receive(event, cx);
                        if let Some(stamp) = incoming
                            && (this.page || this.mini || this.detached)
                        {
                            super::floating::incoming(identity, friend, stamp, cx);
                        }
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

    fn chat_header(
        steam_friends: &Load<Friends>,
        chat: &Chat,
        side: bool,
        desktop: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let friend = match steam_friends {
            Load::Ready(data) => data.list.iter().find(|f| f.steamid == chat.friend),
            _ => None,
        };
        let status = if chat.typing.is_some() {
            Some(t("manage.friends.chat.typing"))
        } else {
            friend.map(super::steam::state_text)
        };
        let avatar = friend.map(|f| f.avatar.as_str()).unwrap_or_default();
        let presence = friend.map(|f| Self::steam_presence(f, cx));
        let face = super::person::portrait(&chat.name, avatar, presence, 2.65, window, cx);
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let color = theme.info;
        let playing = friend.is_some_and(|f| f.playing.is_some());
        let status_color = if playing {
            legible(
                theme.success,
                &[theme.secondary, theme.background],
                TEXT_CONTRAST,
                cx,
            )
        } else {
            muted
        };
        let back = Button::new("friends-return")
            .ghost()
            .rounded_full()
            .icon(if side {
                IconName::X
            } else {
                IconName::ArrowLeft
            })
            .tooltip(t("ui.controller_hint.back"))
            .accessibility_label(t("ui.controller_hint.back"))
            .on_click(cx.listener(|this, _, w, cx| this.close_chat(w, cx)))
            .into_any_element();
        let external = Button::new("friends-external")
            .icon(IconName::ExternalLink)
            .rounded_full()
            .accessibility_label(t("manage.friends.open_steam"))
            .when_else(
                side,
                |b| b.ghost().tooltip(t("manage.friends.open_steam")),
                |b| b.outline().label(t("manage.friends.open_steam")),
            )
            .on_click(cx.listener(|this, _, w, cx| this.external_chat(w, cx)))
            .into_any_element();
        let identity = v_flex()
            .min_w_0()
            .flex_1()
            .child(
                h_flex()
                    .items_center()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_bold()
                            .child(chat.name.clone()),
                    )
                    .child(
                        StoreLogo::Steam
                            .icon()
                            .small()
                            .text_color(color)
                            .flex_shrink_0(),
                    ),
            )
            .when_some(status, |d, status| {
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(status_color)
                        .child(status),
                )
            });
        let row = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .pb_3()
            .border_b_1()
            .border_color(hairline_color(cx));
        if side {
            row.child(face)
                .child(identity)
                .when(desktop, |d| d.child(Self::dock_chat_button(false, cx)))
                .child(external)
                .child(back)
                .into_any_element()
        } else {
            row.child(back)
                .child(face)
                .child(identity)
                .when(desktop, |d| d.child(Self::dock_chat_button(false, cx)))
                .child(external)
                .into_any_element()
        }
    }

    pub(super) fn chat_view(
        &mut self,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let compact = self.mini || self.detached;
        let mini_header = compact.then(|| self.mini_chat_header(window, cx));
        let side = !compact && self.has_side_column(window);
        let Some(chat) = self.chat.as_mut() else {
            return div().into_any_element();
        };
        if chat.language.changed() {
            chat.draft.update(cx, |s, cx| {
                s.set_placeholder(t("manage.friends.chat.draft"), window, cx)
            });
        }
        if chat.at_end() {
            chat.unread = 0;
        }
        let header = mini_header.unwrap_or_else(|| {
            Self::chat_header(
                &self.steam_friends,
                chat,
                side,
                self.page && super::floating::can_detach(cx),
                window,
                cx,
            )
        });
        let theme = cx.theme();
        let connected = chat.connected();
        let body = v_flex()
            .id("friends-chat")
            .track_focus(&chat.focus)
            // Let the editor dismiss its own completion or context menu first.
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.close_chat(window, cx);
                cx.stop_propagation();
            }))
            .debug_selector(|| "friends-chat".into())
            .gap_3()
            .min_w_0()
            .when_else(
                side,
                |d| {
                    d.w(rems(Self::rail_width(window)))
                        .flex_shrink_0()
                        .rounded(theme.radius_lg)
                        .border_1()
                        .border_color(hairline_color(cx))
                        .bg(theme.secondary)
                        .p_4()
                        .when(connected, |d| d.h(rems(height.max(16.))))
                },
                |d| d.w_full(),
            )
            .when(compact, |d| {
                d.size_full()
                    .window_surface()
                    .min_h_0()
                    .bg(theme.background)
                    .rounded(rems(1.1))
                    .border_1()
                    .border_color(hairline_color(cx))
                    .overflow_hidden()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .when(!connected, |d| d.overflow_y_scroll())
            })
            .child(header)
            .when(chat.thread.uncertain, |v| {
                v.child(div().text_sm().child(t("manage.friends.chat.uncertain")))
            });
        if chat.loading {
            return body
                .child(h_flex().justify_center().py_4().child(Spinner::new()))
                .into_any_element();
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
                        .py_2()
                        .gap_3()
                        .items_center()
                        .when(compact, |v| {
                            v.flex_shrink_0().flex_grow(1.).justify_center()
                        })
                        .child(div().w_full().text_sm().child(explanation))
                        .child(
                            Button::new("friends-chat-consent")
                                .primary()
                                .rounded_full()
                                .label(t("manage.friends.chat.open"))
                                .on_click(cx.listener(|this, _, _, cx| this.connect_chat(cx))),
                        ),
                )
                .into_any_element();
        }
        let text = chat.draft.read(cx).value();
        let valid = valid_chat_message(&text);
        let edge = if chat.draft.read(cx).focus_handle(cx).is_focused(window) {
            theme.primary.opacity(0.8)
        } else {
            hairline_color(cx)
        };
        let height = if chat.invited.is_some() {
            (height - 3.).max(2.)
        } else {
            height
        };
        body.when(chat.invited.is_some(), |d| {
            d.child(chat.invite_row(
                &self.steam_friends,
                self.refreshing.contains(&super::FriendsSource::Steam),
                cx,
            ))
        })
        .child(Self::history(chat, side, compact, height, cx))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .flex_shrink_0()
                .gap_2()
                .when_else(
                    compact,
                    |d| d.rounded(theme.radius_lg),
                    |d| d.rounded_full(),
                )
                .border_1()
                .border_color(edge)
                .bg(if compact {
                    theme.secondary
                } else {
                    theme.background
                })
                .pl_3()
                .pr_1()
                .py_1()
                .child(
                    div()
                        .debug_selector(|| "friends-composer".into())
                        .min_w_0()
                        .flex_1()
                        .child(Input::new(&chat.draft).appearance(false)),
                )
                .when(chat.unread > 0, |d| d.child(chat.latest_button(cx)))
                .child(
                    Button::new("friends-send")
                        .primary()
                        .when_else(
                            compact,
                            |b| b.size(rems(2.)).rounded(theme.radius),
                            |b| b.rounded_full(),
                        )
                        .accessibility_label(t("manage.friends.chat.send"))
                        .when_else(
                            side || compact,
                            |b| {
                                b.icon(if compact {
                                    IconName::Send
                                } else {
                                    IconName::ArrowUp
                                })
                                .tooltip(t("manage.friends.chat.send"))
                            },
                            |b| b.label(t("manage.friends.chat.send")),
                        )
                        .disabled(!valid || chat.thread.pending)
                        .loading(chat.thread.pending)
                        .on_click(cx.listener(|this, _, w, cx| this.send_message(w, cx))),
                ),
        )
        .when(compact, |v| v.child(Self::mini_transport(cx)))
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

#[cfg(test)]
#[path = "chat_tests.rs"]
mod chat_tests;

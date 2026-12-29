//! A private one-to-one conversation. Only the explicit Send path can write
//! to the session. History, the composer and pending state live with this view.
use chrono::Timelike as _;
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
use tokio::sync::mpsc::Sender;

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
    /// Only unsent text survives switching conversations. The old stream
    /// and history always drop immediately. Account changes clear all drafts.
    fn release_chat(&mut self, cx: &Context<Self>) {
        self.keyboard = None;
        if let Some(chat) = self.chat.take() {
            let text = chat.draft.read(cx).value();
            if !text.is_empty() && text.len() <= MAX_DRAFT_BYTES {
                if self.chat_drafts.len() == MAX_DRAFTS {
                    self.chat_drafts.pop_front();
                }
                self.chat_drafts.push_back((chat.friend, text.to_string()));
            }
        }
    }

    pub(super) fn message(&mut self, friend: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) {
            return;
        }
        if let Some(chat) = self.chat.as_ref().filter(|chat| chat.friend == friend) {
            chat.focus.focus(window, cx);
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
        self.chat = Some(Chat {
            friend,
            focus,
            name,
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
        cx.notify();
    }

    pub(super) fn close_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn chat_header(
        steam_friends: &Load<Friends>,
        chat: &Chat,
        side: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let friend = match steam_friends {
            Load::Ready(data) => data.list.iter().find(|f| f.steamid == chat.friend),
            _ => None,
        };
        let status = friend.map(super::steam::state_text);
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
                .child(external)
                .child(back)
                .into_any_element()
        } else {
            row.child(back)
                .child(face)
                .child(identity)
                .child(external)
                .into_any_element()
        }
    }

    fn history(chat: &Chat, side: bool, height: f32, cx: &gpui_kit::App) -> AnyElement {
        let theme = cx.theme();
        let (muted, primary, bg, radius) = (
            theme.muted_foreground,
            theme.primary,
            theme.foreground.opacity(0.075),
            theme.radius_lg,
        );
        let time_color = legible(
            muted,
            &[
                theme.secondary.blend(primary.opacity(0.21)),
                theme.secondary.blend(bg),
            ],
            TEXT_CONTRAST,
            cx,
        );
        let language = irori_ui::i18n::language();
        let mut previous = None;
        let messages = chat.thread.messages.iter().enumerate().map(|(index, msg)| {
            let local = i64::try_from(msg.timestamp)
                .ok()
                .filter(|s| *s > 0)
                .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
                .map(|d| d.with_timezone(&chrono::Local));
            let time = local.map(|d| irori_ui::format::clock(d.hour(), d.minute(), &language));
            let day = local
                .map(|d| d.date_naive())
                .filter(|d| previous.replace(*d) != Some(*d));
            let line = h_flex()
                .w_full()
                .flex_shrink_0()
                .when(msg.from_self, |v| v.justify_end())
                .child(
                    v_flex()
                        .w(gpui_kit::relative(0.85))
                        .max_w(rems(28.))
                        .when_else(msg.from_self, |d| d.items_end(), |d| d.items_start())
                        .child(
                            v_flex()
                                .debug_selector(|| "friends-bubble".into())
                                .max_w_full()
                                .rounded(radius)
                                .when_else(
                                    msg.from_self,
                                    |d| d.rounded_br_sm(),
                                    |d| d.rounded_bl_sm(),
                                )
                                .px_3()
                                .py_2()
                                .bg(if msg.from_self {
                                    primary.opacity(0.21)
                                } else {
                                    bg
                                })
                                .child(div().line_height(rems(1.4)).child(msg.text.clone()))
                                .when_some(time, |d, time| {
                                    d.child(
                                        div()
                                            .mt_0p5()
                                            .text_right()
                                            .text_xs()
                                            .text_color(time_color)
                                            .child(time),
                                    )
                                }),
                        ),
                );
            v_flex()
                .w_full()
                .flex_shrink_0()
                .when_some(day, |v, d| {
                    v.child(
                        h_flex()
                            .debug_selector(move || format!("friends-day-{index}"))
                            .w_full()
                            .gap_3()
                            .items_center()
                            .py_2()
                            .child(div().flex_1().border_b_1().border_color(hairline_color(cx)))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(irori_ui::dates::calendar_date(d, true)),
                            )
                            .child(div().flex_1().border_b_1().border_color(hairline_color(cx))),
                    )
                })
                .child(line)
        });
        v_flex()
            .id("friends-messages")
            .debug_selector(|| "friends-messages".into())
            .w_full()
            .when_else(side, |d| d.flex_1().min_h_0(), |d| d.h(rems(height)))
            .gap_2()
            .overflow_y_scroll()
            .track_scroll(&chat.scroll)
            // Keep short threads by the editor. When the list overflows,
            // a zero-height spacer leaves the first message reachable.
            .child(div().flex_1().min_h_0())
            .children(messages)
            .into_any_element()
    }

    pub(super) fn chat_view(
        &mut self,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = self.has_side_column(window);
        let Some(chat) = self.chat.as_mut() else {
            return div().into_any_element();
        };
        if chat.language.changed() {
            chat.draft.update(cx, |s, cx| {
                s.set_placeholder(t("manage.friends.chat.draft"), window, cx)
            });
        }
        let header = Self::chat_header(&self.steam_friends, chat, side, window, cx);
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
        body.child(Self::history(chat, side, height, cx))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .flex_shrink_0()
                    .gap_2()
                    .rounded_full()
                    .border_1()
                    .border_color(edge)
                    .bg(theme.background)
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
                    .child(
                        Button::new("friends-send")
                            .primary()
                            .rounded_full()
                            .accessibility_label(t("manage.friends.chat.send"))
                            .when_else(
                                side,
                                |b| {
                                    b.icon(IconName::ArrowUp)
                                        .tooltip(t("manage.friends.chat.send"))
                                },
                                |b| b.label(t("manage.friends.chat.send")),
                            )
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

#[cfg(test)]
#[path = "chat_tests.rs"]
mod chat_tests;

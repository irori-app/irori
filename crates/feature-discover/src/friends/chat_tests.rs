//! Local-only regression tests for the shared conversation and desktop rail.
use super::*;
use crate::friends::FriendsSource;
use crate::ui_tests::{draw, open_root_window, setup};
use gpui_kit::{TestAppContext, px, size};
use irori_ui::gamepad::GamepadInput as Pad;
use irori_ui::store_ports::steam::{FriendState, SteamFriend};
use tokio::sync::mpsc;

fn fixture() -> Friends {
    Friends {
        read_at: None,
        list: vec![SteamFriend {
            steamid: 20,
            name: "Ada".into(),
            state: FriendState::Online,
            playing: Some((10, "Game".into())),
            profile: String::new(),
            avatar: String::new(),
            join: None,
        }],
    }
}

#[gpui_kit::test]
fn friends_chat_replaces_games_without_hiding_the_roster_or_stealing_list_actions(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let (mut v, view) = open_root_window(cx, 1600., 950., |w, cx| {
        let mut dialog = FriendsDialog::new(None, None, None, FriendsSource::All, w, cx);
        dialog.page = true;
        dialog
    });
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.show(fixture(), cx);
            s.search
                .update(cx, |input, cx| input.replace_all("Ada", w, cx));
        })
    });
    v.run_until_parked();
    draw(&mut v);
    let rail = v.debug_bounds("friends-activity").unwrap();
    let card = v.debug_bounds("friends-game-0").unwrap();
    assert!(card.left() >= rail.left() && card.right() <= rail.right());
    assert!(v.debug_bounds("friends-toolbar").unwrap().right() < rail.left());
    v.update(|w, cx| view.update(cx, |s, cx| s.start_chat(20, "Ada".into(), w, cx)));
    v.run_until_parked();
    draw(&mut v);
    let side = v.debug_bounds("friends-chat").unwrap();
    assert!(v.debug_bounds("friends-game-0").is_none());
    assert!(v.debug_bounds("friend-20").unwrap().right() < side.left());
    assert_eq!(side.left(), rail.left());
    assert_eq!(side.size.width, rail.size.width);
    assert!(
        v.debug_bounds("friends-composer").is_none(),
        "no editor before consent"
    );

    // Only a local channel stands in for the authorized Aurelia session.
    let (outgoing, mut received) = mpsc::channel(1);
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            let chat = s.chat.as_mut().unwrap();
            chat.thread.outgoing = Some(outgoing);
            chat.thread.messages.push(SteamChatMessage {
                from_self: false,
                text: "Are you playing tonight? I will be in the lobby.".into(),
                timestamp: 100,
            });
            chat.draft.update(cx, |d, cx| d.set_value("draft", w, cx));
            s.focus.focus(w, cx);
            cx.notify();
        })
    });
    v.run_until_parked();
    draw(&mut v);
    assert!(v.debug_bounds("friends-composer").is_some());
    let bubble = v.debug_bounds("friends-bubble").expect("message rendered");
    assert!(
        bubble.size.width > side.size.width * 0.55,
        "a full sentence should use the available rail"
    );
    assert!(bubble.right() < side.right());
    let composer = v.debug_bounds("friends-composer").unwrap();
    assert!(
        composer.top() - bubble.bottom() < px(80.),
        "short conversations stay close to the composer"
    );
    assert!(v.debug_bounds("friends-day-0").is_some());
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.control(Pad::Alt, w, cx);
            assert!(
                received.try_recv().is_err(),
                "roster shortcuts must not send"
            );
            s.show_info(true, w, cx);
            s.control(Pad::Back, w, cx);
            assert!(s.chat.is_some() && !s.info);
        })
    });
    v.simulate_resize(size(px(850.), px(700.)));
    v.run_until_parked();
    draw(&mut v);
    assert!(v.debug_bounds("friends-chat").is_some());
    assert!(
        v.debug_bounds("friend-20").is_none(),
        "narrow windows switch to a full conversation"
    );
    assert!(v.debug_bounds("friends-composer").is_some());
    v.simulate_resize(size(px(1600.), px(950.)));
    v.run_until_parked();
    draw(&mut v);
    assert!(v.debug_bounds("friend-20").is_some());
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(
                s.chat.as_ref().unwrap().draft.read(cx).value().as_ref(),
                "draft"
            );
            s.chat
                .as_ref()
                .unwrap()
                .draft
                .update(cx, |input, cx| input.focus(w, cx));
        })
    });
    v.run_until_parked();
    v.simulate_keystrokes("escape");
    v.run_until_parked();
    v.update(|_, cx| {
        view.update(cx, |s, cx| {
            assert!(
                s.chat.is_none(),
                "Escape from the composer restores the activity rail"
            );
            assert_eq!(s.chat_drafts.back(), Some(&(20, "draft".to_owned())));
            assert_eq!(s.search.read(cx).value().as_ref(), "Ada");
            assert!(received.try_recv().is_err());
        })
    });
    v.run_until_parked();
    draw(&mut v);
    assert!(v.debug_bounds("friends-game-0").is_some());
    assert!(v.debug_bounds("friend-draft-20").is_some());
    assert!(v.debug_bounds("friends-matches-Steam").is_some());
    let card = v.debug_bounds("friends-game-0").unwrap();
    v.simulate_click(card.center(), Default::default());
    v.run_until_parked();
    draw(&mut v);
    assert!(v.debug_bounds("friend-20-hit").is_some());
    assert!(v.debug_bounds("friend-draft-20").is_some());
    v.simulate_click(card.center(), Default::default());
    v.run_until_parked();
    draw(&mut v);
    assert!(v.debug_bounds("friend-20-hit").is_none());
    assert!(v.debug_bounds("friends-matches-Steam").is_none());
    assert!(v.debug_bounds("friend-20").is_some());
}

#[gpui_kit::test]
fn friends_chat_keeps_only_recent_unsent_text_per_contact_until_account_change(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let (mut v, view) = open_root_window(cx, 1600., 950., |w, cx| {
        FriendsDialog::new(None, None, None, FriendsSource::All, w, cx)
    });
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.show(fixture(), cx);
            s.start_chat(20, "Ada".into(), w, cx);
            let first = s.chat.as_ref().unwrap();
            let cancel = first.cancel.clone();
            first
                .draft
                .update(cx, |d, cx| d.set_value("Ada only", w, cx));
            s.message(20, w, cx);
            assert!(!cancel.is_cancelled(), "the current conversation is reused");

            s.start_chat(21, "Lin".into(), w, cx);
            assert!(cancel.is_cancelled());
            let second = s.chat.as_ref().unwrap();
            assert!(second.draft.read(cx).value().is_empty());
            second
                .draft
                .update(cx, |d, cx| d.set_value("Lin only", w, cx));
            s.start_chat(20, "Ada".into(), w, cx);
            let first = s.chat.as_mut().unwrap();
            assert_eq!(first.draft.read(cx).value().as_ref(), "Ada only");
            let (outgoing, mut received) = mpsc::channel(1);
            first.thread.outgoing = Some(outgoing);
            s.send_message(w, cx);
            assert_eq!(received.try_recv().unwrap(), "Ada only");
            s.close_chat(w, cx);
            s.start_chat(20, "Ada".into(), w, cx);
            assert!(s.chat.as_ref().unwrap().draft.read(cx).value().is_empty());
            s.start_chat(21, "Lin".into(), w, cx);
            assert_eq!(
                s.chat.as_ref().unwrap().draft.read(cx).value().as_ref(),
                "Lin only"
            );

            for id in 100..(100 + MAX_DRAFTS as u64 + 1) {
                s.start_chat(id, id.to_string(), w, cx);
                s.chat
                    .as_ref()
                    .unwrap()
                    .draft
                    .update(cx, |d, cx| d.set_value(id.to_string(), w, cx));
            }
            s.close_chat(w, cx);
            assert_eq!(s.chat_drafts.len(), MAX_DRAFTS);
            assert!(!s.chat_drafts.iter().any(|(id, _)| *id == 100));
            s.owners.steam = Some((123, 1));
            assert!(s.sync_accounts(cx));
            assert!(s.chat_drafts.is_empty());
        })
    });
}

#[gpui_kit::test]
fn friends_clear_filters_and_click_identity_preserves_consent(cx: &mut TestAppContext) {
    use crate::friends::activity::Presence;
    use crate::test_ports::social_fixture;
    setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let (social, port) = social_fixture(dir.path());
    let (mut v, view) = open_root_window(cx, 1440., 900., |w, cx| {
        let mut hub = FriendsDialog::new(Some(port), None, None, FriendsSource::All, w, cx);
        hub.page = true;
        hub.show(social.snapshot.clone(), cx);
        hub
    });
    v.update(|w, cx| {
        view.update(cx, |hub, cx| {
            hub.set_filter(Presence::Playing, cx);
            hub.search
                .update(cx, |input, cx| input.replace_all("missing person", w, cx));
        })
    });
    v.run_until_parked();
    draw(&mut v);
    let reset = v.debug_bounds("friends-reset").expect("clear action");
    v.simulate_click(reset.center(), Default::default());
    v.run_until_parked();
    draw(&mut v);
    assert!(v.debug_bounds("friends-reset").is_none());
    assert!(v.debug_bounds("friend-21").is_some());
    let row = v.debug_bounds("friend-conversation-20").expect("contact");
    v.simulate_click(row.center(), Default::default());
    v.run_until_parked();
    draw(&mut v);
    assert!(v.debug_bounds("friends-chat").is_some());
    assert!(v.debug_bounds("friends-composer").is_none());
    assert!(social.cancel.lock().unwrap().is_none());
}

#[gpui_kit::test]
fn friends_long_chat_keeps_one_heading_per_day_and_a_visible_editor(cx: &mut TestAppContext) {
    setup(cx);
    let (mut v, view) = open_root_window(cx, 1440., 960., |w, cx| {
        let mut hub = FriendsDialog::new(None, None, None, FriendsSource::All, w, cx);
        hub.page = true;
        hub
    });
    let (tx, _rx) = mpsc::channel(1);
    v.update(|w, cx| {
        view.update(cx, |hub, cx| {
            hub.show(fixture(), cx);
            hub.start_chat(20, "Ada".into(), w, cx);
            let chat = hub.chat.as_mut().unwrap();
            chat.thread.outgoing = Some(tx);
            chat.thread.messages = (0..MAX_MESSAGES)
                .map(|index| SteamChatMessage {
                    from_self: index % 2 == 0,
                    text: format!("A long conversation {index}"),
                    // Two fixed instants several days apart, independent of timezone.
                    timestamp: if index < 2 {
                        1_760_000_000
                    } else {
                        1_760_300_000
                    },
                })
                .collect();
            cx.notify();
        })
    });
    v.run_until_parked();
    draw(&mut v);
    assert!(v.debug_bounds("friends-day-0").is_some());
    assert!(v.debug_bounds("friends-day-1").is_none());
    assert!(v.debug_bounds("friends-day-2").is_some());
    for (width, height) in [(1440., 960.), (960., 600.), (1440., 960.)] {
        v.simulate_resize(size(px(width), px(height)));
        v.run_until_parked();
        draw(&mut v);
        let messages = v.debug_bounds("friends-messages").unwrap();
        let editor = v.debug_bounds("friends-composer").unwrap();
        assert!(messages.bottom() <= editor.top());
        assert!(editor.bottom() < px(height));
        let scroll = v.update(|_, cx| view.read(cx).chat.as_ref().unwrap().scroll.clone());
        assert!(scroll.max_offset().y > messages.size.height);
        scroll.scroll_to_bottom();
        draw(&mut v);
        assert!(scroll.offset().y < -messages.size.height);
        scroll.set_offset(Default::default());
        draw(&mut v);
        assert_eq!(scroll.offset().y, px(0.));
        assert!(v.debug_bounds("friends-day-0").unwrap().top() >= messages.top());
    }
}

#[gpui_kit::test]
fn friends_chat_handoff_keeps_live_events_input_and_in_flight_send(cx: &mut TestAppContext) {
    use crate::test_ports::social_fixture;
    use std::time::Duration;
    setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let (social, port) = social_fixture(dir.path());
    let (outgoing, mut sent) = mpsc::channel(1);
    let (emit, events) = mpsc::channel(4);
    *social.connection.lock().unwrap() = Some(SteamChat {
        outgoing,
        events,
        messages: vec![SteamChatMessage {
            from_self: false,
            text: "Earlier".into(),
            timestamp: 100,
        }],
    });
    let (mut original, source) = open_root_window(cx, 1440., 960., |w, cx| {
        let mut view =
            FriendsDialog::new(Some(port.clone()), None, None, FriendsSource::All, w, cx);
        view.page = true;
        view.show(social.snapshot.clone(), cx);
        view
    });
    let (mut other, destination) = open_root_window(cx, 352., 546., |w, cx| {
        let mut view =
            FriendsDialog::new(Some(port.clone()), None, None, FriendsSource::All, w, cx);
        view.mini = true;
        view.show(social.snapshot.clone(), cx);
        view
    });
    original.update(|w, cx| {
        source.update(cx, |view, cx| {
            view.message(20, w, cx);
        })
    });
    draw(&mut original);
    assert!(original.debug_bounds("friends-chat-dock").is_none());
    original.update(|_, cx| {
        crate::friends::floating::install(|_, _| {}, cx);
        source.update(cx, |_, cx| cx.notify());
    });
    draw(&mut original);
    assert!(original.debug_bounds("friends-chat-dock").is_some());
    let transfer = original.update(|_, cx| {
        source.update(cx, |view, cx| {
            view.connect_chat(cx);
            assert!(view.chat.as_ref().unwrap().loading);
            let chat = view.take_chat(cx).unwrap();
            assert_eq!(chat.friend(), 20);
            assert_eq!(chat.identity(), (10, 1));
            chat
        })
    });
    // New messages can arrive while GPUI is between windows.
    emit.try_send(SteamChatEvent::GameInvite).unwrap();
    emit.try_send(SteamChatEvent::Typing).unwrap();
    emit.try_send(SteamChatEvent::Message(SteamChatMessage {
        from_self: false,
        text: "During handoff".into(),
        timestamp: 102,
    }))
    .unwrap();
    original.run_until_parked();
    other.update(|w, cx| {
        destination.update(cx, |view, cx| {
            assert!(view.receive_chat(transfer, w, cx));
        })
    });
    for _ in 0..100 {
        other.run_until_parked();
        if other.update(|_, cx| {
            destination
                .read(cx)
                .chat
                .as_ref()
                .is_some_and(|c| c.thread.messages.len() == 2)
        }) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    draw(&mut other);
    assert!(other.debug_bounds("friends-mini-chat-header").is_some());
    assert!(other.debug_bounds("friends-invite").is_some());
    assert!(other.debug_bounds("friends-mini-chat-game").is_some());
    assert!(other.debug_bounds("friends-composer").is_some());
    let cancel = social.cancel.lock().unwrap().as_ref().unwrap().clone();
    let returned = other.update(|w, cx| {
        destination.update(cx, |view, cx| {
            let chat = view.chat.as_ref().unwrap();
            assert_eq!(chat.thread.messages.len(), 2);
            assert!(chat.typing.is_none());
            assert!(sent.try_recv().is_err());
            chat.draft
                .update(cx, |d, cx| d.set_value("one send", w, cx));
            view.send_message(w, cx);
            assert_eq!(sent.try_recv().unwrap(), "one send");
            view.chat
                .as_ref()
                .unwrap()
                .draft
                .update(cx, |d, cx| d.set_value("keep my draft", w, cx));
            view.take_chat(cx).unwrap()
        })
    });
    assert!(!cancel.is_cancelled());
    original.update(|w, cx| {
        source.update(cx, |view, cx| {
            assert!(view.receive_chat(returned, w, cx));
            let chat = view.chat.as_ref().unwrap();
            assert!(chat.thread.pending);
            assert_eq!(chat.draft.read(cx).value().as_ref(), "keep my draft");
            view.send_message(w, cx);
            assert!(sent.try_recv().is_err(), "no duplicate pending send");
        })
    });
    emit.try_send(SteamChatEvent::Unconfirmed).unwrap();
    original.run_until_parked();
    let closing = original.update(|_, cx| {
        source.update(cx, |view, cx| {
            assert!(view.chat.as_ref().unwrap().thread.uncertain);
            view.take_chat(cx).unwrap()
        })
    });
    other.update(|_, cx| {
        destination.update(cx, |view, cx| {
            view.receive_draft(closing, cx);
            assert_eq!(view.chat_drafts.back(), Some(&(20, "keep my draft".into())));
            assert!(view.chat.is_none());
        })
    });
    assert!(cancel.is_cancelled());
    assert!(sent.try_recv().is_err());
}

#[gpui_kit::test]
fn friends_chat_transfer_validates_owner_and_never_connects_before_consent(
    cx: &mut TestAppContext,
) {
    use crate::test_ports::social_fixture;
    use std::sync::atomic::Ordering;
    setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let (social, port) = social_fixture(dir.path());
    let (mut v, hub) = open_root_window(cx, 352., 546., |w, cx| {
        let mut hub = FriendsDialog::new(Some(port), None, None, FriendsSource::All, w, cx);
        hub.mini = true;
        hub.show(social.snapshot.clone(), cx);
        hub
    });
    v.update(|w, cx| {
        hub.update(cx, |view, cx| {
            view.message(20, w, cx);
            let handoff = view.take_chat(cx).unwrap();
            assert!(view.receive_chat(handoff, w, cx));
            assert!(!view.chat.as_ref().unwrap().connected());
            assert!(social.cancel.lock().unwrap().is_none());
            view.chat
                .as_ref()
                .unwrap()
                .draft
                .update(cx, |d, cx| d.set_value("private draft", w, cx));
            let handoff = view.take_chat(cx).unwrap();
            social.owner.store(99, Ordering::SeqCst);
            assert!(!view.receive_chat(handoff, w, cx));
            assert!(view.chat.is_none() && view.chat_drafts.is_empty());
            assert!(social.cancel.lock().unwrap().is_none());
        })
    })
}

#[gpui_kit::test]
fn friends_chat_parked_counts_only_new_inbound_messages_and_forgets_logout(
    cx: &mut TestAppContext,
) {
    use crate::{friends::floating, test_ports::social_fixture};
    use std::{sync::atomic::Ordering, time::Duration};
    setup(cx);
    cx.update(|cx| floating::install(|_, _| {}, cx));
    let dir = tempfile::tempdir().unwrap();
    let (social, port) = social_fixture(dir.path());
    let (outgoing, mut sent) = mpsc::channel(1);
    let (emit, events) = mpsc::channel(8);
    let msg = |from_self| SteamChatMessage {
        from_self,
        text: "Test only".into(),
        timestamp: 100,
    };
    *social.connection.lock().unwrap() = Some(SteamChat {
        outgoing,
        events,
        messages: vec![msg(false)],
    });
    let (mut v, hub) = open_root_window(cx, 352., 546., |w, cx| {
        let mut hub = FriendsDialog::new(Some(port), None, None, FriendsSource::All, w, cx);
        hub.refresh = None;
        hub.mini = true;
        hub.show(social.snapshot.clone(), cx);
        hub
    });
    v.update(|w, cx| {
        hub.update(cx, |view, cx| {
            view.message(20, w, cx);
            view.connect_chat(cx);
            if let Load::Ready(contacts) = &mut view.steam_friends {
                contacts.list.first_mut().unwrap().avatar = "avatar-id".into();
            }
            view.remember_profile();
            view.steam_friends = Load::Idle;
        });
        floating::park_for_test(hub.clone(), cx);
    });
    for _ in 0..100 {
        v.run_until_parked();
        if v.update(|_, cx| hub.read(cx).chat.as_ref().is_some_and(|c| c.connected())) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let cancel = social.cancel.lock().unwrap().as_ref().unwrap().clone();
    emit.try_send(SteamChatEvent::History(vec![msg(false)]))
        .unwrap();
    emit.try_send(SteamChatEvent::Message(msg(true))).unwrap();
    v.run_until_parked();
    v.update(|_, cx| {
        assert_eq!(
            hub.read(cx).unread_profile(),
            Some((20, "avatar-id".into()))
        );
        assert_eq!(floating::unread(20, cx), 0);
    });
    for _ in 0..2 {
        emit.try_send(SteamChatEvent::Message(msg(false))).unwrap();
        v.run_until_parked();
    }
    v.update(|_, cx| {
        assert_eq!(floating::unread(20, cx), 2);
        floating::chat_seen(21, cx);
        assert_eq!(floating::unread(20, cx), 2);
        floating::chat_seen(20, cx);
        assert_eq!(floating::unread(20, cx), 0);
    });
    social.owner.store(99, Ordering::SeqCst);
    emit.try_send(SteamChatEvent::Message(msg(false))).unwrap();
    v.run_until_parked();
    v.update(|_, cx| {
        assert!(hub.read(cx).chat.is_none());
        assert!(hub.read(cx).unread_profile().is_none());
        assert_eq!(floating::unread(20, cx), 0);
    });
    assert!(cancel.is_cancelled());
    assert!(sent.try_recv().is_err());
}

#[gpui_kit::test]
fn chat_signals_expire_and_only_offer_the_current_friends_session(cx: &mut TestAppContext) {
    use std::time::{Duration, Instant};
    setup(cx);
    let (mut v, view) = open_root_window(cx, 1440., 960., |w, cx| {
        let mut hub = FriendsDialog::new(None, None, None, FriendsSource::All, w, cx);
        hub.page = true;
        hub
    });
    let (tx, mut rx) = mpsc::channel(1);
    v.update(|w, cx| {
        view.update(cx, |hub, cx| {
            hub.show(fixture(), cx);
            hub.start_chat(20, "Ada".into(), w, cx);
            let chat = hub.chat.as_mut().unwrap();
            chat.thread.outgoing = Some(tx);
            chat.receive(Some(SteamChatEvent::Typing), cx);
            let link = FriendLink::JoinLobby {
                friend: 20,
                app: 10,
                lobby: 5,
            };
            let mut data = fixture();
            data.list[0].join = Some(link);
            data.read_at = Some(Instant::now() - Duration::from_secs(1));
            chat.receive(Some(SteamChatEvent::GameInvite), cx);
            assert_eq!(chat.invite_link(&Load::Ready(data.clone())), None);
            data.read_at = Some(Instant::now());
            assert_eq!(chat.invite_link(&Load::Ready(data.clone())), Some(link));
            data.list[0].playing = Some((12, "Different game".into()));
            assert_eq!(chat.invite_link(&Load::Ready(data.clone())), None);
            data.list[0].playing = None;
            assert_eq!(chat.invite_link(&Load::Ready(data)), None);
            assert_eq!(chat.unread, 0);
            assert!(chat.thread.messages.is_empty());
            cx.notify();
        })
    });
    draw(&mut v);
    assert!(v.debug_bounds("friends-invite").is_some());
    cx.executor().advance_clock(Duration::from_secs(4));
    v.update(|_, cx| {
        view.update(cx, |hub, cx| {
            hub.chat
                .as_mut()
                .unwrap()
                .receive(Some(SteamChatEvent::Typing), cx)
        })
    });
    v.run_until_parked();
    for (interval, active) in [(3, true), (4, false)] {
        cx.executor().advance_clock(Duration::from_secs(interval));
        v.run_until_parked();
        v.update(|_, cx| {
            assert_eq!(
                view.read(cx).chat.as_ref().unwrap().typing.is_some(),
                active
            )
        });
    }
    assert!(rx.try_recv().is_err());
}

#[gpui_kit::test]
fn chat_keeps_reading_position_and_jumps_without_sending(cx: &mut TestAppContext) {
    setup(cx);
    let (mut v, view) = open_root_window(cx, 1440., 960., |w, cx| {
        let mut hub = FriendsDialog::new(None, None, None, FriendsSource::All, w, cx);
        hub.page = true;
        hub
    });
    let (tx, mut rx) = mpsc::channel(1);
    let message = |timestamp| SteamChatMessage {
        timestamp,
        from_self: false,
        text: format!("Message {timestamp}"),
    };
    let scroll = v.update(|w, cx| {
        view.update(cx, |hub, cx| {
            hub.show(fixture(), cx);
            hub.start_chat(20, "Ada".into(), w, cx);
            let chat = hub.chat.as_mut().unwrap();
            chat.thread.outgoing = Some(tx);
            chat.thread.messages = (1..=MAX_MESSAGES as u64).map(message).collect();
            chat.thread.messages[0].text = "Wrapped text ".repeat(14);
            chat.draft.update(cx, |d, cx| d.set_value("draft", w, cx));
            chat.scroll.clone()
        })
    });
    draw(&mut v);
    scroll.set_offset(gpui_kit::point(px(0.), -scroll.max_offset().y * 0.5));
    draw(&mut v);
    let (row, y) = scroll.logical_scroll_top();
    v.update(|_, cx| {
        view.update(cx, |hub, cx| {
            let chat = hub.chat.as_mut().unwrap();
            chat.receive(Some(SteamChatEvent::Typing), cx);
            chat.receive(Some(SteamChatEvent::Message(message(81))), cx);
            let mut echo = message(82);
            echo.from_self = true;
            chat.receive(Some(SteamChatEvent::Message(echo)), cx);
            chat.receive(Some(SteamChatEvent::Unconfirmed), cx);
            assert!(chat.typing.is_none());
            chat.receive(
                Some(SteamChatEvent::History(chat.thread.messages.clone())),
                cx,
            );
            assert_eq!(chat.unread, 1);
            cx.notify();
        })
    });
    draw(&mut v);
    let (new_row, new_y) = scroll.logical_scroll_top();
    assert_eq!(new_row, row - 2);
    assert!((new_y - y).abs() <= px(1.));
    let button = v.debug_bounds("friends-latest").unwrap();
    v.simulate_click(button.center(), Default::default());
    draw(&mut v);
    assert!(v.debug_bounds("friends-latest").is_none());
    v.update(|_, cx| {
        view.update(cx, |hub, cx| {
            let chat = hub.chat.as_mut().unwrap();
            assert!(chat.at_end());
            assert_eq!(chat.draft.read(cx).value().as_ref(), "draft");
            chat.receive(Some(SteamChatEvent::Message(message(83))), cx);
            assert_eq!(chat.unread, 0);
            cx.notify();
        })
    });
    draw(&mut v);
    assert!(rx.try_recv().is_err());
    v.update(|_, cx| assert!(view.read(cx).chat.as_ref().unwrap().at_end()));
}

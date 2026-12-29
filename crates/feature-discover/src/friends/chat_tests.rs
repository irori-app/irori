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

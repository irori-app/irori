//! Render the real Friends entity with in-process store fixtures.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use super::{FriendsDialog, FriendsSource};
use crate::test_ports::{TestSocial, social_port};
use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, WindowOptions};
use irori_core::{AppSettings, EventBus};
use irori_ui::gamepad::GamepadInput as Pad;
use irori_ui::store_ports::steam::{
    FriendState, Friends, SteamChat, SteamChatEvent, SteamChatMessage, SteamFriend,
};
use tokio::sync::mpsc;

#[gpui_kit::test]
fn friends_hub_controller_chat_consent_composer_and_account_switch(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    cx.update(irori_ui_bigpicture::bind_keys);
    let dir = tempfile::tempdir().unwrap();
    let settings = Arc::new(AppSettings::default());
    let store = irori_steam::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || settings.clone()),
        dir.path().join("Steam"),
        &dir.path().join("data"),
        irori_steam_api::Endpoints {
            api: "http://127.0.0.1:9".into(),
            store: "http://127.0.0.1:9".into(),
            login: "http://127.0.0.1:9".into(),
            assets: "http://127.0.0.1:9".into(),
        },
    );
    let (outgoing, mut received) = mpsc::channel(1);
    let (emit, events) = mpsc::channel(2);
    let fixture = Arc::new(TestSocial {
        owner: AtomicU64::new(10),
        snapshot: Friends {
            read_at: Some(Instant::now()),
            list: vec![SteamFriend {
                steamid: 20,
                name: "Ada".into(),
                state: FriendState::Online,
                avatar: String::new(),
                profile: String::new(),
                playing: None,
                join: None,
            }],
        },
        connection: Mutex::new(Some(SteamChat {
            outgoing,
            events,
            messages: vec![SteamChatMessage {
                from_self: false,
                text: "Hello".into(),
                timestamp: 1700000000,
            }],
        })),
        cancel: Mutex::new(None),
    });
    let port = social_port(store, fixture.clone());
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| FriendsDialog::new(Some(port), None, None, FriendsSource::All, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    for _ in 0..100 {
        v.run_until_parked();
        if v.debug_bounds("friend-20").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(v.debug_bounds("friend-20").is_some());
    let press = |v: &mut VisualTestContext, button: Pad| {
        v.update(|w, cx| view.update(cx, |s, cx| s.control(button, w, cx)));
        v.run_until_parked();
    };
    assert!(v.debug_bounds("friends-group-Steam").is_some());
    press(&mut v, Pad::Confirm);
    assert!(v.debug_bounds("friend-20").is_none(), "collapsed");
    press(&mut v, Pad::Search);
    press(&mut v, Pad::Confirm);
    press(&mut v, Pad::Back);
    assert!(v.update(|_, cx| {
        let s = view.read(cx);
        !s.search.read(cx).value().is_empty()
            && (s.activity.rows.is_empty() || s.activity.rows.len() == 2)
    }));
    v.update(|w, cx| {
        view.read(cx)
            .search
            .clone()
            .update(cx, |s, cx| s.replace_all("", w, cx))
    });
    v.run_until_parked();
    assert!(v.debug_bounds("friend-20").is_none());
    press(&mut v, Pad::Right);
    assert!(v.debug_bounds("friend-20").is_some());
    press(&mut v, Pad::Down);
    press(&mut v, Pad::Left);
    assert!(v.debug_bounds("friend-20").is_none(), "close at a friend");
    press(&mut v, Pad::Confirm);
    press(&mut v, Pad::Down);
    press(&mut v, Pad::Confirm);
    assert!(
        fixture.cancel.lock().unwrap().is_none(),
        "no process before consent"
    );
    press(&mut v, Pad::Confirm);
    for _ in 0..100 {
        v.run_until_parked();
        if v.update(|_, cx| view.read(cx).chat.as_ref().is_some_and(|c| c.connected())) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    press(&mut v, Pad::Confirm);
    assert!(v.update(|_, cx| view.read(cx).keyboard.is_some()));
    press(&mut v, Pad::Confirm);
    press(&mut v, Pad::Back);
    assert!(received.try_recv().is_err(), "closing the OSK never sends");
    let text = v.update(|_, cx| view.read(cx).chat.as_ref().unwrap().draft.read(cx).value());
    assert!(!text.is_empty());
    press(&mut v, Pad::Alt);
    assert_eq!(received.try_recv().unwrap(), text.as_ref());
    emit.try_send(SteamChatEvent::Unconfirmed).unwrap();
    v.run_until_parked();
    assert!(received.try_recv().is_err());
    fixture.owner.store(11, Ordering::SeqCst);
    press(&mut v, Pad::Confirm);
    assert!(v.update(|_, cx| view.read(cx).chat.is_none()));
    assert!(
        fixture
            .cancel
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .is_cancelled()
    );
    assert!(v.debug_bounds("friend-20").is_none());
}

#[gpui_kit::test]
fn friends_search_reveals_collapsed_stores_without_losing_their_state(cx: &mut TestAppContext) {
    use super::activity::Key;
    use irori_ui::store_ports::launchers::{XboxFriend, XboxFriends, XboxOnlineState};
    crate::ui_tests::setup(cx);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| FriendsDialog::new(None, None, None, FriendsSource::All, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    v.run_until_parked();
    let friends = Friends {
        read_at: Some(Instant::now()),
        list: vec![SteamFriend {
            steamid: 42,
            name: "Luna".into(),
            state: FriendState::Online,
            avatar: String::new(),
            profile: String::new(),
            playing: None,
            join: None,
        }],
    };
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.show(friends.clone(), cx);
            s.show_xbox(
                XboxFriends {
                    read_at: Some(Instant::now()),
                    list: vec![XboxFriend {
                        xuid: "42".into(),
                        gamertag: "Luke".into(),
                        state: XboxOnlineState::Offline,
                        picture: String::new(),
                        favorite: false,
                        follows_back: true,
                        playing: None,
                    }],
                },
                cx,
            );
            s.control(Pad::Right, w, cx);
            s.control(Pad::Left, w, cx);
            s.show(friends, cx);
            assert_eq!(
                s.activity.current().unwrap().key,
                Key::Group(FriendsSource::Steam)
            );
            assert_eq!((s.activity.total, s.activity.online), (2, 1));
        })
    });
    v.run_until_parked();
    assert!(v.debug_bounds("friend-42").is_none());
    assert!(v.debug_bounds("xbox-friend-42").is_some());
    let search = |v: &mut VisualTestContext, term: &'static str| {
        v.update(|w, cx| {
            view.read(cx)
                .search
                .clone()
                .update(cx, |state, cx| state.replace_all(term, w, cx))
        });
        v.run_until_parked();
    };
    search(&mut v, "LuN");
    assert!(v.debug_bounds("friend-42").is_some());
    assert!(v.debug_bounds("friends-group-Xbox").is_none());
    search(&mut v, "");
    assert!(v.debug_bounds("friend-42").is_none());
    assert!(v.debug_bounds("xbox-friend-42").is_some());
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.control(Pad::NextPage, w, cx);
            assert_eq!(
                s.activity.current().unwrap().key,
                Key::Group(FriendsSource::Xbox)
            );
            s.control(Pad::Confirm, w, cx);
            s.control(Pad::PrevPage, w, cx);
            assert_eq!(
                s.activity.current().unwrap().key,
                Key::Group(FriendsSource::Steam)
            );
            s.set_filter(super::activity::Presence::Online, cx);
            assert_eq!(s.activity.rows.len(), 2);
            assert_eq!(s.activity.rows[1].key, Key::Steam(42));
            s.set_filter(super::activity::Presence::All, cx);
            assert_eq!(s.activity.rows.len(), 2);
            assert!(
                s.activity
                    .rows
                    .iter()
                    .all(|r| matches!(r.key, Key::Group(_)))
            );
            s.toggle_all(cx);
            assert_eq!(s.activity.rows.len(), 4);
            assert!(s.activity.any_open());
            s.toggle_all(cx);
            assert!(!s.activity.any_open());
            assert_eq!(s.activity.rows.len(), 2);
            assert_eq!((s.activity.online, s.activity.total), (1, 2));
        })
    });
    search(&mut v, "Luna");
    v.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.tabs.push(FriendsSource::Steam);
            s.steam_friends = super::Load::Idle;
            s.xbox_friends = super::Load::Idle;
            s.reset_groups(cx);
            assert!(!s.filtering(cx));
            assert_eq!(s.activity.heading(FriendsSource::Steam), Some(0));
        })
    });
}

#[gpui_kit::test]
fn friends_game_shortcuts_across_stores_and_empty_controller_filter(cx: &mut TestAppContext) {
    use super::activity::{Key, Presence};
    use irori_ui::store_ports::launchers::{XboxFriend, XboxFriends, XboxOnlineState};
    crate::ui_tests::setup(cx);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| FriendsDialog::new(None, None, None, FriendsSource::All, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    v.run_until_parked();
    let steam = |id, name: &str, game: Option<&str>| SteamFriend {
        steamid: id,
        name: name.into(),
        state: FriendState::Online,
        avatar: String::new(),
        profile: String::new(),
        playing: game.map(|title| (1, title.into())),
        join: None,
    };
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.show(
                Friends {
                    read_at: None,
                    list: vec![steam(1, "Portal fan", None)],
                },
                cx,
            );
            s.control(Pad::Up, w, cx);
            s.control(Pad::Left, w, cx);
            assert_eq!(s.filter, Presence::Playing);
            assert!(s.activity.rows.is_empty());
            s.control(Pad::Right, w, cx);
            s.control(Pad::Down, w, cx);
            assert_eq!(s.filter, Presence::All);
            assert!(!s.filter_focus);
            s.show(
                Friends {
                    read_at: None,
                    list: vec![
                        steam(1, "Portal fan", None),
                        steam(2, "Leia", Some("Portal")),
                        steam(3, "Rui", Some("Portal 2")),
                        steam(4, "Kai", Some("")),
                    ],
                },
                cx,
            );
            s.show_xbox(
                XboxFriends {
                    read_at: None,
                    list: vec![XboxFriend {
                        xuid: "2".into(),
                        gamertag: "Ivo".into(),
                        state: XboxOnlineState::Online,
                        picture: String::new(),
                        favorite: true,
                        follows_back: true,
                        playing: Some(" PORTAL ".into()),
                    }],
                },
                cx,
            );
            s.toggle_group(FriendsSource::Steam, cx);
            assert_eq!(s.activity.playing, 4);
            assert_eq!(s.activity.games.len(), 2);
            assert_eq!(s.activity.games[0].names, ["Leia", "Ivo"]);
            s.choose_game("Portal", w, cx);
        })
    });
    v.run_until_parked();
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(
                s.activity
                    .rows
                    .iter()
                    .map(|r| r.key.clone())
                    .collect::<Vec<_>>(),
                [
                    Key::Group(FriendsSource::Steam),
                    Key::Steam(2),
                    Key::Group(FriendsSource::Xbox),
                    Key::Xbox("2".into())
                ]
            );
            s.search
                .update(cx, |state, cx| state.replace_all("port", w, cx));
        })
    });
    v.run_until_parked();
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(s.activity.rows.len(), 6);
            assert!(s.chosen_title.is_none());
            s.choose_game("Portal 2", w, cx);
        })
    });
    v.run_until_parked();
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(s.activity.rows.len(), 2);
            s.choose_game("Portal 2", w, cx);
        })
    });
    v.run_until_parked();
    v.update(|_, cx| {
        let s = view.read(cx);
        assert!(!s.filtering(cx));
        assert!(s.collapsed.contains(&FriendsSource::Steam));
        assert_eq!(s.activity.rows.len(), 3);
    });
}

#[gpui_kit::test]
fn friends_long_offline_lists_dont_hide_matches_or_lose_focus(cx: &mut TestAppContext) {
    use super::activity::{Key, Presence};
    crate::ui_tests::setup(cx);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| FriendsDialog::new(None, None, None, FriendsSource::All, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    v.run_until_parked();
    let data = Friends {
        read_at: None,
        list: (1..=45)
            .map(|id| SteamFriend {
                steamid: id,
                name: format!("Friend {id}"),
                state: if id <= 3 {
                    FriendState::Online
                } else {
                    FriendState::Offline
                },
                profile: String::new(),
                avatar: String::new(),
                playing: None,
                join: None,
            })
            .collect(),
    };
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.show(data.clone(), cx);
            assert_eq!(s.activity.rows.len(), 5);
            assert_eq!((s.activity.total, s.activity.online), (45, 3));
            for _ in 0..4 {
                s.control(Pad::Down, w, cx);
            }
            assert_eq!(
                s.activity.current().unwrap().key,
                Key::Offline(FriendsSource::Steam)
            );
            s.control(Pad::Confirm, w, cx);
            assert_eq!(s.activity.rows.len(), 47);
            s.show(data, cx);
            assert_eq!(s.activity.rows.len(), 47);
            s.control(Pad::Left, w, cx);
            assert_eq!(s.activity.rows.len(), 5);
            assert_eq!(s.activity.selected, 4);
            s.search
                .update(cx, |input, cx| input.replace_all("Friend 45", w, cx));
        })
    });
    v.run_until_parked();
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(s.activity.rows.len(), 2);
            assert_eq!(s.activity.rows[1].key, Key::Steam(45));
            s.search
                .update(cx, |input, cx| input.replace_all("", w, cx));
        })
    });
    v.run_until_parked();
    v.update(|_, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(s.activity.rows.len(), 5);
            s.set_filter(Presence::Online, cx);
            assert_eq!(s.activity.rows.len(), 4);
            s.set_filter(Presence::All, cx);
            s.toggle_all(cx);
            assert_eq!(s.activity.rows.len(), 1);
            s.toggle_all(cx);
            assert_eq!(s.activity.rows.len(), 47);
        })
    });
}

#[gpui_kit::test]
fn friends_from_game_page_keep_app_id_through_search_and_reload(cx: &mut TestAppContext) {
    use super::activity::Key;
    crate::ui_tests::setup(cx);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| FriendsDialog::new(None, None, None, FriendsSource::All, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    v.run_until_parked();
    let roster = Friends {
        read_at: Some(Instant::now()),
        list: [(10, 620), (11, 400), (12, 0)]
            .into_iter()
            .map(|(steamid, app)| SteamFriend {
                steamid,
                name: format!("Person {steamid}"),
                state: FriendState::Online,
                avatar: String::new(),
                profile: String::new(),
                playing: Some((app, "Same title".into())),
                join: None,
            })
            .collect(),
    };
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.steam_game = Some(620);
            s.show(roster.clone(), cx);
            assert_eq!(s.activity.total, 1);
            assert_eq!(s.activity.rows[1].key, Key::Steam(10));
            s.search
                .update(cx, |input, cx| input.replace_all("Person 11", w, cx));
        })
    });
    v.run_until_parked();
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            assert!(s.activity.rows.is_empty());
            s.search
                .update(cx, |input, cx| input.replace_all("", w, cx));
        })
    });
    v.run_until_parked();
    v.update(|_, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(s.activity.rows.len(), 2);
            let mut refresh = roster;
            refresh.list[0].playing = None;
            s.show(refresh, cx);
            assert_eq!(s.activity.total, 0);
            assert!(
                s.activity
                    .rows
                    .iter()
                    .all(|r| !matches!(r.key, Key::Steam(_)))
            );
        })
    });
}

use super::*;
use gpui_kit::{Render, TestAppContext, VisualTestContext, Window, WindowOptions, px};
use irori_ui::store_ports::steam::{FriendState, SteamFriend};
use std::sync::Arc;

fn friend(id: u64, name: &str, app: Option<u32>) -> SteamFriend {
    SteamFriend {
        steamid: id,
        name: name.to_owned(),
        avatar: String::new(),
        profile: String::new(),
        state: FriendState::Online,
        playing: app.map(|app| (app, "Same title".to_owned())),
        join: None,
    }
}

#[test]
fn requires_native_or_explicit_steam_link() {
    assert_eq!(app_for(SteamLink::Own(620)), Some(620));
    assert_eq!(app_for(SteamLink::Chosen(620)), Some(620));
    for link in [
        SteamLink::Own(0),
        SteamLink::Chosen(0),
        SteamLink::Title(620),
        SteamLink::Wiki(620),
        SteamLink::NoneChosen,
        SteamLink::Unknown,
    ] {
        assert_eq!(app_for(link), None);
    }
}

#[test]
fn counts_exact_app_matches_but_limits_names() {
    let friends = Friends {
        read_at: Some(Instant::now()),
        list: vec![
            friend(1, "Other edition", Some(621)),
            friend(2, "Idle", None),
            friend(3, "Non-Steam", Some(0)),
            friend(4, " Nina ", Some(620)),
            friend(5, " ", Some(620)),
            friend(6, "Rafa", Some(620)),
            friend(7, "Lua", Some(620)),
            friend(8, "Ada", Some(620)),
        ],
    };
    let preview = Preview::from_snapshot(&friends, 620).expect("five friends on app 620");
    assert_eq!(preview.count, 5);
    assert_eq!(preview.names, "Nina, Rafa, Lua");
    assert!(Preview::from_snapshot(&friends, 0).is_none());
    assert!(Preview::from_snapshot(&friends, 622).is_none());
}

#[test]
fn clicks_and_previews_bind_to_the_same_fresh_login() {
    let owner = (8, 1);
    let now = Instant::now();
    assert!(valid_for(owner, Some(owner), now));
    assert!(!valid_for(owner, None, now));
    assert!(!valid_for(owner, Some((9, 1)), now));
    assert!(!valid_for(owner, Some((8, 2)), now));
    if let Some(expired) = now.checked_sub(FRIENDS_MAX_AGE) {
        assert!(!valid_for(owner, Some(owner), expired));
    }
}

#[test]
fn stale_snapshots_do_not_publish_presence() {
    let mut friends = Friends {
        read_at: None,
        list: vec![friend(1, "Nina", Some(620))],
    };
    assert!(Preview::from_snapshot(&friends, 620).is_none());
    friends.read_at = Instant::now().checked_sub(FRIENDS_MAX_AGE);
    assert!(Preview::from_snapshot(&friends, 620).is_none());
}

#[gpui_kit::test]
fn long_names_fit_a_narrow_row_and_no_session_means_no_action(cx: &mut TestAppContext) {
    struct Row;
    impl Render for Row {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let preview = Preview {
                count: 3,
                names: "LongName".repeat(64),
                read_at: Instant::now(),
            };
            h_flex()
                .w(rems(16.))
                .debug_selector(|| "row".into())
                .child(presence_chip(620, &preview, (8, 1), cx))
        }
    }

    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
        irori_ui::hooks::install(
            irori_ui::hooks::Hooks {
                open_friends_dialog: Some(Arc::new(|_, _, _| {
                    panic!("must have an active Steam account to open friends here")
                })),
                ..Default::default()
            },
            cx,
        );
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Row))
            .expect("open game friends row test window")
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    v.run_until_parked();
    let row = v.debug_bounds("row").expect("row rendered");
    let chip = v.debug_bounds("game-friends").expect("chip rendered");
    assert!(chip.size.width > px(0.) && chip.right() <= row.right() + px(0.5));
    v.simulate_click(chip.center(), Default::default());
    v.run_until_parked();
}

#[gpui_kit::test]
fn game_friends_hook_opens_the_matching_app_and_rechecks_identity(cx: &mut TestAppContext) {
    use crate::ui_tests::{open_root_window, setup};
    use irori_ui::hooks::{Hooks, install, manage};
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Page(manage::GameFriends);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().children(self.0.view(None, cx))
        }
    }
    setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let (fixture, port) = crate::test_ports::social_fixture(dir.path());
    let opened = Arc::new(AtomicU32::new(0));
    let observer = opened.clone();
    cx.update(|cx| {
        crate::install_steam_store(port, cx);
        let accounts = irori_ui::models(cx).accounts.clone();
        accounts.update(cx, |a, cx| {
            a.online = true;
            cx.notify();
        });
        install(
            Hooks {
                open_friends_dialog: Some(Arc::new(move |source, _, _| {
                    let FriendsSourceKind::SteamGame(app) = source else {
                        panic!("expected Steam game")
                    };
                    observer.store(app, Ordering::SeqCst);
                })),
                game_friends: Some(watch_game_friends),
                ..Default::default()
            },
            cx,
        );
    });
    let (mut v, page) = open_root_window(cx, 1300., 780., |_, cx| {
        assert!(manage::game_friends(SteamLink::Title(1), cx).is_none());
        Page(manage::game_friends(SteamLink::Own(1), cx).unwrap())
    });
    for _ in 0..100 {
        v.run_until_parked();
        if v.debug_bounds("game-friends").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let chip = v
        .debug_bounds("game-friends")
        .expect("preview repaints its page");
    v.simulate_click(chip.center(), Default::default());
    v.run_until_parked();
    assert_eq!(opened.swap(0, Ordering::SeqCst), 1);
    v.update(|window, cx| {
        let handle = &page.read(cx).0;
        assert_eq!(handle.app_id(cx), Some(1));
        fixture.owner.store(77, Ordering::SeqCst);
        assert!(handle.app_id(cx).is_none());
        assert!(handle.view(None, cx).is_none());
        page.update(cx, |page, cx| page.0.open(window, cx));
    });
    assert_eq!(opened.load(Ordering::SeqCst), 0);
}

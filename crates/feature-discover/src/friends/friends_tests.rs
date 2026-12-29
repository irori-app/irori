//! Offline unit and GPUI tests for opt-in Battle.net Friends.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::Result;
use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, WindowOptions};
use irori_core::{LoginApproval, Runner, SessionExpired};
use irori_ui::store_ports::battlenet::{
    BattleNetFriend, BattleNetFriends, BattleNetOnlineState, BattleNetPort,
};

use super::battlenet::{is_online, state_text};
use super::other::{explanation, launchers_label};
use super::{FriendsDialog, FriendsSource, battlenet_error_message};

struct MockBattleNetPort {
    enabled: bool,
    snapshot: Option<BattleNetFriends>,
}

#[irori_core::async_trait]
impl BattleNetPort for MockBattleNetPort {
    fn friends_enabled(&self) -> bool {
        self.enabled
    }

    async fn friends(&self, _force: bool) -> Result<Option<BattleNetFriends>> {
        if !self.enabled {
            return Ok(None);
        }
        Ok(self.snapshot.clone())
    }
}

#[gpui_kit::test]
fn friends_all_keeps_other_networks_usable_during_battlenet_checkpoint(cx: &mut TestAppContext) {
    use irori_ui::store_ports::launchers::{XboxFriend, XboxFriends, XboxOnlineState};
    crate::ui_tests::setup(cx);
    let port = Arc::new(CountingBattleNetPort {
        calls: AtomicUsize::new(0),
        next: Mutex::new(ScriptedReply::Checkpoint),
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| {
                FriendsDialog::new(None, None, Some(port.clone()), FriendsSource::All, w, cx)
            })
        })
        .unwrap()
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for _ in 0..100 {
        vcx.run_until_parked();
        if vcx.update(|_, cx| view.read(cx).auto_refresh_paused(FriendsSource::BattleNet)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            assert!(this.auto_refresh_paused(FriendsSource::BattleNet));
            this.show_xbox(
                XboxFriends {
                    list: vec![XboxFriend {
                        xuid: "123".into(),
                        gamertag: "One#123".into(),
                        state: XboxOnlineState::Unknown,
                        picture: String::new(),
                        playing: None,
                        favorite: false,
                        follows_back: false,
                    }],
                    read_at: Some(Instant::now()),
                },
                cx,
            );
            this.tick_auto_refresh(cx);
            assert_eq!((this.activity.online, this.activity.total), (0, 1));
        })
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("xbox-friend-123").is_some());
    assert_eq!(port.calls.load(Ordering::SeqCst), 1);
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.set_filter(super::activity::Presence::Online, cx)
        })
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("xbox-friend-123").is_none());
}

fn sample_friends() -> BattleNetFriends {
    BattleNetFriends {
        list: vec![
            BattleNetFriend {
                account_id: 101,
                battle_tag: "Thrall#1234".into(),
                full_name: Some("Go'el".into()),
                state: BattleNetOnlineState::Online,
                playing: Some("World of Warcraft".into()),
                favorite: true,
                note: Some("Raid lead".into()),
            },
            BattleNetFriend {
                account_id: 102,
                battle_tag: "Jaina#5678".into(),
                full_name: None,
                state: BattleNetOnlineState::Online,
                playing: None,
                favorite: false,
                note: None,
            },
            BattleNetFriend {
                account_id: 103,
                battle_tag: "Sylvanas#9012".into(),
                full_name: None,
                state: BattleNetOnlineState::Busy,
                playing: None,
                favorite: false,
                note: None,
            },
            BattleNetFriend {
                account_id: 104,
                battle_tag: "Anduin#3456".into(),
                full_name: None,
                state: BattleNetOnlineState::Away,
                playing: None,
                favorite: false,
                note: None,
            },
            BattleNetFriend {
                account_id: 105,
                battle_tag: "Arthas#7890".into(),
                full_name: None,
                state: BattleNetOnlineState::Offline,
                playing: None,
                favorite: false,
                note: None,
            },
        ],
        read_at: Instant::now(),
    }
}

#[test]
fn battlenet_friend_state_text_and_online_classification() {
    crate::i18n::register();
    let friends = sample_friends().list;
    assert!(is_online(&friends[0]));
    assert!(is_online(&friends[1]));
    assert!(is_online(&friends[2]));
    assert!(is_online(&friends[3]));
    assert!(!is_online(&friends[4]));

    assert!(state_text(&friends[0]).contains("World of Warcraft"));
    assert_eq!(state_text(&friends[1]), "Online");
    assert_eq!(state_text(&friends[2]), "Busy");
    assert_eq!(state_text(&friends[3]), "Away");
    assert_eq!(state_text(&friends[4]), "Offline");
}

#[test]
fn other_sources_omits_battlenet_when_tab_is_shown() {
    crate::i18n::register();
    assert_eq!(
        launchers_label(false),
        "Battle.net · EA app · Ubisoft Connect · Rockstar"
    );
    assert_eq!(launchers_label(true), "EA app · Ubisoft Connect · Rockstar");
    let opt_in = explanation("launchers", false);
    assert!(
        opt_in.contains("Battle.net") && opt_in.contains("opt-in"),
        "expected Battle.net opt-in guidance when tab is hidden, got: {opt_in}"
    );
    assert!(!explanation("launchers", true).contains("Battle.net"));
}

#[test]
fn battlenet_errors_are_localized_and_never_leak_microsoft_or_internal_details() {
    crate::i18n::register();
    let checkpoint = battlenet_error_message(&anyhow::Error::new(LoginApproval::new(
        "https://us.account.battle.net/login/challenge/abc",
    )));
    assert!(checkpoint.contains("Battle.net"), "got: {checkpoint}");
    assert!(
        !checkpoint.contains("Microsoft"),
        "checkpoint must not show Microsoft wording: {checkpoint}"
    );
    assert!(
        !checkpoint.contains("challenge/abc"),
        "checkpoint must not leak URL: {checkpoint}"
    );

    let expired = battlenet_error_message(&anyhow::Error::new(SessionExpired::new(
        Runner::BattleNet,
        "raw token refused",
    )));
    assert!(expired.contains("Battle.net"), "got: {expired}");
    assert!(
        !expired.contains("raw token refused"),
        "expired should use localized copy: {expired}"
    );

    let internal = battlenet_error_message(&anyhow::anyhow!(
        "Could not load Battle.net friends: bgs protobuf wire error field 42"
    ));
    assert!(internal.contains("Battle.net"), "got: {internal}");
    assert!(
        !internal.contains("protobuf"),
        "internal errors must not leak into UI: {internal}"
    );
}

enum ScriptedReply {
    Ok(Option<BattleNetFriends>),
    Checkpoint,
    Expired,
    NetworkError,
}

struct CountingBattleNetPort {
    calls: AtomicUsize,
    next: Mutex<ScriptedReply>,
}

#[irori_core::async_trait]
impl BattleNetPort for CountingBattleNetPort {
    fn friends_enabled(&self) -> bool {
        true
    }

    async fn friends(&self, _force: bool) -> Result<Option<BattleNetFriends>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match &*self.next.lock().unwrap() {
            ScriptedReply::Ok(snap) => Ok(snap.clone()),
            ScriptedReply::Checkpoint => Err(anyhow::Error::new(LoginApproval::new(
                "https://us.account.battle.net/login/challenge/xyz",
            ))),
            ScriptedReply::Expired => Err(anyhow::Error::new(SessionExpired::new(
                Runner::BattleNet,
                "token refused",
            ))),
            ScriptedReply::NetworkError => Err(anyhow::anyhow!("internal websocket reset 1006")),
        }
    }
}

#[gpui_kit::test]
fn battlenet_auto_refresh_pauses_on_checkpoint_until_manual_refresh(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let port = Arc::new(CountingBattleNetPort {
        calls: AtomicUsize::new(0),
        next: Mutex::new(ScriptedReply::Checkpoint),
    });
    let dyn_port: Arc<dyn BattleNetPort> = port.clone();

    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                FriendsDialog::new(
                    None,
                    None,
                    Some(dyn_port),
                    FriendsSource::BattleNet,
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let wait_calls = |vcx: &mut VisualTestContext, expected: usize| {
        for _ in 0..40 {
            vcx.run_until_parked();
            if port.calls.load(Ordering::SeqCst) >= expected
                && vcx.update(|_, cx| view.read(cx).failure().is_some())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    wait_calls(&mut vcx, 1);

    let failure = vcx
        .update(|_, cx| view.read(cx).failure())
        .expect("checkpoint sets failure");
    assert!(failure.contains("Battle.net"));
    assert!(!failure.contains("Microsoft"));
    assert!(vcx.update(|_, cx| view.read(cx).auto_refresh_paused(FriendsSource::BattleNet)));

    let calls_before = port.calls.load(Ordering::SeqCst);
    vcx.update(|_, cx| view.update(cx, |v, cx| v.tick_auto_refresh(cx)));
    vcx.run_until_parked();
    assert_eq!(
        port.calls.load(Ordering::SeqCst),
        calls_before,
        "periodic auto-refresh must not hammer BGS after a checkpoint"
    );

    // Explicit manual refresh retries once; after succeeding, auto-refresh resumes.
    *port.next.lock().unwrap() = ScriptedReply::Ok(Some(sample_friends()));
    vcx.update(|_, cx| view.update(cx, |v, cx| v.manual_refresh(cx)));
    for _ in 0..40 {
        vcx.run_until_parked();
        if vcx.update(|_, cx| view.read(cx).failure().is_none())
            && port.calls.load(Ordering::SeqCst) > calls_before
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(port.calls.load(Ordering::SeqCst), calls_before + 1);
    assert!(vcx.update(|_, cx| view.read(cx).failure().is_none()));
    assert!(!vcx.update(|_, cx| view.read(cx).auto_refresh_paused(FriendsSource::BattleNet)));

    // SessionExpired and Ok(None) also pause auto-refresh without leaking internals.
    for (reply, forbidden) in [
        (ScriptedReply::Expired, "token refused"),
        (ScriptedReply::NetworkError, "websocket"),
        (ScriptedReply::Ok(None), "websocket"),
    ] {
        *port.next.lock().unwrap() = reply;
        let before = port.calls.load(Ordering::SeqCst);
        vcx.update(|_, cx| view.update(cx, |v, cx| v.manual_refresh(cx)));
        for _ in 0..40 {
            vcx.run_until_parked();
            if port.calls.load(Ordering::SeqCst) > before
                && vcx.update(|_, cx| view.read(cx).failure().is_some())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let msg = vcx
            .update(|_, cx| view.read(cx).failure())
            .expect("error message displayed");
        assert!(!msg.contains(forbidden), "leaked '{forbidden}' in '{msg}'");
        assert!(vcx.update(|_, cx| view.read(cx).auto_refresh_paused(FriendsSource::BattleNet)));
        let after = port.calls.load(Ordering::SeqCst);
        vcx.update(|_, cx| view.update(cx, |v, cx| v.tick_auto_refresh(cx)));
        vcx.run_until_parked();
        assert_eq!(port.calls.load(Ordering::SeqCst), after);
    }
}

#[gpui_kit::test]
fn battlenet_tab_is_hidden_when_opt_in_friends_is_disabled(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let port: Arc<dyn BattleNetPort> = Arc::new(MockBattleNetPort {
        enabled: false,
        snapshot: Some(sample_friends()),
    });
    cx.update(|cx| irori_ui::store_ports::install_battlenet_port(Some(port.clone()), cx));
    assert!(
        !cx.update(|cx| crate::battlenet_friends_available(cx)),
        "disabled Battle.net friends port must not advertise availability"
    );

    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                FriendsDialog::new(None, None, Some(port), FriendsSource::BattleNet, window, cx)
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let (shown_tabs, active) = vcx.update(|_, cx| view.read(cx).shown_tabs());
    assert_eq!(
        (shown_tabs, active),
        (vec![FriendsSource::Other], FriendsSource::Other)
    );
    assert!(vcx.debug_bounds("friends-other-launchers").is_some());
    assert!(vcx.debug_bounds("battlenet-friend-101").is_none());

    vcx.update(|_, cx| irori_ui::store_ports::install_battlenet_port(None, cx));
}

#[gpui_kit::test]
fn battlenet_tab_renders_friends_and_status_when_enabled(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let snapshot = sample_friends();
    let port: Arc<dyn BattleNetPort> = Arc::new(MockBattleNetPort {
        enabled: true,
        snapshot: Some(snapshot.clone()),
    });
    cx.update(|cx| irori_ui::store_ports::install_battlenet_port(Some(port.clone()), cx));
    assert!(
        cx.update(|cx| crate::battlenet_friends_available(cx)),
        "enabled Battle.net friends port advertises availability"
    );
    assert!(cx.update(|cx| crate::friends_available(cx)));

    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                FriendsDialog::new(None, None, Some(port), FriendsSource::BattleNet, window, cx)
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| view.update(cx, |v, cx| v.show_battlenet(snapshot, cx)));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let (shown_tabs, active) = vcx.update(|_, cx| view.read(cx).shown_tabs());
    assert_eq!(
        (shown_tabs, active),
        (
            vec![FriendsSource::BattleNet, FriendsSource::Other],
            FriendsSource::BattleNet
        )
    );
    for selector in [
        "battlenet-friend-101",
        "battlenet-friend-102",
        "battlenet-friend-103",
        "battlenet-friend-104",
        "battlenet-friend-105",
    ] {
        assert!(vcx.debug_bounds(selector).is_some(), "{selector} is listed");
    }
    assert!(
        vcx.debug_bounds("battlenet-friend-fav-101").is_some(),
        "favorite indicator renders for favorite friend"
    );
    assert!(
        vcx.debug_bounds("battlenet-friend-fav-102").is_none(),
        "favorite indicator omitted for non-favorite friend"
    );

    vcx.update(|_, cx| irori_ui::store_ports::install_battlenet_port(None, cx));
}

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
    press(&mut v, Pad::NextPage);
    assert_eq!(v.update(|_, cx| view.read(cx).tab), FriendsSource::Steam);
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

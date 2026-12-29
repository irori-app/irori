//! Exercise local pins through the real controller, search and store paths.
//! Each TestAppContext owns its own in-memory pin cache.
use super::{
    FriendsDialog, FriendsSource as Source,
    activity::{Key, Presence},
};
use crate::test_ports::social_fixture;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, WindowOptions};
use std::sync::{Arc, atomic::Ordering};
use std::time::Duration;

use irori_ui::gamepad::GamepadInput as Pad;
use irori_ui::store_ports::steam::SteamPort;

fn open(
    cx: &mut TestAppContext,
    port: Arc<dyn SteamPort>,
) -> (VisualTestContext, Entity<FriendsDialog>) {
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| FriendsDialog::new(Some(port), None, None, Source::All, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    for _ in 0..100 {
        v.run_until_parked();
        if v.update(|_, cx| view.read(cx).activity.total == 6) {
            return (v, view);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("Steam snapshot did not load");
}

fn assert_counts(s: &FriendsDialog) {
    let a = &s.activity;
    assert_eq!((a.total, a.online, a.playing), (6, 2, 1));
    assert_eq!(a.games.len(), 1);
    assert_eq!(a.games[0].count, 1);
}

#[gpui_kit::test]
fn friends_controller_pins_survive_a_new_view_without_inflating_filtered_results(
    cx: &mut TestAppContext,
) {
    crate::ui_tests::setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let (_, port) = social_fixture(dir.path());
    let (mut first, view) = open(cx, port.clone());
    first.update(|w, cx| {
        view.update(cx, |s, cx| {
            s.control(Pad::Down, w, cx);
            assert_eq!(s.activity.current().unwrap().key, Key::Steam(20));
            s.control(Pad::Menu, w, cx);
            assert!(s.is_favorite(&Key::Steam(20)));
            assert_eq!(s.activity.heading(Source::All), Some(0));
            // The focus follows the same contact into Favorites, without a duplicate.
            assert_eq!(s.activity.current().unwrap().section(), Source::All);
            assert_eq!(
                s.activity
                    .rows
                    .iter()
                    .filter(|r| r.key == Key::Steam(20))
                    .count(),
                1
            );
            s.toggle_group(Source::All, cx);
            assert_eq!(
                s.activity
                    .rows
                    .iter()
                    .filter(|r| r.key == Key::Steam(20) && !r.pinned)
                    .count(),
                1
            );
            assert_counts(s);
            s.toggle_group(Source::All, cx);
            assert_eq!(s.activity.rows.iter().filter(|r| r.pinned).count(), 1);
            assert_counts(s);
            for filter in [Presence::Online, Presence::Playing] {
                s.set_filter(filter, cx);
                assert!(s.activity.heading(Source::All).is_none());
                assert_eq!(
                    s.activity
                        .rows
                        .iter()
                        .filter(|r| r.key == Key::Steam(20))
                        .count(),
                    1
                );
                assert_counts(s);
            }
            s.set_filter(Presence::All, cx);
            s.search
                .update(cx, |input, cx| input.replace_all("Player 20", w, cx));
        })
    });
    first.run_until_parked();
    first.update(|w, cx| {
        view.update(cx, |s, cx| {
            assert_eq!(s.activity.rows.len(), 2);
            assert_eq!(s.activity.rows[0].key, Key::Group(Source::Steam));
            assert_eq!(s.activity.rows[1].key, Key::Steam(20));
            assert_counts(s);
            s.search
                .update(cx, |input, cx| input.replace_all("", w, cx));
        })
    });
    first.run_until_parked();
    let (mut second, other) = open(cx, port);
    second.update(|w, cx| {
        other.update(cx, |s, cx| {
            assert_eq!(s.activity.heading(Source::All), Some(0));
            assert!(s.is_favorite(&Key::Steam(20)));
            if s.activity.current().unwrap().section() == Source::Steam {
                s.control(Pad::PrevPage, w, cx);
            }
            assert_eq!(s.activity.current().unwrap().key, Key::Group(Source::All));
            s.control(Pad::Down, w, cx);
            assert!(s.activity.current().unwrap().pinned);
            s.control(Pad::Menu, w, cx);
            assert!(!s.is_favorite(&Key::Steam(20)));
            assert!(s.activity.heading(Source::All).is_none());
            assert_eq!(s.activity.current().unwrap().key, Key::Steam(20));
            assert_counts(s);
        })
    });
    first.run_until_parked();
    assert!(first.update(|_, cx| view.read(cx).activity.heading(Source::All).is_none()));
}

#[gpui_kit::test]
fn friends_offline_pin_respects_collapsed_store_and_account_switch(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let (fixture, port) = social_fixture(dir.path());
    let (mut v, view) = open(cx, port);
    v.update(|w, cx| {
        view.update(cx, |s, cx| {
            for _ in 0..3 {
                s.control(Pad::Down, w, cx);
            }
            assert_eq!(
                s.activity.current().unwrap().key,
                Key::Offline(Source::Steam)
            );
            s.control(Pad::Confirm, w, cx);
            s.control(Pad::Down, w, cx);
            assert_eq!(s.activity.current().unwrap().key, Key::Steam(22));
            s.control(Pad::Menu, w, cx);
            s.toggle_offline(Source::Steam, cx);
            let pinned = s
                .activity
                .rows
                .iter()
                .filter(|r| r.key == Key::Steam(22))
                .collect::<Vec<_>>();
            assert_eq!(pinned.len(), 1);
            assert!(pinned[0].pinned);
            assert_eq!(s.activity.group(&s.activity.rows[0]).unwrap().online, 0);
            assert_counts(s);
            s.set_filter(Presence::Online, cx);
            assert!(!s.activity.rows.iter().any(|r| r.key == Key::Steam(22)));
            s.set_filter(Presence::All, cx);
            // The fixture's second owner has no network response. Supply the
            // same contacts locally so identity, not missing data, is tested.
            fixture.owner.store(11, Ordering::SeqCst);
            assert!(s.sync_accounts(cx));
            s.show(fixture.snapshot.clone(), cx);
            assert!(!s.is_favorite(&Key::Steam(22)));
            assert!(s.activity.heading(Source::All).is_none());
            fixture.owner.store(10, Ordering::SeqCst);
            assert!(s.sync_accounts(cx));
            s.show(fixture.snapshot.clone(), cx);
            assert!(s.is_favorite(&Key::Steam(22)));
            assert_eq!(s.activity.heading(Source::All), Some(0));
            assert_counts(s);
        })
    });
}

#[gpui_kit::test]
fn friends_all_pinned_keeps_counts_and_fold_all_round_trips(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let (_, port) = social_fixture(dir.path());
    let (mut v, view) = open(cx, port);
    v.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.toggle_offline(Source::Steam, cx);
            for id in 20..=25 {
                s.toggle_favorite(&Key::Steam(id), cx);
                assert_counts(s);
            }
            assert!(s.activity.heading(Source::Steam).is_none());
            assert_eq!(s.activity.rows.iter().filter(|r| r.pinned).count(), 6);
            s.toggle_all(cx);
            assert!(!s.activity.any_open());
            assert!(s.activity.heading(Source::Steam).is_some());
            s.toggle_all(cx);
            assert_eq!(s.activity.rows.iter().filter(|r| r.pinned).count(), 6);
            assert_counts(s);
            s.toggle_group(Source::All, cx);
            assert_eq!(
                s.activity
                    .rows
                    .iter()
                    .filter(|r| matches!(r.key, Key::Steam(_)))
                    .count(),
                6
            );
            assert_counts(s);
        })
    });
}

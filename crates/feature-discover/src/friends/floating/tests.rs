use super::*;
use crate::friends::{friends_page, install_steam_store};
use crate::test_ports::social_fixture;
use gpui_kit::{TestAppContext, WindowOptions};
use std::sync::Arc;

fn fixture(
    cx: &mut TestAppContext,
) -> (
    AnyWindowHandle,
    Arc<crate::test_ports::TestSocial>,
    tempfile::TempDir,
) {
    crate::ui_tests::setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let (social, port) = social_fixture(dir.path());
    let handle = cx.update(|cx| {
        install_steam_store(port, cx);
        install(|_, _| {}, cx);
        let (handle, _) = gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            friends_page(w, cx)
                .downcast::<FriendsDialog>()
                .ok()
                .unwrap()
        })
        .unwrap();
        main_opened(handle, cx);
        handle
    });
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            let ui = &mut Arc::make_mut(&mut s.app).ui;
            ui.friends_bubble = true;
            ui.friends_bubble_minimized = true;
            cx.notify();
        });
    });
    (handle, social, dir)
}

#[gpui_kit::test]
fn friends_desktop_tracks_notification_and_panel_outlines(cx: &mut TestAppContext) {
    let (_, _social, _dir) = fixture(cx);
    cx.update(windows::open_list);
    cx.update(|cx| {
        let desktop = cx.global::<Desktop>();
        let bubble = desktop.bubble.unwrap();
        let panel = desktop.list.clone().unwrap();
        panel
            .handle
            .update(cx, |_, w, cx| {
                let _ = w.draw(cx);
                let surfaces = &w.painted_scene().window_surfaces;
                assert_eq!(surfaces.len(), 1);
                assert!(surfaces[0].radii.bottom_left.0 > 0.);
            })
            .unwrap();
        for count in [0, 1, 0] {
            cx.global_mut::<Desktop>().inbox.live(2, 1, count == 0);
            cx.global_mut::<Desktop>().alert = (count > 0).then(|| Alert {
                owner: (1, 0),
                friend: 2,
                avatar: String::new(),
                name: "Player".into(),
                target: panel.view.clone(),
            });
            bubble
                .update(cx, |_, w, cx| {
                    let _ = w.draw(cx);
                    let surfaces = &w.painted_scene().window_surfaces;
                    assert_eq!(surfaces.len(), 1 + count);
                    let circle = surfaces[0];
                    assert_eq!(circle.radii.top_left.0 * 2., circle.bounds.size.width.0);
                    if let Some(badge) = surfaces.get(1) {
                        assert!(badge.bounds.top() < circle.bounds.top());
                        assert!(badge.radii.top_right.0 > 0.);
                    }
                })
                .unwrap();
        }
    });
}

#[gpui_kit::test]
fn friends_desktop_creates_one_bubble_and_cleans_up_on_close(cx: &mut TestAppContext) {
    let (main, _social, _dir) = fixture(cx);
    let first = cx.update(|cx| cx.global::<Desktop>().bubble.unwrap());
    cx.update(reconcile);
    cx.update(|cx| {
        assert_eq!(cx.global::<Desktop>().bubble, Some(first));
        assert_eq!(cx.windows().len(), 2);
        windows::open_list(cx);
    });
    cx.update(|cx| {
        assert_eq!(cx.windows().len(), 3);
        cx.global_mut::<Desktop>().visible = false;
        reconcile(cx);
        assert_eq!(cx.global::<Desktop>().bubble, Some(first));
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).ui.friends_bubble_minimized = false;
            cx.notify();
        });
    });
    cx.update(|cx| {
        assert_eq!(cx.windows(), vec![main]);
        cx.global_mut::<Desktop>().visible = true;
        reconcile(cx);
        assert!(cx.global::<Desktop>().bubble.is_some());
        windows::open_list(cx);
        main_closed(cx);
    });
    cx.update(|cx| assert_eq!(cx.windows(), vec![main]));
}

#[gpui_kit::test]
fn friends_desktop_reuses_the_open_conversation_across_windows(cx: &mut TestAppContext) {
    let (_, social, _dir) = fixture(cx);
    cx.update(windows::open_list);
    for first in [true, false] {
        cx.update(|cx| {
            let state = cx.global::<Desktop>();
            let panel = if first { &state.page } else { &state.list };
            let panel = panel.clone().unwrap();
            panel
                .handle
                .update(cx, |_, w, cx| {
                    panel
                        .view
                        .update(cx, |v, cx| {
                            v.show(social.snapshot.clone(), cx);
                            v.message(20, w, cx);
                            assert_eq!(v.chat.is_some(), first);
                        })
                        .unwrap()
                })
                .unwrap();
        });
    }
    cx.update(main_closed);
}

#[gpui_kit::test]
fn friends_desktop_moves_a_draft_to_a_real_second_window_and_back(cx: &mut TestAppContext) {
    let (main, social, _dir) = fixture(cx);
    cx.update(windows::open_list);
    cx.update(|cx| {
        let list = cx.global::<Desktop>().list.clone().unwrap();
        list.handle
            .update(cx, |_, w, cx| {
                list.view
                    .update(cx, |v, cx| {
                        v.show(social.snapshot.clone(), cx);
                        v.message(20, w, cx);
                        v.chat
                            .as_ref()
                            .unwrap()
                            .draft
                            .update(cx, |d, cx| d.set_value("draft", w, cx));
                        let h = v.take_chat(cx).unwrap();
                        detach(h, w, cx);
                    })
                    .unwrap()
            })
            .unwrap();
    });
    cx.update(|cx| {
        assert_eq!(cx.windows().len(), 4);
        let panel = cx
            .global::<Desktop>()
            .detached
            .as_ref()
            .unwrap()
            .panel
            .clone();
        panel
            .handle
            .update(cx, |_, w, cx| {
                let _ = w.draw(cx);
                let surfaces = &w.painted_scene().window_surfaces;
                assert_eq!(surfaces.len(), 1);
                assert!(surfaces[0].radii.bottom_right.0 > 0.);
                panel
                    .view
                    .update(cx, |v, cx| {
                        assert!(v.detached);
                        let chat = v.chat.as_ref().unwrap();
                        assert_eq!(chat.draft.read(cx).value().as_ref(), "draft");
                        chat.draft.update(cx, |d, cx| d.set_value("edited", w, cx));
                        let h = v.take_chat(cx).unwrap();
                        attach(h, w, cx);
                    })
                    .unwrap()
            })
            .unwrap();
    });
    cx.update(|cx| {
        assert_eq!(cx.windows().len(), 3);
        windows::park(cx);
        assert!(cx.global::<Desktop>().parked.is_some());
    });
    cx.update(windows::open_list);
    cx.update(|cx| {
        let panel = cx
            .global::<Desktop>()
            .list
            .as_ref()
            .unwrap()
            .view
            .upgrade()
            .unwrap();
        let v = panel.read(cx);
        let chat = v.chat.as_ref().unwrap();
        assert_eq!(chat.draft.read(cx).value().as_ref(), "edited");
        assert!(!chat.connected());
        assert!(social.cancel.lock().unwrap().is_none());
        main_closed(cx);
    });
    cx.update(|cx| assert_eq!(cx.windows(), vec![main]));
}

#[test]
fn friends_bubble_respects_both_opt_ins_and_never_covers_big_screen() {
    for on in [false, true] {
        for minimized in [false, true] {
            assert_eq!(enabled(on, minimized, true, true), on);
            assert_eq!(enabled(on, minimized, false, true), on && minimized);
            assert!(!enabled(on, minimized, true, false));
            assert!(!enabled(on, minimized, false, false));
        }
    }
}

#[gpui_kit::test]
fn monitoring_is_opt_in_and_stops_on_account_change(cx: &mut TestAppContext) {
    let (_, social, _dir) = fixture(cx);
    cx.update(|cx| {
        let owner = (10, 1);
        assert!(!inbox::state(cx).unwrap().watching());
        inbox::toggle(owner, true, cx);
        assert!(inbox::state(cx).unwrap().watching());
        inbox::toggle(owner, true, cx);
        assert!(!inbox::state(cx).unwrap().watching());
        inbox::toggle(owner, false, cx);
        inbox::toggle(owner, true, cx);
        assert!(inbox::state(cx).unwrap().notifications);
        social.owner.store(99, std::sync::atomic::Ordering::SeqCst);
        reconcile(cx);
        assert!(!inbox::state(cx).unwrap().watching());
        assert!(!inbox::state(cx).unwrap().notifications);
        inbox::toggle(owner, true, cx);
        assert!(!inbox::state(cx).unwrap().watching());
    });
    cx.update(main_closed);
}

#[gpui_kit::test]
fn background_counts_survive_tray_without_opening_a_chat(cx: &mut TestAppContext) {
    let (_, social, _dir) = fixture(cx);
    cx.update(|cx| {
        inbox::toggle((10, 1), true, cx);
        main_closed(cx);
    });
    for _ in 0..100 {
        cx.run_until_parked();
        if cx.update(|cx| unread(20, cx) == 3) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    cx.update(|cx| {
        assert_eq!(unread(20, cx), 3);
        assert!(social.cancel.lock().unwrap().is_none());
        assert!(cx.global::<Desktop>().main.is_none());
        inbox::toggle((10, 1), true, cx);
        assert_eq!(unread(20, cx), 0);
    });
}

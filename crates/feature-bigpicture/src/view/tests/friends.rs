//! Exercise the actual GPUI dispatch, dialog focus and drawer handoff without
//! opening a network connection or requiring the Discover satellite.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{Global, InteractiveElement as _, IntoElement as _, div};
use irori_bp_overlay::gamepad::route_in_window;
use irori_ui::components::{ModalShellSpec, open_modal_shell};
use irori_ui::gamepad::GamepadInput;
use irori_ui::hooks::{FriendsSourceKind, Hooks};
use irori_ui::i18n::t;
use irori_ui_bigpicture::overlay_state::{
    PendingBpDest, set_pending_bp_dest, set_pending_ingame_return,
};

use super::*;
use crate::layout::HomeLayout;
use crate::view::HomeFocus;

#[derive(Default)]
struct ModalInputs(Vec<GamepadInput>);
impl Global for ModalInputs {}

fn install_friends(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.default_global::<Hooks>().open_friends_dialog = Some(Arc::new(|source, w, cx| {
            assert_eq!(source, FriendsSourceKind::All);
            assert!(!w.has_active_dialog(cx));
            // Mirror the Discover panel's modal and deferred content focus.
            // The real gamepad router must reach this body, not Home or Menu.
            let focus = cx.focus_handle();
            let panel_focus = focus.clone();
            open_modal_shell(
                ModalShellSpec::new(t("manage.friends.title"), 46.),
                Rc::new(move |_, _| {
                    div()
                        .id("friends-hub-test")
                        .track_focus(&panel_focus)
                        .on_action(|_: &gamepad::Down, _, cx| {
                            cx.default_global::<ModalInputs>()
                                .0
                                .push(GamepadInput::Down);
                            cx.stop_propagation();
                        })
                        .on_action(|_: &gamepad::Back, window, cx| {
                            cx.default_global::<ModalInputs>()
                                .0
                                .push(GamepadInput::Back);
                            cx.stop_propagation();
                            window.close_dialog(cx);
                        })
                        .into_any_element()
                }),
                None,
                w,
                cx,
            );
            w.defer(cx, move |w, cx| focus.focus(w, cx));
        }));
    });
}

fn close_friends(handle: AnyWindowHandle, view: &Entity<BigPictureView>, cx: &mut TestAppContext) {
    for input in [GamepadInput::Down, GamepadInput::Back] {
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            assert!(window.has_active_dialog(cx));
            assert!(!view.read(cx).focus.is_focused(window));
            route_in_window(input, window, cx);
        })
        .unwrap();
    }
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(
            std::mem::take(&mut cx.default_global::<ModalInputs>().0),
            [GamepadInput::Down, GamepadInput::Back]
        );
        assert!(!window.has_active_dialog(cx));
        assert!(view.read(cx).focus.is_focused(window));
    })
    .unwrap();
}

#[gpui_kit::test]
fn friends_from_home_and_menu_restore_controller_focus(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    view.update(cx, |v, _| v.look.layout = HomeLayout::Shelves);
    cx.dispatch_action(handle, gamepad::Up);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.home_focus, HomeFocus::Games);
        assert!(!v.quick_rows(cx).contains(&QuickRow::NavFriends));
    });
    install_friends(cx);
    cx.dispatch_action(handle, gamepad::Right);
    let selected = focused_title(&view, cx);
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Confirm);
    close_friends(handle, &view, cx);
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::Friends));
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::Games));
    assert_eq!(focused_title(&view, cx), selected);

    cx.dispatch_action(handle, gamepad::Menu);
    let ix = cx.read(|cx| {
        view.read(cx)
            .quick_rows(cx)
            .iter()
            .position(|row| *row == QuickRow::NavFriends)
            .unwrap()
    });
    for _ in 0..ix {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    close_friends(handle, &view, cx);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Menu { ix })));
    cx.dispatch_action(handle, gamepad::Back);
    assert_eq!(focused_title(&view, cx), selected);
}

#[gpui_kit::test]
fn friends_above_the_first_row_respect_shelf_navigation(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    install_friends(cx);
    for layout in HomeLayout::ALL {
        view.update(cx, |v, cx| {
            v.look.layout = layout;
            v.grid = Default::default();
            v.rows.resize(2, v.rows.first().unwrap().clone());
            cx.notify();
        });
        let rail = layout.uses_shelf_rail();
        if rail {
            cx.dispatch_action(handle, gamepad::Up);
            cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::ShelfBar, "{layout:?}"));
        }
        cx.dispatch_action(handle, gamepad::Up);
        cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::Friends, "{layout:?}"));
        cx.dispatch_action(handle, gamepad::Down);
        if rail {
            cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::ShelfBar));
            cx.dispatch_action(handle, gamepad::Down);
        }
        cx.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::Games));
    }
}

#[gpui_kit::test]
fn friends_accessible_even_with_empty_library(cx: &mut TestAppContext) {
    init_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    backend.set_power_system(Arc::new(FakePower::default()));
    let (handle, view) = open_with_backend(cx, backend);
    install_friends(cx);
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Confirm);
    close_friends(handle, &view, cx);
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.empty_ix, 0);
        assert_eq!(v.home_focus, HomeFocus::Games);
    });
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn friends_button_accepts_pointer_click_without_covering_clock(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    install_friends(cx);
    let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
    for (width, height) in [
        (800., 540.),
        (1280., 800.),
        (1920., 1080.),
        (2520., 1080.),
        (3840., 1080.),
    ] {
        visual.simulate_resize(size(px(width), px(height)));
        visual.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        let button = visual.debug_bounds("bp-home-friends").unwrap();
        let clock = visual.debug_bounds("bp-clock").unwrap();
        assert!(
            button.right() <= clock.left(),
            "{width}x{height} {button:?} {clock:?}"
        );
        visual.simulate_click(button.center(), gpui_kit::Modifiers::none());
        close_friends(handle, &view, &mut visual);
        visual.read(|cx| assert_eq!(view.read(cx).home_focus, HomeFocus::Friends));
    }
}

#[gpui_kit::test]
fn friends_handoff_after_game_exit_is_consumed_once(cx: &mut TestAppContext) {
    let (handle, view) = open(cx);
    install_friends(cx);
    view.update(cx, |v, cx| {
        v.set_tab(Tab::Library, cx);
        set_pending_bp_dest(
            Some(PendingBpDest::Friends(GameId::new(Runner::Gog, "a"))),
            cx,
        );
        set_pending_ingame_return(true, cx);
        cx.notify();
    });
    cx.update_window(handle, |_, w, cx| w.draw(cx).clear(cx))
        .unwrap();
    close_friends(handle, &view, cx);
    cx.update_window(handle, |_, w, cx| {
        w.draw(cx).clear(cx);
        assert!(!w.has_active_dialog(cx));
        assert_eq!(view.read(cx).tab, Tab::Home);
        assert!(view.read(cx).overlay.is_none());
    })
    .unwrap();
}

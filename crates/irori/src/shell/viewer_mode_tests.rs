//! UI and defensive-guard tests for Viewer mode in the shell, title bar,
//! and system tray.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, px, size,
};
use irori_ui::models::models;

use super::title_bar_tests;

struct ViewerTitleBarHarness {
    downloads: Entity<irori_manage::DownloadsPill>,
}

impl Render for ViewerTitleBarHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::component::h_flex()
            .size_full()
            .child(crate::title_bar::content(
                window,
                cx,
                crate::title_bar::RailConfig {
                    show: false,
                    collapsed: false,
                    left_inset_px: 0.,
                },
                |_, _, _| {},
                |_, _, _| {},
                None,
                self.downloads.clone().into_any_element(),
            ))
    }
}

#[gpui_kit::test]
fn title_bar_viewer_mode_pill_and_one_click_exit(cx: &mut TestAppContext) {
    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, _store) = title_bar_tests::start(cx);
    backend.settings.update_app(|s| s.ui.viewer_mode = false);

    let (handle, _view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1200.), px(64.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    let downloads = cx.new(irori_manage::DownloadsPill::new);
                    cx.new(|_| ViewerTitleBarHarness { downloads })
                },
            )
        })
        .expect("title bar window opens");

    let redraw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("draw");
    };
    redraw(cx);

    // Off by default: pill is hidden.
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        assert!(vcx.debug_bounds("viewer-mode-pill").is_none());
    }

    // Turn Viewer mode on: pill appears immediately.
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).ui.viewer_mode = true;
            cx.notify();
        });
    });
    redraw(cx);
    let pill_bounds = {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.debug_bounds("viewer-mode-pill")
            .expect("Viewer mode pill should appear in title bar")
    };

    // Clicking the pill exits Viewer mode in one click.
    {
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.simulate_click(pill_bounds.center(), gpui_kit::Modifiers::default());
        vcx.run_until_parked();
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while backend.settings.app().ui.viewer_mode {
        assert!(
            Instant::now() < deadline,
            "clicking Viewer mode pill should persist viewer_mode = false"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn launch_game_refuses_in_viewer_mode_with_notice(cx: &mut TestAppContext) {
    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, store) = title_bar_tests::start(cx);
    let id = title_bar_tests::add_titled_game(cx, &backend, &store, "Blocked Game");
    let (handle, _) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let downloads = cx.new(irori_manage::DownloadsPill::new);
                let _ = window;
                cx.new(|_| ViewerTitleBarHarness { downloads })
            })
        })
        .expect("window opens");

    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).ui.viewer_mode = true;
            cx.notify();
        });
    });
    cx.run_until_parked();

    let launch_id = id.clone();
    let install_id = id.clone();
    cx.update_window(handle, |_, window, cx| {
        window.clear_notifications(cx);
        super::launch_game(launch_id, window, cx);
        assert_eq!(
            window.notifications(cx).len(),
            1,
            "Viewer mode launch guard should push one informational notice"
        );
        window.clear_notifications(cx);
        super::install_game(install_id, window, cx);
        assert_eq!(
            window.notifications(cx).len(),
            1,
            "Viewer mode install guard should push one informational notice"
        );
        assert!(!window.has_active_dialog(cx));
    })
    .expect("launch and install guards");
    cx.run_until_parked();

    assert_eq!(
        cx.read(|cx| models(cx).statuses.read(cx).kind(&id)),
        None,
        "Viewer mode must prevent game launch"
    );
}

#[gpui_kit::test]
fn recent_games_for_tray_is_empty_in_viewer_mode(cx: &mut TestAppContext) {
    let _tour_lock = title_bar_tests::lock_tour_test();
    let (backend, store) = title_bar_tests::start(cx);
    let id = title_bar_tests::add_titled_game(cx, &backend, &store, "Tray Recent Game");
    let key = id.key();
    backend.userdata.update(Some(&id), |u| u.recent.push(key));
    backend.settings.update_app(|s| s.ui.viewer_mode = false);

    assert!(
        crate::recent_games_for_tray(&backend)
            .iter()
            .any(|(gid, _)| *gid == id),
        "recent tray list includes played game outside Viewer mode"
    );

    backend.settings.update_app(|s| s.ui.viewer_mode = true);
    assert!(
        crate::recent_games_for_tray(&backend).is_empty(),
        "recent tray list must be empty while Viewer mode is active"
    );
    backend.settings.update_app(|s| s.ui.viewer_mode = false);
}

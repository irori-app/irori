//! UI integration tests: real views in headless windows over a backend with
//! no stores, under a temporary `IRORI_HOME`.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Once, RwLock};

use anyhow::{Result, bail};
use futures::future::BoxFuture;
use gpui_kit::{
    AppContext as _, Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, px, size,
};
use irori_core::{
    DynStore, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, MAIN_ACCOUNT, OpContext, Outcome, Paths,
    RemoveArgs, Runner, Store, StoreAccount, UpdateRequest, UserInfo, async_trait,
};
use irori_services::{
    Backend, DownloadItem, DownloadKind, DownloadQueueSnapshot, DownloadState, Permission,
    PowerAction, PowerSystem,
};
use irori_ui::models;

use crate::onboarding::OnboardingStep;
use crate::{AccountsView, DownloadsView, OnboardingEvent, OnboardingView, should_show_onboarding};

struct FakePower;

impl PowerSystem for FakePower {
    fn permissions(&self) -> BoxFuture<'_, Vec<(PowerAction, Permission)>> {
        Box::pin(async {
            vec![
                (PowerAction::Sleep, Permission::Yes),
                (PowerAction::PowerOff, Permission::Yes),
            ]
        })
    }

    fn perform(&self, _: PowerAction) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// Coordinates tests that temporarily mutate shared `Paths` settings on disk
/// (such as toggling `xbox`) so parallel `setup_with` calls never read a
/// transient state from the process-wide test config directory.
static SHARED_SETTINGS_LOCK: RwLock<()> = RwLock::new(());

pub(crate) fn write_settings_lock() -> std::sync::RwLockWriteGuard<'static, ()> {
    SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn setup(cx: &mut TestAppContext) {
    setup_with(cx, Vec::new);
}

pub(crate) fn setup_with(cx: &mut TestAppContext, stores: impl FnOnce() -> Vec<DynStore>) {
    // This integration test receives events from the real Tokio backend.
    cx.executor().allow_parking();
    static PATHS: Once = Once::new();
    PATHS.call_once(|| {
        let dir = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&dir));
    });
    let backend = {
        let _guard = SHARED_SETTINGS_LOCK
            .read()
            .unwrap_or_else(|e| e.into_inner());
        Backend::start_for_tests(|_, _| stores()).expect("backend starts")
    };
    // Never probe the host's real power manager (`logind`/D-Bus) asynchronously
    // during UI tests, which would race header layout and click assertions.
    backend.set_power_system(Arc::new(FakePower));
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::downloads::set_power_choices_for_tests(
            vec![PowerAction::Sleep, PowerAction::PowerOff],
            cx,
        );
    });
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is rendered"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn onboarding_walks_to_the_library(cx: &mut TestAppContext) {
    setup(cx);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(false, window, cx))
        })
        .expect("window opens")
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&view, move |_, e: &OnboardingEvent, _| {
            sink.borrow_mut().push(*e)
        })
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| should_show_onboarding(cx)));

    let expected = [
        OnboardingStep::Sources,
        OnboardingStep::InstallFolder,
        OnboardingStep::Done,
    ];
    for step in expected {
        assert_eq!(vcx.update(|_, cx| view.read(cx).step()), step);
        click(&mut vcx, "onboarding-next");
    }
    assert_eq!(*events.borrow(), vec![OnboardingEvent::Finished]);
    assert!(!vcx.update(|_, cx| should_show_onboarding(cx)));
}

#[gpui_kit::test]
fn onboarding_selects_detected_drive(cx: &mut TestAppContext) {
    setup(cx);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                let mut v = OnboardingView::with_heroic(false, window, cx);
                v.set_drives(vec![
                    crate::onboarding::DriveChoice {
                        label: "/ · System".into(),
                        path: "/home/test/Games/Irori".into(),
                        free: Some(100 * 1024 * 1024 * 1024),
                        total: Some(500 * 1024 * 1024 * 1024),
                        is_default: true,
                    },
                    crate::onboarding::DriveChoice {
                        label: "/mnt/Games".into(),
                        path: "/mnt/Games/Games/Irori".into(),
                        free: Some(400 * 1024 * 1024 * 1024),
                        total: Some(1000 * 1024 * 1024 * 1024),
                        is_default: false,
                    },
                ]);
                v
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    click(&mut vcx, "onboarding-next");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step()),
        OnboardingStep::InstallFolder
    );
    click(&mut vcx, "onboarding-drive-1");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).install_path.clone()),
        "/mnt/Games/Games/Irori"
    );
}

#[gpui_kit::test]
fn onboarding_step2_shows_all_stores_rom_shortcut_and_steam_local_as_logged_out(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;

    // Steam local sentinel: account_id = "local", display_name = "", no signed-in account.
    let steam_local_sentinel: DynStore = Arc::new(TestStore {
        runner: Runner::Steam,
        accounts: Vec::new(),
        user: Some(UserInfo {
            account_id: "local".into(),
            display_name: String::new(),
        }),
    });
    setup_with(cx, move || {
        vec![
            steam_local_sentinel,
            TestStore::signed_out(Runner::Gog),
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_out(Runner::Itch),
            TestStore::signed_out(Runner::Xbox),
        ]
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(false, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Onboarding opens directly on Sources (Step 1).
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step()),
        OnboardingStep::Sources
    );

    // Item 1: Steam local sentinel must NOT appear as "Signed in"; Log in stays visible.
    assert!(
        vcx.debug_bounds("login-steam").is_some(),
        "Steam local sentinel must keep the Log in button in Step 2"
    );
    assert!(
        vcx.debug_bounds("onboarding-steam-signed-in").is_none(),
        "Steam local sentinel must not display the Signed in tag"
    );

    // Item 2: Both enabled and opt-in stores appear directly without a collapsed "More stores" toggle.
    assert!(
        vcx.debug_bounds("onboarding-more-stores").is_none(),
        "More stores toggle should be removed"
    );
    assert!(
        vcx.debug_bounds("login-gog").is_some(),
        "GOG should appear directly in Step 2"
    );
    assert!(
        vcx.debug_bounds("login-zoom").is_some(),
        "ZOOM Platform should appear directly in Step 2"
    );
    assert!(
        vcx.debug_bounds("login-itch").is_some(),
        "itch.io should appear enabled directly in Step 2"
    );
    assert!(
        vcx.debug_bounds("enable-login-xbox").is_some(),
        "opt-in Xbox should appear directly in Step 2"
    );

    // Item 5: Emulation / ROM setup shortcut renders even when no ROM folders are detected.
    assert_eq!(vcx.update(|_, cx| view.read(cx).rom_systems), 0);
    assert!(
        vcx.debug_bounds("onboarding-emulation-setup").is_some(),
        "ROM/emulation setup shortcut should render even with zero auto-detected ROMs"
    );
    click(&mut vcx, "onboarding-emulation-setup");
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "clicking emulation shortcut should open the emulation setup dialog"
    );
    vcx.update(|window, cx| window.close_dialog(cx));
    vcx.run_until_parked();

    // Advance to Done (Step 4) without finishing (avoid writing onboarding-done marker)
    // and verify Steam local sentinel is not counted as signed in.
    click(&mut vcx, "onboarding-next");
    click(&mut vcx, "onboarding-next");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step()),
        OnboardingStep::Done
    );
    assert!(
        vcx.update(|_, cx| crate::onboarding::signed_in_store_names(&view.read(cx).stores))
            .is_empty(),
        "Steam local sentinel must not appear as signed in on Step 4"
    );
}

#[gpui_kit::test]
fn onboarding_keeps_footer_visible_and_scrolls_body_in_compact_windows(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, point};

    setup(cx);
    for (label, width, height) in [("compact-wide", 1024., 500.), ("window-min", 800., 540.)] {
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _view) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| OnboardingView::with_heroic(false, window, cx))
            })
            .expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let draw = |vcx: &mut VisualTestContext| {
            vcx.update(|window, cx| {
                window.set_rem_size(px(18.));
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();
        };
        draw(&mut vcx);

        let next = vcx
            .debug_bounds("onboarding-next")
            .unwrap_or_else(|| panic!("{label}: onboarding-next rendered"));
        let skip = vcx
            .debug_bounds("onboarding-skip")
            .unwrap_or_else(|| panic!("{label}: onboarding-skip rendered"));
        let body = vcx
            .debug_bounds("onboarding-body")
            .unwrap_or_else(|| panic!("{label}: onboarding-body rendered"));
        let title_bar_h = 2.55 * 18.;
        let content_h = height - title_bar_h;
        assert!(
            f32::from(next.bottom()) <= content_h + 0.5,
            "{label}: onboarding-next clipped below content area ({next:?}, content_h {content_h})"
        );
        assert!(
            f32::from(skip.bottom()) <= content_h + 0.5,
            "{label}: onboarding-skip clipped below content area ({skip:?}, content_h {content_h})"
        );
        assert!(
            body.bottom() <= next.top(),
            "{label}: onboarding-body must stay above footer ({body:?} vs {next:?})"
        );

        // Step 1 (Sources) overflows compact windows and must scroll
        // cleanly down to Emulation & ROMs and Locate launcher.
        for _ in 0..12 {
            vcx.simulate_event(ScrollWheelEvent {
                position: body.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-160.))),
                ..Default::default()
            });
            draw(&mut vcx);
        }
        let emu_after = vcx
            .debug_bounds("onboarding-emulation-setup")
            .unwrap_or_else(|| panic!("{label}: step 1 emulation button rendered"));
        let locate_after = vcx
            .debug_bounds("onboarding-locate-launcher")
            .unwrap_or_else(|| panic!("{label}: step 1 locate launcher button rendered"));
        assert!(
            f32::from(emu_after.bottom()) <= f32::from(body.bottom()) + 2.,
            "{label}: scrolling must bring emulation setup fully inside body ({emu_after:?} vs {body:?})"
        );
        assert!(
            f32::from(locate_after.bottom()) <= f32::from(body.bottom()) + 2.,
            "{label}: scrolling must bring locate launcher fully inside body ({locate_after:?} vs {body:?})"
        );
    }

    // Large desktop default (1600x1000, ~960px visible after 20px Linux CSD margins)
    // with Heroic detected: Step 1 (Sources) must fit Emulation & ROMs and Locate
    // launcher without clipping or needing to scroll.
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1560.), px(960.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(true, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let draw = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            window.set_rem_size(px(18.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
    };
    draw(&mut vcx);
    let body = vcx
        .debug_bounds("onboarding-body")
        .expect("1600x1000: onboarding-body rendered");
    let emu = vcx
        .debug_bounds("onboarding-emulation-setup")
        .expect("1600x1000: onboarding-emulation-setup rendered");
    let locate = vcx
        .debug_bounds("onboarding-locate-launcher")
        .expect("1600x1000: onboarding-locate-launcher rendered");
    let next = vcx
        .debug_bounds("onboarding-next")
        .expect("1600x1000: onboarding-next rendered");
    assert!(
        f32::from(emu.bottom()) <= f32::from(body.bottom()) + 1.,
        "1600x1000 with Heroic: Emulation & ROMs must not clip below onboarding-body ({emu:?} vs {body:?})"
    );
    assert!(
        f32::from(locate.bottom()) <= f32::from(body.bottom()) + 1.,
        "1600x1000 with Heroic: Locate launcher must not clip below onboarding-body ({locate:?} vs {body:?})"
    );
    assert!(
        f32::from(next.bottom()) <= 960. - 2.55 * 18. + 0.5,
        "1600x1000 with Heroic: footer must stay inside content area ({next:?})"
    );
}

#[gpui_kit::test]
fn getting_started_clicking_default_grid_or_comfortable_marks_look_done(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(900.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::onboarding::hub::GettingStarted::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Start from default UiPrefs (Grid + Comfortable) and unconfirmed HubState.
    vcx.update(|window, cx| {
        crate::onboarding::hub::reset_hub_state_for_tests(cx);
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(!vcx.read(|cx| crate::onboarding::hub::hub_state_for_tests(cx).look));
    assert!(
        vcx.debug_bounds("hub-look-done").is_some(),
        "Keep defaults button should be visible before confirming look"
    );

    // Clicking Keep defaults marks state.look = true and hides the button.
    click(&mut vcx, "hub-look-done");
    assert!(
        vcx.read(|cx| crate::onboarding::hub::hub_state_for_tests(cx).look),
        "clicking Keep defaults must mark state.look = true"
    );
    assert!(
        vcx.debug_bounds("hub-look-done").is_none(),
        "Keep defaults button hides once look is confirmed"
    );

    // Reset HubState and verify clicking Library view also marks state.look = true.
    vcx.update(|window, cx| {
        crate::onboarding::hub::reset_hub_state_for_tests(cx);
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(!vcx.read(|cx| crate::onboarding::hub::hub_state_for_tests(cx).look));
    click(&mut vcx, "hub-open-view");
    assert!(
        vcx.read(|cx| crate::onboarding::hub::hub_state_for_tests(cx).look),
        "opening Library view from Getting started must mark state.look = true"
    );
}

#[gpui_kit::test]
fn getting_started_dialog_scrolls_all_sections_and_expands_at_smaller_interface_size(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{Context, IntoElement, Render, Styled as _, Window, div};

    struct EmptyHost;
    impl Render for EmptyHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(760.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _host) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| EmptyHost)).expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let draw = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
    };

    let ui_100 = irori_core::settings::UiPrefs {
        font_size: 16.0,
        ..Default::default()
    };
    vcx.update(|window, cx| {
        cx.set_reduce_motion(true);
        irori_ui::theme::apply(&ui_100, None, cx);
        crate::onboarding::hub::reset_hub_state_for_tests(cx);
        crate::open_getting_started(window, cx);
    });
    draw(&mut vcx);

    assert!(
        vcx.debug_bounds("hub-steps-viewport").is_some(),
        "steps viewport must render"
    );
    let tour_100 = vcx
        .debug_bounds("hub-tour")
        .expect("Guided tour footer button must render");
    let close_100 = vcx
        .debug_bounds("hub-close")
        .expect("Done button must render");
    let dialog_100 = vcx
        .debug_bounds("dialog-0")
        .expect("Getting started dialog must render");
    assert!(
        close_100.bottom() <= dialog_100.bottom() && tour_100.bottom() <= dialog_100.bottom(),
        "footer buttons must stay inside dialog bounds: tour={tour_100:?}, close={close_100:?}, dialog={dialog_100:?}"
    );
    assert!(
        dialog_100.bottom() <= px(760.),
        "Getting started dialog must stay inside window height: dialog={dialog_100:?}"
    );

    // All 3 flat sections are visible immediately without expanding/collapsing.
    let viewport_100 = vcx
        .debug_bounds("hub-steps-viewport")
        .expect("steps viewport must render");
    let play_100 = vcx
        .debug_bounds("hub-play")
        .expect("While you play section must render");
    assert!(
        vcx.debug_bounds("hub-play-done").is_some(),
        "While you play confirmation must be visible immediately"
    );
    assert!(
        play_100.bottom() <= viewport_100.bottom() + px(1.),
        "flat 3-step Getting started must fit inside viewport: play={play_100:?}, viewport={viewport_100:?}"
    );

    // Reduce interface size to 88% (14 px base) and reopen the dialog:
    // the dialog remains cleanly inside the window with all 3 rows reachable.
    let mut ui_88 = ui_100.clone();
    ui_88.font_size = 14.0;
    vcx.update(|window, cx| {
        window.close_dialog(cx);
        irori_ui::theme::apply(&ui_88, None, cx);
        crate::open_getting_started(window, cx);
    });
    draw(&mut vcx);

    let dialog_88 = vcx
        .debug_bounds("dialog-0")
        .expect("Getting started dialog must render at 88%");
    assert!(
        dialog_88.bottom() <= px(760.),
        "dialog at 88% must stay inside window height: dialog={dialog_88:?}"
    );
    let viewport_88 = vcx
        .debug_bounds("hub-steps-viewport")
        .expect("steps viewport must render at 88%");
    let play_88 = vcx
        .debug_bounds("hub-play")
        .expect("While you play section must render at 88%");
    assert!(
        play_88.bottom() <= viewport_88.bottom() + px(1.),
        "While you play must remain inside viewport at 88%: play={play_88:?}, viewport={viewport_88:?}"
    );
}

fn queued(runner: Runner, app: &str, state: DownloadState) -> DownloadItem {
    DownloadItem {
        id: GameId::new(runner, app),
        title: format!("Game {app}"),
        kind: DownloadKind::Install(InstallRequest::default()),
        state,
        added_at: 0,
        started_at: None,
        finished_at: None,
        download_size: 1 << 30,
        error: None,
        progress: None,
    }
}

#[gpui_kit::test]
fn downloads_page_centers_empty_state_and_lists_game_updates(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| DownloadsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    let game = GameId::new(Runner::Gog, "a");
    assert!(vcx.debug_bounds("update-gog:a").is_none());

    // The idle empty state must be vertically centered in the 800 px viewport,
    // not collapsed at the top of a scroll container.
    let empty = vcx
        .debug_bounds("downloads-empty")
        .expect("idle empty state is rendered");
    assert!(
        empty.center().y > px(300.) && empty.center().y < px(600.),
        "empty state center {:?} should be vertically centered in 800 px window",
        empty.center()
    );

    // Drawn in the same step: the backend's own events replace the model's
    // updates with its real, empty set as soon as the test yields.
    vcx.update(|window, cx| {
        let library = models(cx).library.clone();
        library.update(cx, |l, _| l.updates = Arc::new([game].into()));
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(vcx.debug_bounds("update-gog:a").is_some());
    assert!(vcx.debug_bounds("downloads-empty").is_none());

    // Clear game updates and surface an Irori self-update: the top banner renders
    // cleanly without showing the empty state, then returns to empty when cleared.
    vcx.update(|window, cx| {
        let library = models(cx).library.clone();
        library.update(cx, |l, _| l.updates = Arc::new(Default::default()));
        let app_update = models(cx).app_update.clone();
        app_update.update(cx, |u, _| {
            u.status.kind = irori_services::InstallKind::Manual;
            u.status.available = Some(irori_services::Release {
                version: "9.9.9".into(),
                url: "https://github.com/irori-app/irori/releases/tag/v9.9.9".into(),
            });
            u.status.install = irori_services::SelfInstall::Ready {
                version: "9.9.9".into(),
            };
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(vcx.debug_bounds("irori-self-update-banner").is_some());
    assert!(vcx.debug_bounds("downloads-empty").is_none());

    vcx.update(|window, cx| {
        let app_update = models(cx).app_update.clone();
        app_update.update(cx, |u, _| {
            u.status.available = None;
            u.status.install = irori_services::SelfInstall::Idle;
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(vcx.debug_bounds("irori-self-update-banner").is_none());
    assert!(vcx.debug_bounds("downloads-empty").is_some());
}

#[gpui_kit::test]
fn downloads_show_items_of_every_store_in_queue_order(cx: &mut TestAppContext) {
    setup(cx);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| DownloadsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("queue-zoom:b").is_none());

    vcx.update(|_, cx| {
        let downloads = models(cx).downloads.clone();
        downloads.update(cx, |d, cx| {
            d.queue = DownloadQueueSnapshot {
                active: vec![
                    queued(Runner::Gog, "a", DownloadState::Running),
                    queued(Runner::Zoom, "b", DownloadState::Queued),
                    queued(Runner::Sideload, "c", DownloadState::Queued),
                ],
                finished: vec![queued(Runner::Nile, "d", DownloadState::Failed)],
                paused: false,
                ..Default::default()
            };
            cx.notify();
        });
    });
    vcx.run_until_parked();

    let current = vcx.update(|_, cx| {
        view.read(cx)
            .queue_for_tests()
            .current
            .as_ref()
            .map(|c| c.item.id.clone())
    });
    assert_eq!(current, Some(GameId::new(Runner::Gog, "a")));
    // ZOOM and manually added items render (Heroic hid them), in queue order.
    let zoom = vcx.debug_bounds("queue-zoom:b").expect("ZOOM row rendered");
    let other = vcx
        .debug_bounds("queue-sideload:c")
        .expect("sideload row rendered");
    assert!(zoom.top() < other.top());
    // The running item is the hero, not a queue row.
    assert!(vcx.debug_bounds("queue-gog:a").is_none());
}

#[gpui_kit::test]
fn downloads_header_wraps_cleanly_in_narrow_window(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(800.), px(700.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| DownloadsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let update_game = GameId::new(Runner::Gog, "upd");
    vcx.update(|window, cx| {
        let downloads = models(cx).downloads.clone();
        downloads.update(cx, |d, cx| {
            d.queue = DownloadQueueSnapshot {
                active: vec![
                    queued(Runner::Gog, "a", DownloadState::Running),
                    queued(Runner::Zoom, "b", DownloadState::Queued),
                ],
                paused: false,
                ..Default::default()
            };
            cx.notify();
        });
        let library = models(cx).library.clone();
        library.update(cx, |l, cx| {
            l.updates = Arc::new([update_game].into());
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    let title = vcx
        .debug_bounds("downloads-title")
        .expect("header title renders");
    let actions = vcx
        .debug_bounds("downloads-header-actions")
        .expect("header actions render");
    let settings = vcx
        .debug_bounds("downloads-settings")
        .expect("settings button renders");

    assert!(
        title.size.width >= px(100.),
        "title should not collapse on an 800 px window: {title:?}"
    );
    assert!(
        actions.right() <= px(800.),
        "header actions must stay within 800 px window: {actions:?}"
    );
    assert!(
        settings.right() <= px(800.),
        "settings gear must stay within 800 px window: {settings:?}"
    );

    click(&mut vcx, "downloads-settings");
    let route = vcx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone());
    assert_eq!(route, irori_ui::Route::Settings("downloads".into()));
}

#[gpui_kit::test]
fn downloads_history_only_shows_idle_banner_and_opens_game_page(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| DownloadsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    vcx.update(|window, cx| {
        let downloads = models(cx).downloads.clone();
        downloads.update(cx, |d, cx| {
            d.queue = DownloadQueueSnapshot {
                active: Vec::new(),
                finished: vec![queued(Runner::Gog, "dawn", DownloadState::Done)],
                paused: false,
                ..Default::default()
            };
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });

    assert!(vcx.debug_bounds("downloads-empty").is_none());
    assert!(
        vcx.debug_bounds("downloads-idle-banner").is_some(),
        "compact idle banner should stay visible above finished history"
    );

    click(&mut vcx, "history-open-gog:dawn-0");
    let route = vcx.read(|cx| irori_ui::nav::navigator(cx).read(cx).current().clone());
    assert_eq!(
        route,
        irori_ui::Route::Game(GameId::new(Runner::Gog, "dawn"))
    );
}

#[gpui_kit::test]
fn downloads_empty_renders_multiple_disk_pills(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| DownloadsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.set_install_disks_for_tests(vec![
                irori_services::QueueDisk {
                    folder: std::path::PathBuf::from("/home/edward/Games/Heroic"),
                    label: Some("/ · Reletech P400 EVO 2TB".into()),
                    needed: 0,
                    free: Some(1_300_u64 << 30),
                    total: Some(1_900_u64 << 30),
                },
                irori_services::QueueDisk {
                    folder: std::path::PathBuf::from("/mnt/Asgard"),
                    label: Some("/mnt/Asgard".into()),
                    needed: 0,
                    free: Some(177_u64 << 30),
                    total: Some(938_u64 << 30),
                },
            ]);
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });

    let first = vcx
        .debug_bounds("downloads-idle-disk-0")
        .expect("first disk pill rendered");
    let second = vcx
        .debug_bounds("downloads-idle-disk-1")
        .expect("second disk pill rendered");
    assert!(
        first.right() <= second.left() || first.bottom() <= second.top(),
        "disk pills should not overlap: first={first:?}, second={second:?}"
    );
}

#[gpui_kit::test]
fn downloads_bento_telemetry_is_side_by_side_wide_and_stacks_narrow(cx: &mut TestAppContext) {
    setup(cx);
    let sample_disks = || {
        vec![irori_services::QueueDisk {
            folder: std::path::PathBuf::from("/mnt/games"),
            label: Some("/mnt/games · NVMe Games".into()),
            needed: 143_u64 << 30,
            free: Some(412_u64 << 30),
            total: Some(930_u64 << 30),
        }]
    };
    let sample_web = || irori_services::WebDownloadSnapshot {
        active: vec![
            irori_services::WebDownload {
                id: "w1".into(),
                title: "First Archive".into(),
                state: irori_services::WebDownloadState::Running,
                bytes_total: 100 << 20,
                bytes_done: 45 << 20,
                download_speed: 50 << 20,
                ..Default::default()
            },
            irori_services::WebDownload {
                id: "w2".into(),
                title: "Second Archive".into(),
                state: irori_services::WebDownloadState::Running,
                bytes_total: 100 << 20,
                bytes_done: 20 << 20,
                download_speed: 33 << 20,
                ..Default::default()
            },
        ],
        finished: Vec::new(),
        paused: false,
        total_speed: 83 << 20,
    };

    cx.update(|cx| {
        let downloads = models(cx).downloads.clone();
        downloads.update(cx, |m, cx| {
            m.web = sample_web();
            cx.notify();
        });
    });

    // Wide window: Transfer rate (~60%) sits to the left of Storage (~40%).
    let wide_opts = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (wide_handle, wide_view) = cx.update(|cx| {
        gpui_kit::open_window(wide_opts, cx, |window, cx| {
            cx.new(|cx| DownloadsView::new(window, cx))
        })
        .expect("wide window opens")
    });
    let mut wide = VisualTestContext::from_window(wide_handle, cx);
    wide.run_until_parked();
    wide.update(|window, cx| {
        wide_view.update(cx, |v, cx| {
            v.set_disks_for_tests(sample_disks());
            v.record_web_speed_for_tests(60 << 20, 10 << 20);
            v.record_web_speed_for_tests(83 << 20, 45 << 20);
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    let summary = wide.read(|cx| wide_view.read(cx).summary_for_tests(cx));
    assert!(
        summary.contains("1 more downloading") && !summary.contains("waiting"),
        "concurrent downloads summary should not say waiting: {summary}"
    );
    let speed_wide = wide
        .debug_bounds("downloads-telemetry-speed")
        .expect("speed bento card rendered wide");
    let storage_wide = wide
        .debug_bounds("downloads-telemetry-storage")
        .expect("storage bento card rendered wide");
    assert!(
        speed_wide.right() <= storage_wide.left(),
        "wide Bento cards should sit side by side: speed={speed_wide:?}, storage={storage_wide:?}"
    );
    assert!(
        speed_wide.size.width > storage_wide.size.width,
        "Transfer rate card (~60%) should be wider than Storage card (~40%)"
    );

    // Narrow window: Bento stacks vertically.
    let narrow_opts = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(720.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (narrow_handle, narrow_view) = cx.update(|cx| {
        gpui_kit::open_window(narrow_opts, cx, |window, cx| {
            cx.new(|cx| DownloadsView::new(window, cx))
        })
        .expect("narrow window opens")
    });
    let mut narrow = VisualTestContext::from_window(narrow_handle, cx);
    narrow.run_until_parked();
    narrow.update(|window, cx| {
        narrow_view.update(cx, |v, cx| {
            v.set_disks_for_tests(sample_disks());
            v.record_web_speed_for_tests(83 << 20, 45 << 20);
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    let speed_narrow = narrow
        .debug_bounds("downloads-telemetry-speed")
        .expect("speed bento card rendered narrow");
    let storage_narrow = narrow
        .debug_bounds("downloads-telemetry-storage")
        .expect("storage bento card rendered narrow");
    assert!(
        speed_narrow.bottom() <= storage_narrow.top(),
        "narrow Bento cards should stack vertically: speed={speed_narrow:?}, storage={storage_narrow:?}"
    );
}

#[gpui_kit::test]
fn downloads_installing_row_exposes_visible_cancel_and_add_to_library_fallback(
    cx: &mut TestAppContext,
) {
    setup(cx);
    cx.update(|cx| {
        let downloads = models(cx).downloads.clone();
        downloads.update(cx, |m, cx| {
            m.web = irori_services::WebDownloadSnapshot {
                active: vec![irori_services::WebDownload {
                    id: "inst1".into(),
                    title: "Repack Setup".into(),
                    state: irori_services::WebDownloadState::Installing,
                    ..Default::default()
                }],
                finished: vec![irori_services::WebDownload {
                    id: "done1".into(),
                    title: "Custom Folder Game".into(),
                    state: irori_services::WebDownloadState::Done,
                    post_action: irori_services::PostAction::AddToLibrary,
                    ..Default::default()
                }],
                paused: false,
                total_speed: 0,
            };
            cx.notify();
        });
    });

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1100.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| DownloadsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });

    assert!(
        vcx.debug_bounds("web-cancel-install-inst1").is_some(),
        "visible Cancel button must be rendered directly on active Installing row"
    );
    assert!(
        vcx.debug_bounds("web-add-library-done1").is_some(),
        "completed download with AddToLibrary fallback must expose Add to library button"
    );
}

/// A store with fixed accounts and no games.
struct TestStore {
    runner: Runner,
    accounts: Vec<StoreAccount>,
    user: Option<UserInfo>,
}

impl TestStore {
    /// A store nobody is signed in to.
    fn signed_out(runner: Runner) -> DynStore {
        Arc::new(Self {
            runner,
            accounts: Vec::new(),
            user: None,
        })
    }

    /// A store with one signed-in account.
    fn signed_in(runner: Runner, name: &str) -> DynStore {
        Arc::new(Self {
            runner,
            accounts: vec![StoreAccount {
                slot: MAIN_ACCOUNT.into(),
                account_id: "1".into(),
                display_name: name.into(),
                signed_in: true,
                games: 8,
                ..Default::default()
            }],
            user: None,
        })
    }

    /// A local store detected on disk (such as Steam without a web account).
    fn local_found(runner: Runner) -> DynStore {
        Arc::new(Self {
            runner,
            accounts: Vec::new(),
            user: Some(UserInfo {
                account_id: "local".into(),
                display_name: "On disk".into(),
            }),
        })
    }

    /// A GOG with two accounts: one signed in, one logged out that still has
    /// a game installed with it.
    fn two_accounts() -> DynStore {
        Arc::new(Self {
            runner: Runner::Gog,
            accounts: vec![
                StoreAccount {
                    slot: MAIN_ACCOUNT.into(),
                    account_id: "1".into(),
                    display_name: "Alice".into(),
                    signed_in: true,
                    games: 12,
                    ..Default::default()
                },
                StoreAccount {
                    slot: "2".into(),
                    account_id: "2".into(),
                    display_name: "Bob".into(),
                    installed: 1,
                    ..Default::default()
                },
            ],
            user: None,
        })
    }
}

#[async_trait]
impl Store for TestStore {
    fn runner(&self) -> Runner {
        self.runner
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        self.user.clone().or_else(|| {
            self.accounts
                .iter()
                .find(|a| a.signed_in)
                .map(|a| UserInfo {
                    account_id: a.account_id.clone(),
                    display_name: a.display_name.clone(),
                })
        })
    }
    fn accounts(&self) -> Vec<StoreAccount> {
        self.accounts.clone()
    }
    fn can_add_account(&self) -> bool {
        !self.accounts.is_empty()
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("unused")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        Vec::new()
    }
    fn game(&self, _: &str) -> Option<Arc<GameInfo>> {
        None
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!("unused")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("unused")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("unused")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("unused")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("unused")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("unused")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("unused")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("unused")
    }
}

#[gpui_kit::test]
fn accounts_page_lists_every_account_of_a_store(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::two_accounts()]);
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    let alice = vcx
        .debug_bounds("account-gog-main")
        .expect("the signed-in account is listed");
    let bob = vcx
        .debug_bounds("account-gog-2")
        .expect("the logged-out account with an install is listed");
    assert!(alice.top() < bob.top(), "in the store's order");
    assert!(vcx.debug_bounds("add-account").is_some());
}

#[gpui_kit::test]
fn account_cards_are_all_as_tall_as_the_tallest(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Legendary),
            TestStore::two_accounts(),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
        ]
    });
    // Narrow enough for two rows in the available section.
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(900.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    // Card grids measure their width during paint and call `window.refresh()`.
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    let mut card = |id: &'static str| {
        vcx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is rendered"))
    };
    let gog = card("account-gog");
    let legendary = card("account-legendary");
    let nile = card("account-nile");
    let zoom = card("account-zoom");
    assert!(
        gog.bottom() < legendary.top(),
        "connected stores appear above available stores"
    );
    assert!(
        zoom.top() > legendary.bottom(),
        "available cards take two rows on narrow windows"
    );
    for other in [nile, zoom] {
        assert_eq!(other.size.height, legendary.size.height);
    }
}

#[gpui_kit::test]
fn accounts_page_separates_sections_and_features_steam_on_wide_window(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_in(Runner::Legendary, "EpicPlayer"),
            TestStore::two_accounts(),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_out(Runner::Itch),
            TestStore::signed_out(Runner::Xbox),
            TestStore::local_found(Runner::Steam),
        ]
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(2200.), px(1000.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    // Card grids measure their width during paint and call `window.refresh()`.
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    let mut card = |id: &'static str| {
        vcx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is rendered"))
    };
    let rail = card("stores-source-rail");
    let detail = card("stores-detail-canvas");
    let legendary = card("account-legendary");
    let gog = card("account-gog");
    let steam = card("account-steam");
    let nile = card("account-nile");
    let zoom = card("account-zoom");

    assert!(
        rail.right() < detail.left(),
        "Master-Detail places the source rail to the left of the detail canvas"
    );
    assert!(
        legendary.top() < gog.top() && gog.top() < steam.top(),
        "connected stores stack in display order inside the rail"
    );
    assert!(
        nile.top() > steam.bottom(),
        "available stores follow connected stores in the rail"
    );
    assert!(
        zoom.top() > nile.bottom(),
        "available stores stack cleanly in the rail"
    );
    let itch = card("account-itch");
    assert!(
        itch.top() > zoom.bottom(),
        "itch.io is enabled by default and appears in available stores"
    );
    assert!(
        vcx.debug_bounds("account-xbox").is_none(),
        "turned-off stores start collapsed inside the hidden footer drawer"
    );
    click(&mut vcx, "stores-hidden-toggle");
    assert!(
        vcx.debug_bounds("account-xbox").is_some(),
        "opening the hidden popover reveals turned-off stores"
    );
    assert!(
        vcx.debug_bounds("stores-undetected-importers-heading")
            .is_some(),
        "opening the hidden popover separates undetected importers under their own heading"
    );
    click(&mut vcx, "account-xbox");
    assert!(
        vcx.debug_bounds("store-detail-xbox").is_some(),
        "clicking a hidden store in the popover selects it in the detail canvas"
    );
    assert!(
        vcx.debug_bounds("accounts-summary").is_some(),
        "connected header shows consolidated store and game summary"
    );
    assert!(
        vcx.debug_bounds("accounts-sync-all").is_some(),
        "connected header exposes global Sync all action"
    );
}

#[gpui_kit::test]
fn accounts_page_caps_available_grid_columns_on_ultrawide(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Legendary),
            TestStore::signed_out(Runner::Gog),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
        ]
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(2400.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    let mut card = |id: &'static str| {
        vcx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is rendered"))
    };
    let rail = card("stores-source-rail");
    let detail = card("stores-detail-canvas");
    let legendary = card("account-legendary");
    let gog = card("account-gog");
    let nile = card("account-nile");
    let zoom = card("account-zoom");
    assert!(rail.right() < detail.left());
    assert!(legendary.top() < gog.top());
    assert!(gog.top() < nile.top());
    assert!(nile.top() < zoom.top());
    assert!(
        vcx.debug_bounds("accounts-summary").is_none(),
        "no connected summary pill when every store is signed out"
    );
    assert!(
        vcx.debug_bounds("accounts-sync-all").is_none(),
        "no Sync all button when no stores are connected"
    );
}

fn wait_for_settings_model(
    vcx: &mut VisualTestContext,
    msg: &str,
    pred: impl Fn(&irori_core::AppSettings) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !vcx.update(|_, cx| pred(&irori_ui::models(cx).settings.read(cx).app)) {
        assert!(std::time::Instant::now() < deadline, "{msg}");
        std::thread::sleep(std::time::Duration::from_millis(10));
        vcx.run_until_parked();
    }
}

#[gpui_kit::test]
fn connected_stores_rail_orders_by_priority_and_resets(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_in(Runner::Legendary, "EpicPlayer"),
            TestStore::signed_in(Runner::Gog, "GogPlayer"),
            TestStore::signed_in(Runner::Nile, "AmazonPlayer"),
        ]
    });
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.ui.reset_store_priority());
    });
    let reset_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !cx.read(|cx| {
        irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .store_priority
            .is_empty()
    }) {
        assert!(
            std::time::Instant::now() < reset_deadline,
            "resetting store_priority updates SettingsModel"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.run_until_parked();
    }
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1400.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let settle = |vcx: &mut VisualTestContext| {
        for _ in 0..3 {
            vcx.update(|window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();
        }
    };
    settle(&mut vcx);

    // Primary store star controls are removed from both detail canvas and rail.
    click(&mut vcx, "account-gog");
    assert!(vcx.debug_bounds("store-install-folder-gog").is_some());
    assert!(vcx.debug_bounds("primary-store-gog").is_none());
    assert!(vcx.debug_bounds("rail-primary-star-gog").is_none());

    // Default order matches Runner::ALL, with the reorder hint shown and Reset hidden.
    assert!(vcx.debug_bounds("stores-priority-hint").is_some());
    assert!(vcx.debug_bounds("stores-priority-reset").is_none());
    let epic = vcx.debug_bounds("account-legendary").expect("epic row");
    let gog = vcx.debug_bounds("account-gog").expect("gog row");
    let nile = vcx.debug_bounds("account-nile").expect("amazon row");
    assert!(epic.top() < gog.top());
    assert!(gog.top() < nile.top());

    // Dropping Amazon Games onto Epic Games promotes Amazon to the top and saves store_priority.
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.drop_connected_store(Runner::Nile, Runner::Legendary, cx);
        });
    });
    wait_for_settings_model(
        &mut vcx,
        "dropping a connected store saves ui.store_priority and updates SettingsModel",
        |app| app.ui.store_priority.first().copied() == Some(Runner::Nile),
    );
    settle(&mut vcx);

    let nile_after = vcx.debug_bounds("account-nile").expect("amazon row");
    let epic_after = vcx.debug_bounds("account-legendary").expect("epic row");
    let gog_after = vcx.debug_bounds("account-gog").expect("gog row");
    assert!(
        nile_after.top() < epic_after.top() && epic_after.top() < gog_after.top(),
        "connected stores rail renders in saved store_priority order"
    );
    assert!(vcx.debug_bounds("rail-primary-star-nile").is_none());
    assert!(vcx.debug_bounds("stores-priority-reset").is_some());

    // Clicking Reset restores default Runner::ALL order and clears custom priority.
    click(&mut vcx, "stores-priority-reset");
    wait_for_settings_model(
        &mut vcx,
        "clicking Reset clears ui.store_priority and updates SettingsModel",
        |app| app.ui.store_priority.is_empty(),
    );
    settle(&mut vcx);

    let epic_reset = vcx.debug_bounds("account-legendary").expect("epic row");
    let gog_reset = vcx.debug_bounds("account-gog").expect("gog row");
    let nile_reset = vcx.debug_bounds("account-nile").expect("amazon row");
    assert!(epic_reset.top() < gog_reset.top());
    assert!(gog_reset.top() < nile_reset.top());
    assert!(vcx.debug_bounds("stores-priority-reset").is_none());
}

#[gpui_kit::test]
fn accounts_opt_in_stores_show_turn_off_and_xbox_shows_region(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_in(Runner::Xbox, "Edward"),
        ]
    });
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| s.xbox = true);
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "account-zoom");
    assert!(vcx.debug_bounds("turn-off-zoom").is_some());

    click(&mut vcx, "account-xbox");
    assert!(vcx.debug_bounds("turn-off-xbox").is_some());
    assert_eq!(
        vcx.debug_bounds("accounts-xbox-market").is_some(),
        cfg!(target_os = "linux")
    );

    // Toggle Xbox (not Zoom) so parallel Accounts tests that expect Zoom
    // enabled under the shared test settings directory cannot race.
    click(&mut vcx, "turn-off-xbox");
    // Wait for SettingsService + EventBus propagation into SettingsModel,
    // then redraw so debug_bounds reflects the post-update AccountsView.
    wait_for_settings_model(
        &mut vcx,
        "clicking Turn off disables the opt-in store",
        |app| !app.xbox,
    );
    for _ in 0..3 {
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
    }
    assert!(
        !vcx.update(|_, cx| irori_ui::backend(cx).settings.app().xbox),
        "clicking Turn off disables the opt-in store"
    );
    assert!(vcx.debug_bounds("turn-off-xbox").is_none());
    assert!(vcx.debug_bounds("accounts-xbox-market").is_none());
}

/// Steam without an account offers to read its library from the Steam
/// client; once games were read, the card counts them and offers to remove
/// them.
#[gpui_kit::test]
fn steam_card_reads_the_library_from_the_client(cx: &mut TestAppContext) {
    use irori_core::{AppSettings, EventBus};

    let dir = tempfile::tempdir().expect("temp dir").keep();
    let steam = dir.join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).expect("mkdir");
    let data = steam.join("irori");
    std::fs::create_dir_all(data.join("cache")).expect("mkdir");
    let app = Arc::new(AppSettings::default());
    let dead = "http://127.0.0.1:9".to_string();
    let store = irori_steam::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        steam,
        &data,
        irori_steam_api::Endpoints {
            api: dead.clone(),
            store: dead.clone(),
            login: dead.clone(),
            assets: dead,
        },
    );
    let registered: DynStore = store.clone();
    setup_with(cx, move || vec![registered]);
    cx.update(|cx| {
        crate::install_steam_library_store(crate::test_ports::steam_port(store.clone()), cx)
    });
    // The store finds Steam in `init`, on the backend's own runtime, which a
    // busy runner may not have reached yet.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !store.client_library_state().steam_found && std::time::Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(cx.update(|cx| crate::suggest_steam_client_library(cx)));
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("steam-library-read").is_some());
    assert!(vcx.debug_bounds("steam-library-forget").is_none());
    assert!(vcx.debug_bounds("steam-library-off").is_none());
    // Steam keeps no collections here, so the card says Irori can't see
    // the games hidden in Steam.
    assert!(vcx.debug_bounds("steam-hidden-note").is_some());
    let note = vcx.update(|_, cx| {
        crate::accounts::store_cards(cx)
            .into_iter()
            .find(|c| c.runner == Runner::Steam)
            .and_then(|c| c.steam_hidden)
    });
    assert_eq!(
        note,
        Some(irori_ui::i18n::t("manage.steam_hidden.unknown_local"))
    );
}

#[gpui_kit::test]
fn steam_sync_playtime_button_imports_local_playtime(cx: &mut TestAppContext) {
    use irori_core::{AppSettings, EventBus, GameId};

    let dir = tempfile::tempdir().expect("temp dir").keep();
    let steam = dir.join("Steam");
    let steamapps = steam.join("steamapps");
    let userdata_cfg = steam.join("userdata").join("12345").join("config");
    std::fs::create_dir_all(&steamapps).expect("mkdir steamapps");
    std::fs::create_dir_all(&userdata_cfg).expect("mkdir userdata");
    std::fs::write(
        steamapps.join("appmanifest_620.acf"),
        r#""AppState"
{
    "appid" "620"
    "name" "Portal 2"
    "installdir" "Portal 2"
    "StateFlags" "4"
}"#,
    )
    .expect("write manifest");
    std::fs::write(
        userdata_cfg.join("localconfig.vdf"),
        r#""UserLocalConfigStore"
{
    "Software"
    {
        "Valve"
        {
            "Steam"
            {
                "apps"
                {
                    "620"
                    {
                        "Playtime" "145"
                        "LastPlayed" "1700000000"
                    }
                }
            }
        }
    }
}"#,
    )
    .expect("write localconfig");
    let data = steam.join("irori");
    std::fs::create_dir_all(data.join("cache")).expect("mkdir cache");
    let app = Arc::new(AppSettings::default());
    let dead = "http://127.0.0.1:9".to_string();
    let store = irori_steam::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        steam,
        &data,
        irori_steam_api::Endpoints {
            api: dead.clone(),
            store: dead.clone(),
            login: dead.clone(),
            assets: dead,
        },
    );
    let registered: DynStore = store.clone();
    setup_with(cx, move || vec![registered]);
    cx.update(|cx| {
        crate::install_steam_library_store(crate::test_ports::steam_port(store.clone()), cx)
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !store.client_library_state().steam_found && std::time::Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let btn = vcx
        .debug_bounds("steam-sync-playtime")
        .expect("Steam detail renders Sync playtime button");
    vcx.simulate_click(btn.center(), Default::default());

    let key = GameId::new(Runner::Steam, "620").key();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        vcx.run_until_parked();
        let mins = vcx.update(|_, cx| {
            irori_ui::backend(cx)
                .userdata
                .snapshot()
                .playtime
                .get(&key)
                .map_or(0, |r| r.total_minutes)
        });
        if mins == 145 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "clicking Sync playtime must import local Steam playtime (got {mins} min)"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn ea_card_recognizes_versioned_install_layout(cx: &mut TestAppContext) {
    use irori_core::{AppSettings, EventBus, WineInstallation};
    use irori_launchers::{LauncherKind, LaunchersStore};

    setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let drive = dir.join("EA app/drive_c");
    let ea_root = drive.join("Program Files/Electronic Arts/EA Desktop");
    std::fs::create_dir_all(ea_root.join("EA Desktop?")).expect("mkdir");
    let program = ea_root.join("13.841.1.6356/EA Desktop/EADesktop.exe");
    std::fs::create_dir_all(program.parent().expect("parent")).expect("mkdir");
    std::fs::write(&program, b"MZ").expect("write");

    let manifest = drive.join(
        "Program Files/EA Games/Need for Speed(TM) Most Wanted/__Installer/installerdata.xml",
    );
    std::fs::create_dir_all(manifest.parent().expect("parent")).expect("mkdir");
    std::fs::write(
        &manifest,
        r#"<?xml version="1.0" encoding="UTF-8"?><DiPManifest><contentIDs><contentID>71628</contentID></contentIDs><gameTitles><gameTitle locale="en_US">Need for Speed(TM) Most Wanted</gameTitle></gameTitles></DiPManifest>"#,
    )
    .expect("write manifest");

    let app = Arc::new(AppSettings {
        third_party_launchers: true,
        ..Default::default()
    });
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    );
    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        ..Default::default()
    };
    let adopted = store.clone();
    let prefix = dir.join("EA app");
    let b = cx.update(|cx| irori_ui::backend(cx));
    b.settings.update_app(|s| s.third_party_launchers = true);
    futures::executor::block_on(
        b.spawn(async move { adopted.adopt(LauncherKind::EaApp, prefix, Some(wine)).await }),
    )
    .expect("task runs")
    .expect("adopts versioned EA app");

    cx.update(|cx| crate::install_launchers_store(crate::test_ports::launchers_port(store), cx));
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| crate::launchers::LaunchersSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("launcher-ea-close").is_some(),
        "versioned EA app should render installed actions instead of Setup"
    );
    assert!(
        vcx.debug_bounds("launcher-ea-more").is_some(),
        "versioned EA app should render overflow menu"
    );
    assert!(
        vcx.debug_bounds("launcher-ea-set-up").is_none(),
        "versioned EA app must not fall back to Setup button"
    );
}

/// The Rockstar card of a prefix adopted with a game and a signed-in
/// account offers Close and Remove from Irori; removing brings Set up back
/// and leaves the prefix on disk.
#[cfg(not(windows))]
#[gpui_kit::test]
fn rockstar_card_after_adopting_a_prefix(cx: &mut TestAppContext) {
    use irori_core::{AppSettings, EventBus, WineInstallation};
    use irori_launchers::{LauncherKind, LaunchersStore};

    setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let drive = dir.join("Rockstar/drive_c");
    let program = drive.join(LauncherKind::Rockstar.exe_path());
    std::fs::create_dir_all(program.parent().expect("parent")).expect("mkdir");
    std::fs::write(&program, b"MZ").expect("write");
    let log = drive.join("users/me/Documents/Rockstar Games/Launcher/launcher.log");
    std::fs::create_dir_all(log.parent().expect("parent")).expect("mkdir");
    std::fs::write(
        &log,
        "[t] [DISPLAY] [Main ] [launcher] Presence Event - Signed In\n",
    )
    .expect("write");

    let app = Arc::new(AppSettings {
        third_party_launchers: true,
        ..Default::default()
    });
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    );
    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        ..Default::default()
    };
    let adopted = store.clone();
    let prefix = dir.join("Rockstar");
    let b = cx.update(|cx| irori_ui::backend(cx));
    b.settings.update_app(|s| s.third_party_launchers = true);
    futures::executor::block_on(b.spawn(async move {
        adopted
            .adopt(LauncherKind::Rockstar, prefix, Some(wine))
            .await
    }))
    .expect("task runs")
    .expect("adopts the prefix");

    cx.update(|cx| crate::install_launchers_store(crate::test_ports::launchers_port(store), cx));
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| crate::launchers::LaunchersSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("launcher-rockstar-signed-in").is_some());
    assert!(vcx.debug_bounds("launcher-rockstar-close").is_some());
    assert!(vcx.debug_bounds("launcher-rockstar-set-up").is_none());
    assert!(
        vcx.debug_bounds("launcher-ea-installed-only").is_some(),
        "the EA app's card says why owned games it hasn't installed aren't listed"
    );
    assert!(
        vcx.debug_bounds("launcher-battlenet-installed-only")
            .is_some(),
        "Battle.net's card says only installed games are listed"
    );
    assert!(
        vcx.debug_bounds("launcher-rockstar-installed-only")
            .is_some(),
        "Rockstar's card says only installed games are listed"
    );
    assert!(
        vcx.debug_bounds("launcher-ubisoft-installed-only")
            .is_none(),
        "Ubisoft Connect lists owned games from its local cache too"
    );
    vcx.simulate_resize(size(px(1400.), px(900.)));
    vcx.run_until_parked();
    if cfg!(target_os = "linux") {
        assert!(
            vcx.debug_bounds("launcher-xbox-card").is_none(),
            "Linux hosts Xbox Live inside the unified Xbox store card instead of a Windows-only launcher card"
        );
    } else {
        assert!(
            vcx.debug_bounds("launcher-xbox-windows-only").is_some(),
            "the Xbox app's card says it is Windows-only"
        );
        let card = vcx
            .debug_bounds("launcher-xbox-card")
            .expect("the Xbox card");
        let note = vcx
            .debug_bounds("launcher-xbox-windows-only")
            .expect("the note");
        assert!(
            note.left() >= card.left() && note.right() <= card.right(),
            "{note:?} stays within {card:?}"
        );
        assert!(
            note.size.width >= card.size.width * 0.8,
            "{note:?} fills {card:?}"
        );
        if std::env::var_os(irori_launchers::XBOX_CLIENT_ID_VAR).is_none() {
            let sign_in = vcx
                .debug_bounds("launcher-xbox-sign-in")
                .expect("the Xbox account's sign-in");
            assert!(sign_in.right() <= card.right());
        }
    }

    click(&mut vcx, "launcher-rockstar-remove");
    for _ in 0..50 {
        if vcx.debug_bounds("launcher-rockstar-set-up").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        vcx.run_until_parked();
    }
    assert!(vcx.debug_bounds("launcher-rockstar-set-up").is_some());
    assert!(vcx.debug_bounds("launcher-rockstar-close").is_none());
    assert!(program.is_file(), "the prefix stays on disk");
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn launcher_detail_shows_editable_prefix_with_browse_and_reset(cx: &mut TestAppContext) {
    use irori_core::{AppSettings, EventBus};
    use irori_launchers::LaunchersStore;

    setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let install_root = dir.join("Library");
    let expected_default = install_root.join("Prefixes").join("Battle.net");
    let app = Arc::new(AppSettings {
        third_party_launchers: true,
        default_install_path: install_root.display().to_string(),
        default_wine_prefix_dir: String::new(),
        ..Default::default()
    });
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    );
    cx.update(|cx| crate::install_launchers_store(crate::test_ports::launchers_port(store), cx));
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                let mut section = crate::launchers::LaunchersSection::new(window, cx);
                section.set_focused(
                    Some(crate::launchers::LauncherFocus::Launcher(
                        irori_ui::store_ports::launchers::LauncherKind::BattleNet,
                    )),
                    cx,
                );
                section
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1400.), px(900.)));
    vcx.run_until_parked();

    // Pre-filled with default prefix (via wine_prefixes_root), 1-click Setup visible, Reset hidden.
    assert!(vcx.debug_bounds("launcher-battlenet-set-up").is_some());
    assert!(
        vcx.debug_bounds("launcher-battlenet-prefix-input")
            .is_some()
    );
    assert!(
        vcx.debug_bounds("launcher-battlenet-prefix-browse")
            .is_some()
    );
    assert!(
        vcx.debug_bounds("launcher-battlenet-prefix-reset")
            .is_none(),
        "Reset stays hidden while the prefix matches the default"
    );
    let initial_value = vcx.update(|_, cx| {
        view.read(cx)
            .prefix_input(irori_ui::store_ports::launchers::LauncherKind::BattleNet)
            .expect("prefix input")
            .read(cx)
            .value()
            .to_string()
    });
    assert_eq!(initial_value, expected_default.display().to_string());

    // Edit prefix to a custom location -> Reset appears and stays inside card on narrow too.
    let custom_prefix = dir.join("custom-prefixes/BattleNet");
    vcx.update(|window, cx| {
        let input = view
            .read(cx)
            .prefix_input(irori_ui::store_ports::launchers::LauncherKind::BattleNet)
            .expect("prefix input")
            .clone();
        input.update(cx, |state, cx| {
            state.set_value(custom_prefix.display().to_string(), window, cx);
        });
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("launcher-battlenet-prefix-reset")
            .is_some(),
        "Reset appears once the user edits the prefix away from default"
    );

    // Narrow viewport check (960x600): controls stay within card bounds.
    vcx.simulate_resize(size(px(960.), px(600.)));
    vcx.run_until_parked();
    let card_bounds = vcx
        .debug_bounds("launcher-prefix-card")
        .expect("prefix card");
    let browse_bounds = vcx
        .debug_bounds("launcher-battlenet-prefix-browse")
        .expect("browse button");
    let reset_bounds = vcx
        .debug_bounds("launcher-battlenet-prefix-reset")
        .expect("reset button");
    assert!(browse_bounds.right() <= card_bounds.right());
    assert!(reset_bounds.right() <= card_bounds.right());

    // 1-click Reset restores the default prefix and hides Reset again.
    click(&mut vcx, "launcher-battlenet-prefix-reset");
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("launcher-battlenet-prefix-reset")
            .is_none(),
        "Reset disappears after restoring the default prefix"
    );
    let restored_value = vcx.update(|_, cx| {
        view.read(cx)
            .prefix_input(irori_ui::store_ports::launchers::LauncherKind::BattleNet)
            .expect("prefix input")
            .read(cx)
            .value()
            .to_string()
    });
    assert_eq!(restored_value, expected_default.display().to_string());
}

#[gpui_kit::test]
fn steam_friends_window_lists_friends_and_offers_only_real_joins(cx: &mut TestAppContext) {
    use irori_core::{AppSettings, EventBus};
    use irori_steam::SteamStore;
    use irori_ui::store_ports::steam::{FriendLink, FriendState, Friends, SteamFriend};

    setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let app = Arc::new(AppSettings::default());
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("Steam"),
        &dir.join("data"),
        irori_steam_api::Endpoints {
            api: "http://127.0.0.1:9".into(),
            store: "http://127.0.0.1:9".into(),
            login: "http://127.0.0.1:9".into(),
            assets: "http://127.0.0.1:9".into(),
        },
    );
    let port = crate::test_ports::steam_port(store);
    cx.update(|cx| crate::install_steam_store(port.clone(), cx));
    assert!(
        !cx.update(|cx| crate::steam_friends_available(cx)),
        "no account, no friends window"
    );
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                crate::friends::FriendsDialog::new(
                    Some(port),
                    None,
                    crate::FriendsSource::Steam,
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    // The store answers on the backend's runtime, outside the test executor.
    let mut explained = false;
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.update(|_, cx| view.read(cx).failure()).is_some() {
            explained = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(explained, "signed out explains itself");

    let friend =
        |steamid: u64, playing: Option<(u32, &str)>, join: Option<FriendLink>| SteamFriend {
            steamid,
            name: format!("Friend {steamid}"),
            avatar: String::new(),
            profile: format!("https://steamcommunity.com/profiles/{steamid}"),
            state: FriendState::Online,
            playing: playing.map(|(a, n)| (a, n.to_string())),
            join,
        };
    let friends = Friends {
        list: vec![
            friend(
                1,
                Some((730, "Counter-Strike 2")),
                Some(FriendLink::JoinLobby {
                    app: 730,
                    lobby: 5,
                    friend: 1,
                }),
            ),
            friend(2, Some((620, "Portal 2")), None),
            friend(3, None, None),
        ],
        read_at: None,
    };
    vcx.update(|_, cx| view.update(cx, |v, cx| v.show(friends, cx)));
    vcx.run_until_parked();
    for selector in ["friend-1", "friend-2", "friend-3"] {
        assert!(vcx.debug_bounds(selector).is_some(), "{selector} is listed");
    }
    assert!(vcx.debug_bounds("friend-join-1").is_some());
    assert!(vcx.debug_bounds("friend-join-2").is_none());
    assert!(vcx.debug_bounds("friend-join-3").is_none());

    // Without the launchers store there is no Xbox tab; the other sources
    // explain themselves.
    let (tabs, shown) = vcx.update(|_, cx| view.read(cx).shown_tabs());
    assert_eq!(
        (tabs, shown),
        (
            vec![crate::FriendsSource::Steam, crate::FriendsSource::Other],
            crate::FriendsSource::Steam
        )
    );
    vcx.update(|_, cx| view.update(cx, |v, cx| v.show_tab(crate::FriendsSource::Other, cx)));
    vcx.run_until_parked();
    for selector in [
        "friends-other-discord",
        "friends-other-epic",
        "friends-other-gog",
        "friends-other-launchers",
    ] {
        assert!(vcx.debug_bounds(selector).is_some(), "{selector} is shown");
    }
    assert!(vcx.debug_bounds("friend-1").is_none());
}

#[gpui_kit::test]
fn xbox_friends_have_a_tab_of_their_own(cx: &mut TestAppContext) {
    use irori_core::{AppSettings, EventBus};
    use irori_launchers::LaunchersStore;
    use irori_ui::store_ports::launchers::{XboxFriend, XboxFriends, XboxOnlineState};

    setup(cx);
    if std::env::var_os(irori_launchers::XBOX_CLIENT_ID_VAR).is_some() {
        // A packager's build may turn the Xbox account off.
        return;
    }
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let app = Arc::new(AppSettings::default());
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    );
    let port = crate::test_ports::launchers_port(store);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                crate::friends::FriendsDialog::new(
                    None,
                    Some(port),
                    crate::FriendsSource::Xbox,
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let mut explained = false;
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.update(|_, cx| view.read(cx).failure()).is_some() {
            explained = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(explained, "signed out explains itself");
    let (tabs, shown) = vcx.update(|_, cx| view.read(cx).shown_tabs());
    assert_eq!(
        (tabs, shown),
        (
            vec![crate::FriendsSource::Xbox, crate::FriendsSource::Other],
            crate::FriendsSource::Xbox
        )
    );

    let friend = |xuid: &str, playing: Option<&str>| XboxFriend {
        xuid: xuid.into(),
        gamertag: format!("Tag {xuid}"),
        picture: String::new(),
        state: XboxOnlineState::Online,
        playing: playing.map(str::to_string),
        follows_back: true,
        favorite: false,
    };
    let friends = XboxFriends {
        list: vec![friend("31", Some("Halo Infinite")), friend("32", None)],
        read_at: None,
    };
    vcx.update(|_, cx| view.update(cx, |v, cx| v.show_xbox(friends, cx)));
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("xbox-friend-31").is_some());
    assert!(vcx.debug_bounds("xbox-friend-32").is_some());
    // Read only: nothing to join or message.
    assert!(vcx.debug_bounds("friend-join-31").is_none());
}

#[gpui_kit::test]
fn steam_sign_in_view_renders_both_tabs_and_validates_api_key(cx: &mut TestAppContext) {
    use crate::login::steam::{Mode, SteamSignInView, SteamSignedIn};
    use irori_core::{AppSettings, EventBus};
    use irori_steam::SteamStore;

    setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let app = Arc::new(AppSettings::default());
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("Steam"),
        &dir.join("data"),
        irori_steam_api::Endpoints {
            api: "http://127.0.0.1:9".into(),
            store: "http://127.0.0.1:9".into(),
            login: "http://127.0.0.1:9".into(),
            assets: "http://127.0.0.1:9".into(),
        },
    );
    cx.update(|cx| crate::install_steam_library_store(crate::test_ports::steam_port(store), cx));
    let emitted = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = emitted.clone();
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let view = cx.new(|cx| SteamSignInView::new(window, cx));
            cx.subscribe(&view, move |_, event: &SteamSignedIn, _| {
                sink.lock().unwrap().push(event.0.clone());
            })
            .detach();
            view
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Default tab is Steam website, showing the full-width tab bar with
    // equal-width tabs and either the open button (when irori-sign-in is
    // present) or the API key fallback button.
    let bar = vcx
        .debug_bounds("steam-sign-in-mode")
        .expect("steam mode tab bar rendered");
    let web_tab = vcx
        .debug_bounds("steam-tab-web")
        .expect("steam web tab rendered");
    let api_tab = vcx
        .debug_bounds("steam-tab-api")
        .expect("steam api tab rendered");
    assert_eq!(web_tab.top(), api_tab.top());
    assert!((web_tab.size.width - api_tab.size.width).abs() < px(2.));
    assert!((web_tab.size.width + api_tab.size.width) > bar.size.width * 0.9);
    assert!(
        vcx.debug_bounds("steam-web-open").is_some()
            || vcx.debug_bounds("steam-web-use-api-key").is_some()
    );

    // Switch to the guided Steam Web API key tab.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| v.set_mode(Mode::ApiKey, window, cx));
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("steam-api-open-key-page").is_some());
    assert!(vcx.debug_bounds("steam-api-open-privacy-page").is_some());
    assert!(vcx.debug_bounds("steam-api-connect").is_some());

    // Invalid API key reports an inline error and does not emit.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.set_api_inputs_for_test("76561197960265729", "too-short", window, cx);
        });
    });
    vcx.run_until_parked();
    click(&mut vcx, "steam-api-connect");
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| view.read(cx).error().is_some()));
    assert!(emitted.lock().unwrap().is_empty());

    // Valid SteamID64 + 32-char hex API key emits the API key login payload.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.set_api_inputs_for_test(
                "76561197960265729",
                "0123456789ABCDEF0123456789ABCDEF",
                window,
                cx,
            );
        });
    });
    vcx.run_until_parked();
    click(&mut vcx, "steam-api-connect");
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| view.read(cx).error().is_none()));
    let sent = emitted.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("apiKey"));
    assert!(sent[0].contains("76561197960265729"));
}

#[gpui_kit::test]
fn steam_library_dialog_keeps_cancel_button_inside_footer(cx: &mut TestAppContext) {
    use irori_core::{AppSettings, EventBus};

    let dir = tempfile::tempdir().expect("temp dir").keep();
    let steam = dir.join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).expect("mkdir");
    let data = steam.join("irori");
    std::fs::create_dir_all(data.join("cache")).expect("mkdir");
    let app = Arc::new(AppSettings::default());
    let dead = "http://127.0.0.1:9".to_string();
    let store = irori_steam::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        steam,
        &data,
        irori_steam_api::Endpoints {
            api: dead.clone(),
            store: dead.clone(),
            login: dead.clone(),
            assets: dead,
        },
    );
    let registered: DynStore = store.clone();
    setup_with(cx, move || vec![registered]);
    cx.update(|cx| {
        crate::install_steam_library_store(crate::test_ports::steam_port(store.clone()), cx)
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        crate::steam_library::open_steam_library_dialog(window, cx);
    });
    vcx.run_until_parked();

    let footer = vcx
        .debug_bounds("steam-library-dialog-footer")
        .expect("dialog footer rendered");
    let cancel = vcx
        .debug_bounds("steam-library-dialog-cancel")
        .expect("dialog cancel button rendered");
    assert!(
        cancel.left() >= footer.left(),
        "cancel button must stay within dialog footer left edge"
    );
    assert!(
        cancel.right() <= footer.right(),
        "cancel button must stay within dialog footer right edge"
    );
}

#[gpui_kit::test]
fn wine_manager_uses_two_tabs_and_adapts_to_ultrawide(cx: &mut TestAppContext) {
    setup(cx);
    let _lock = write_settings_lock();
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(2400.), px(1000.)),
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::WineManagerView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let header = vcx
        .debug_bounds("wine-header")
        .expect("wine header is rendered");
    assert!(
        header.size.width >= px(2200.),
        "wine manager expands fluidly across ultrawide viewports: header={:?}",
        header.size.width
    );
    assert_eq!(
        header.left(),
        px(0.),
        "wine header aligns left like other Settings sections: {header:?}"
    );
    let content = vcx
        .debug_bounds("wine-content")
        .expect("wine content is rendered");
    assert!(
        content.size.width >= px(2200.),
        "wine builds content expands fluidly across ultrawide viewports: {content:?}"
    );
    assert_eq!(
        content.left(),
        px(0.),
        "wine builds content aligns left: {content:?}"
    );
    let app = vcx.read(|cx| models(cx).settings.read(cx).app.clone());
    assert!(
        !app.download_proton_to_steam && !app.auto_update_components,
        "Steam Proton sharing and auto-updates remain opt-in by default"
    );
    assert!(vcx.debug_bounds("wine-controls").is_some());
    let installed = vcx
        .debug_bounds("wine-installed-pane")
        .expect("installed pane renders");
    let available = irori_runtime::manager::ReleaseKind::available();
    if !available.is_empty() {
        assert!(
            installed.size.width <= px(520.),
            "installed pane stays compact while catalog expands on ultrawide: {installed:?}"
        );
        let catalog = vcx
            .debug_bounds("wine-catalog-pane")
            .expect("catalog pane renders");
        assert!(
            catalog.size.width >= px(1600.),
            "download catalog expands to fill remaining ultrawide space: {catalog:?}"
        );
    }
    if available.len() > 5 {
        click(&mut vcx, "wine-more-builds");
        let list = vcx
            .debug_bounds("wine-more-builds-list")
            .expect("More builds popover opens");
        let desc = vcx
            .debug_bounds("more-src-desc-Wine-Kron4ek")
            .expect("popover source description renders");
        assert!(
            desc.left() >= list.left() && desc.right() <= list.right(),
            "popover description stays within list bounds: desc={desc:?}, list={list:?}"
        );
    }

    click(&mut vcx, "wine-tab-prefixes");
    assert!(vcx.debug_bounds("wine-header").is_some());
    assert!(vcx.debug_bounds("wine-controls").is_none());
    let prefixes = vcx
        .debug_bounds("wine-prefixes-content")
        .expect("wine prefixes content is rendered");
    assert_eq!(
        prefixes.left(),
        px(0.),
        "wine prefixes content aligns left: {prefixes:?}"
    );

    click(&mut vcx, "wine-tab-builds");
    assert!(vcx.debug_bounds("wine-content").is_some());
    assert!(vcx.debug_bounds("wine-installed-pane").is_some());
}

#[gpui_kit::test]
fn wine_manager_switches_panes_on_narrow_viewport(cx: &mut TestAppContext) {
    if irori_runtime::manager::ReleaseKind::available().is_empty() {
        return;
    }
    setup(cx);
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(820.), px(900.)),
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::WineManagerView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("wine-pane-installed").is_some());
    assert!(vcx.debug_bounds("wine-pane-download").is_some());
    assert!(vcx.debug_bounds("wine-installed-pane").is_some());
    assert!(vcx.debug_bounds("wine-catalog-pane").is_none());

    click(&mut vcx, "wine-pane-download");
    assert!(vcx.debug_bounds("wine-catalog-pane").is_some());
    assert!(vcx.debug_bounds("wine-installed-pane").is_none());

    click(&mut vcx, "wine-pane-installed");
    assert!(vcx.debug_bounds("wine-installed-pane").is_some());
}

fn sample_proton_releases(
    kind: irori_runtime::manager::ReleaseKind,
) -> Vec<irori_runtime::manager::Release> {
    let type_str = kind.type_str();
    let mut list = vec![irori_runtime::manager::Release {
        version: format!("{type_str}-latest"),
        kind: type_str.to_string(),
        date: "2026-12-01".into(),
        download: "https://example.invalid/latest.tar.gz".into(),
        downsize: 571 * 1024 * 1024,
        disksize: 0,
        checksum: String::new(),
        release_notes_link: String::new(),
        install_dir: None,
        is_installed: None,
        has_update: None,
        previous_dir: None,
        download_v3: None,
        checksum_v3: None,
        prerelease: false,
    }];
    for minor in (1..=10).rev() {
        list.push(irori_runtime::manager::Release {
            version: format!("{type_str}11-{minor}"),
            kind: type_str.to_string(),
            date: format!("2026-11-{minor:02}"),
            download: format!("https://example.invalid/11-{minor}.tar.gz"),
            downsize: 540 * 1024 * 1024,
            disksize: 0,
            checksum: String::new(),
            release_notes_link: String::new(),
            install_dir: None,
            is_installed: None,
            has_update: None,
            previous_dir: None,
            download_v3: None,
            checksum_v3: None,
            prerelease: false,
        });
    }
    list
}

fn scroll_wheel(vcx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>, dy: f32) {
    vcx.simulate_event(gpui_kit::ScrollWheelEvent {
        position: at,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(dy))),
        ..Default::default()
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn wine_manager_scrolls_proton_catalog_in_compact_windowed_viewports(cx: &mut TestAppContext) {
    let Some(&kind) = irori_runtime::manager::ReleaseKind::available().first() else {
        return;
    };
    setup(cx);
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(820.), px(540.)),
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                crate::WineManagerView::new_with_releases_for_test(
                    kind,
                    sample_proton_releases(kind),
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();

    click(&mut vcx, "wine-pane-download");
    vcx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();

    let viewport = vcx
        .debug_bounds("wine-content-scroll")
        .expect("narrow windowed view wraps wine-content in a page scroll region");
    assert!(
        viewport.size.height >= px(300.),
        "page scroll viewport keeps usable height on a 540px window: {viewport:?}"
    );
    let catalog_body = vcx
        .debug_bounds("wine-catalog-scroll")
        .expect("catalog body renders inside page scroll");
    assert!(
        catalog_body.size.height > px(200.),
        "catalog body is not squeezed to 0px in a compact window: {catalog_body:?}"
    );

    let key = format!("{}:{}11-6", kind.type_str(), kind.type_str());
    let selector: &'static str = Box::leak(format!("wine-capsule-{key}").into_boxed_str());
    let before = vcx
        .debug_bounds(selector)
        .expect("numbered release capsule is laid out");
    scroll_wheel(&mut vcx, viewport.center(), -260.);
    scroll_wheel(&mut vcx, viewport.center(), -260.);
    let after = vcx
        .debug_bounds(selector)
        .expect("numbered release capsule remains laid out after wheel scroll");
    assert!(
        after.top() < before.top(),
        "mouse wheel scrolls the catalog upward in narrow mode: before={before:?}, after={after:?}"
    );
    assert!(
        after.top() < viewport.bottom() && after.bottom() > viewport.top(),
        "scrolled release capsule is visible inside the scroll viewport: after={after:?}, viewport={viewport:?}"
    );
}

#[gpui_kit::test]
fn wine_manager_scrolls_proton_catalog_in_wide_short_and_tall_viewports(cx: &mut TestAppContext) {
    let Some(&kind) = irori_runtime::manager::ReleaseKind::available().first() else {
        return;
    };
    setup(cx);

    // Wide but short window (below SPLIT_MIN_HEIGHT_REM): falls back to outer page scroll
    // while keeping both panes side by side.
    let short_options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1400.), px(480.)),
        ))),
        ..Default::default()
    });
    let (short_handle, _short_view) = cx.update(|cx| {
        gpui_kit::open_window(short_options, cx, |window, cx| {
            cx.new(|cx| {
                crate::WineManagerView::new_with_releases_for_test(
                    kind,
                    sample_proton_releases(kind),
                    window,
                    cx,
                )
            })
        })
        .expect("short wide window opens")
    });
    let mut short_vcx = VisualTestContext::from_window(short_handle, cx);
    short_vcx.run_until_parked();
    short_vcx
        .update_window(short_handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    short_vcx.run_until_parked();

    assert!(short_vcx.debug_bounds("wine-installed-pane").is_some());
    assert!(short_vcx.debug_bounds("wine-catalog-pane").is_some());
    let short_scroll = short_vcx
        .debug_bounds("wine-content-scroll")
        .expect("short wide viewport enables page scroll");
    let key = format!("{}:{}11-6", kind.type_str(), kind.type_str());
    let selector: &'static str = Box::leak(format!("wine-capsule-{key}").into_boxed_str());
    let before = short_vcx
        .debug_bounds(selector)
        .expect("release capsule renders in short wide window");
    scroll_wheel(&mut short_vcx, short_scroll.center(), -260.);
    let after = short_vcx
        .debug_bounds(selector)
        .expect("release capsule renders after wheel scroll");
    assert!(
        after.top() < before.top(),
        "mouse wheel scrolls releases in wide short window: before={before:?}, after={after:?}"
    );

    // Wide and tall window: keeps independent inner pane scrolling.
    let tall_options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1400.), px(760.)),
        ))),
        ..Default::default()
    });
    let (tall_handle, _tall_view) = cx.update(|cx| {
        gpui_kit::open_window(tall_options, cx, |window, cx| {
            cx.new(|cx| {
                crate::WineManagerView::new_with_releases_for_test(
                    kind,
                    sample_proton_releases(kind),
                    window,
                    cx,
                )
            })
        })
        .expect("tall wide window opens")
    });
    let mut tall_vcx = VisualTestContext::from_window(tall_handle, cx);
    tall_vcx.run_until_parked();
    tall_vcx
        .update_window(tall_handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    tall_vcx.run_until_parked();

    assert!(
        tall_vcx.debug_bounds("wine-content-scroll").is_none(),
        "tall wide viewport keeps split independent scrolling"
    );
    let catalog_scroll = tall_vcx
        .debug_bounds("wine-catalog-scroll")
        .expect("catalog pane has its own scroll viewport");
    assert!(
        catalog_scroll.size.height >= px(360.),
        "catalog scroll viewport keeps generous height with intro inside scroll: {catalog_scroll:?}"
    );
    let tall_before = tall_vcx
        .debug_bounds(selector)
        .expect("release capsule renders in tall wide window");
    scroll_wheel(&mut tall_vcx, catalog_scroll.center(), -220.);
    let tall_after = tall_vcx
        .debug_bounds(selector)
        .expect("release capsule renders after catalog wheel scroll");
    assert!(
        tall_after.top() < tall_before.top(),
        "mouse wheel scrolls inside catalog pane on tall wide viewport: before={tall_before:?}, after={tall_after:?}"
    );
}

#[gpui_kit::test]
fn emulators_page_fills_width_and_opens_platform_launcher_dialog(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(2400.), px(1000.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::EmulatorsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("platform-card-psx").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let content = vcx
        .debug_bounds("emulators-content")
        .expect("emulators content is rendered");
    assert!(
        content.size.width >= px(1200.),
        "emulators page fills wide viewports proportionally without a narrow max-width cap"
    );
    assert!(vcx.debug_bounds("emulators-search").is_some());
    assert!(vcx.debug_bounds("maker-filter-sony").is_some());
    assert!(vcx.debug_bounds("maker-filter-installed").is_some());
    assert!(vcx.debug_bounds("systems-attention-badge").is_none());

    // Filtering by Sony keeps PlayStation and hides Nintendo consoles.
    click(&mut vcx, "maker-filter-sony");
    assert!(vcx.debug_bounds("platform-card-psx").is_some());
    assert!(vcx.debug_bounds("platform-card-snes").is_none());

    // Clicking a platform card opens the focused launcher-picker dialog.
    click(&mut vcx, "platform-card-psx");
    for _ in 0..500 {
        vcx.run_until_parked();
        if vcx.debug_bounds("platform-dialog").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        vcx.debug_bounds("platform-dialog").is_some(),
        "clicking a platform card opens the focused platform launcher dialog"
    );
}

fn open_emulators_window(cx: &mut TestAppContext, w: f32, h: f32) -> VisualTestContext {
    let (handle, _) = cx.update(|cx| {
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| {
            cx.new(|cx| crate::EmulatorsView::new(w, cx))
        })
        .expect("window opens")
    });
    VisualTestContext::from_window(handle, cx)
}

#[gpui_kit::test]
fn emulators_page_opens_retroarch_cores_and_custom_emulator_dialogs(cx: &mut TestAppContext) {
    setup(cx);
    let mut vcx = open_emulators_window(cx, 1200., 1200.);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("setup-emulation").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        vcx.debug_bounds("setup-emulation").is_some(),
        "hero renders Add games primary button"
    );
    click(&mut vcx, "setup-emulation");
    assert!(
        vcx.debug_bounds("emulation-setup-dialog").is_some(),
        "clicking Add games opens the single-screen emulation setup modal"
    );
    vcx.update(|window, cx| {
        use gpui_kit::component::WindowExt as _;
        window.close_dialog(cx);
    });
    vcx.run_until_parked();

    assert!(
        vcx.debug_bounds("emulators-more-btn").is_some(),
        "hero renders the overflow menu button for RetroArch cores, Find ROMs and Add emulator"
    );
}

#[gpui_kit::test]
fn emulators_page_avoids_false_bios_badge_and_opens_achievements_dialog(cx: &mut TestAppContext) {
    setup(cx);
    let mut vcx = open_emulators_window(cx, 1400., 1200.);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("platform-card-ps2").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(vcx.debug_bounds("systems-attention-badge").is_none());

    click(&mut vcx, "emulators-achievements-btn");
    assert!(
        vcx.debug_bounds("retro-achievements-dialog").is_some(),
        "clicking Achievements opens the RetroAchievements modal"
    );
    for id in [
        "retro-engine-retroarch",
        "retro-engine-pcsx2",
        "retro-engine-ppsspp",
        "retro-engine-dolphin",
        "retro-engine-duckstation",
    ] {
        assert!(
            vcx.debug_bounds(id).is_some(),
            "Achievements dialog lists supported emulator {id} even before sign-in"
        );
    }
}

#[gpui_kit::test]
fn emulators_page_opens_bios_folders_dialog_and_offers_one_click_card_install(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let mut vcx = open_emulators_window(cx, 1400., 1200.);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("platform-card-ps2").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    assert!(
        vcx.debug_bounds("emulators-bios-btn").is_some(),
        "hero renders the BIOS folders button"
    );
    click(&mut vcx, "emulators-bios-btn");
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("bios-dialog").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        vcx.debug_bounds("bios-dialog").is_some(),
        "clicking BIOS folders opens the per-console BIOS folders modal"
    );
}

#[gpui_kit::test]
fn bios_folders_dialog_scrolls_to_the_last_console(cx: &mut TestAppContext) {
    setup(cx);
    let mut vcx = open_emulators_window(cx, 1400., 900.);
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("emulators-bios-btn").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    click(&mut vcx, "emulators-bios-btn");
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.debug_bounds("bios-systems-other").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let viewport = vcx
        .debug_bounds("bios-systems-viewport")
        .expect("console list viewport must render");
    let other_before = vcx
        .debug_bounds("bios-systems-other")
        .expect("consoles without an installed emulator must render");
    assert!(
        other_before.bottom() > viewport.bottom(),
        "console list should overflow its viewport before scrolling: list={other_before:?}, viewport={viewport:?}"
    );

    // Background BIOS scans can still grow the rows after the first scroll, so
    // keep scrolling (as a user would) until the list stops short or fits.
    let mut viewport = viewport;
    let mut other_after = other_before;
    for _ in 0..200 {
        scroll_wheel(&mut vcx, viewport.center(), -240.);
        viewport = vcx
            .debug_bounds("bios-systems-viewport")
            .expect("console list viewport must stay rendered");
        other_after = vcx
            .debug_bounds("bios-systems-other")
            .expect("console list must stay rendered after scrolling");
        if other_after.bottom() <= viewport.bottom() + px(1.) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        other_after.top() < other_before.top(),
        "console list must scroll: before={other_before:?}, after={other_after:?}"
    );
    assert!(
        other_after.bottom() <= viewport.bottom() + px(1.),
        "the last console must scroll fully into view: list={other_after:?}, viewport={viewport:?}"
    );
}

#[gpui_kit::test]
fn downloads_view_draws_irori_banner_states_and_clears_restarting_on_failure(
    cx: &mut TestAppContext,
) {
    use irori_services::{
        AppUpdateStatus, InstallKind, Release, SelfInstall, SelfUpdateChannel, SystemPackageManager,
    };

    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(640.), px(720.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| DownloadsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let release = Release {
        version: "9.9.9".into(),
        url: "https://github.com/irori-app/irori/releases/tag/v9.9.9".into(),
    };
    let draw_status = |vcx: &mut VisualTestContext, status: AppUpdateStatus| {
        vcx.update(|window, cx| {
            let app_update = models(cx).app_update.clone();
            app_update.update(cx, |m, cx| {
                m.status = status;
                cx.notify();
            });
            window.refresh();
            let _ = window.draw(cx);
        });
    };

    // 1. Available (opt-in Install update button; header subtitle matches
    // available state rather than contradicting with "Up to date").
    draw_status(
        &mut vcx,
        AppUpdateStatus {
            current: "1.2.0".into(),
            kind: InstallKind::Manual,
            self_update_channel: Some(SelfUpdateChannel::Tarball),
            available: Some(release.clone()),
            dismissed: false,
            announce: true,
            updated: false,
            checking: false,
            checked_at: Some(1_700_000_000),
            install: SelfInstall::Idle,
            can_run_in_terminal: false,
        },
    );
    assert!(vcx.debug_bounds("irori-self-update-banner").is_some());
    assert!(vcx.debug_bounds("irori-install-update").is_some());
    assert!(vcx.debug_bounds("irori-update-progress").is_none());
    let summary = vcx.read(|cx| view.read(cx).summary_for_tests(cx));
    assert!(
        summary.contains("1 update available"),
        "expected Downloads header subtitle to reflect available Irori update, got: {summary}"
    );

    // 2. Downloading (visual progress bar + disabled Install button + header downloading state).
    draw_status(
        &mut vcx,
        AppUpdateStatus {
            current: "1.2.0".into(),
            kind: InstallKind::Manual,
            self_update_channel: Some(SelfUpdateChannel::AppImage),
            available: Some(release.clone()),
            dismissed: false,
            announce: true,
            updated: false,
            checking: false,
            checked_at: Some(1_700_000_000),
            install: SelfInstall::Downloading { percent: Some(60) },
            can_run_in_terminal: false,
        },
    );
    assert!(vcx.debug_bounds("irori-self-update-banner").is_some());
    assert!(vcx.debug_bounds("irori-update-progress").is_some());
    assert!(vcx.debug_bounds("irori-install-update").is_some());
    let summary = vcx.read(|cx| view.read(cx).summary_for_tests(cx));
    assert!(
        summary.contains("Downloading"),
        "expected Downloads header subtitle to show Downloading during Irori self-update, got: {summary}"
    );

    // 3. Failed (long rate-limit error wraps below header row without clipping action buttons).
    draw_status(
        &mut vcx,
        AppUpdateStatus {
            current: "1.2.0".into(),
            kind: InstallKind::Manual,
            self_update_channel: Some(SelfUpdateChannel::Tarball),
            available: Some(release.clone()),
            dismissed: false,
            announce: true,
            updated: false,
            checking: false,
            checked_at: Some(1_700_000_000),
            install: SelfInstall::Failed {
                error: "GitHub's rate limit was reached. Try again in about 42 minutes, or download it from the release page.".into(),
            },
            can_run_in_terminal: false,
        },
    );
    let banner = vcx
        .debug_bounds("irori-self-update-banner")
        .expect("banner drawn");
    let err_bounds = vcx
        .debug_bounds("irori-update-error")
        .expect("error message drawn");
    let notes_btn = vcx
        .debug_bounds("irori-release-notes")
        .expect("release notes button drawn");
    let install_btn = vcx
        .debug_bounds("irori-install-update")
        .expect("install button drawn");
    assert!(
        install_btn.right() <= banner.right()
            && notes_btn.right() <= install_btn.left()
            && err_bounds.right() <= banner.right()
            && err_bounds.top() >= install_btn.bottom(),
        "long error must sit below action buttons inside banner bounds: banner={banner:?} notes={notes_btn:?} install={install_btn:?} err={err_bounds:?}"
    );

    // 4. RolledBack (warning visible alongside retry action).
    draw_status(
        &mut vcx,
        AppUpdateStatus {
            current: "1.2.0".into(),
            kind: InstallKind::Manual,
            self_update_channel: Some(SelfUpdateChannel::Tarball),
            available: Some(release.clone()),
            dismissed: false,
            announce: true,
            updated: false,
            checking: false,
            checked_at: Some(1_700_000_000),
            install: SelfInstall::RolledBack {
                version: "9.9.9".into(),
            },
            can_run_in_terminal: false,
        },
    );
    assert!(vcx.debug_bounds("irori-self-update-banner").is_some());
    assert!(vcx.debug_bounds("irori-rollback-warning").is_some());

    // 5. SystemPackage (shows Update in terminal + Copy command, never self-install).
    draw_status(
        &mut vcx,
        AppUpdateStatus {
            current: "1.2.0".into(),
            kind: InstallKind::SystemPackage(Some(SystemPackageManager::Pacman)),
            self_update_channel: None,
            available: Some(release),
            dismissed: false,
            announce: true,
            updated: false,
            checking: false,
            checked_at: Some(1_700_000_000),
            install: SelfInstall::Unavailable,
            can_run_in_terminal: true,
        },
    );
    assert!(vcx.debug_bounds("irori-self-update-banner").is_some());
    assert!(vcx.debug_bounds("irori-copy-command").is_some());
    assert!(vcx.debug_bounds("irori-run-in-terminal").is_some());
    assert!(vcx.debug_bounds("irori-install-update").is_none());

    // 6. Ready (prefers staged Ready version even when `available` is cleared).
    draw_status(
        &mut vcx,
        AppUpdateStatus {
            current: "1.2.0".into(),
            kind: InstallKind::Manual,
            self_update_channel: Some(SelfUpdateChannel::Tarball),
            available: None,
            dismissed: false,
            announce: false,
            updated: false,
            checking: false,
            checked_at: Some(1_700_000_000),
            install: SelfInstall::Ready {
                version: "9.9.9".into(),
            },
            can_run_in_terminal: false,
        },
    );
    assert!(vcx.debug_bounds("irori-self-update-banner").is_some());
    assert!(vcx.debug_bounds("irori-restart-update").is_some());

    // Shared restart guard clears loading state when starting the helper fails.
    vcx.update(|window, cx| {
        view.update(cx, |v, cx| v.trigger_restart_irori_for_test(window, cx));
        assert!(models(cx).app_update.read(cx).restarting);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while vcx.read(|cx| models(cx).app_update.read(cx).restarting)
        && std::time::Instant::now() < deadline
    {
        vcx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        !vcx.read(|cx| models(cx).app_update.read(cx).restarting),
        "restarting must clear after a failed restart"
    );
}

#[gpui_kit::test]
fn onboarding_step2_supports_steam_opt_in_and_store_disconnect(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Steam),
            TestStore::signed_in(Runner::Gog, "Alice"),
            TestStore::signed_out(Runner::Legendary),
        ]
    });
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = false);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(false, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    assert!(
        vcx.debug_bounds("onboarding-steam-connect").is_some(),
        "Step 1 exposes 1-click Connect for Steam when steam_local is off"
    );
    assert!(
        vcx.debug_bounds("login-steam").is_some(),
        "Step 2 keeps Log in for Steam when steam_local is off"
    );
    assert!(
        vcx.debug_bounds("onboarding-disconnect-gog").is_some(),
        "signed-in store exposes Disconnect in Step 2"
    );
    assert!(
        vcx.debug_bounds("onboarding-disconnect-all").is_some(),
        "Step 2 exposes Disconnect all when at least one store is connected"
    );

    // Restore shared test setting so parallel tests keep default steam_local = true.
    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = true);
    });
}

#[gpui_kit::test]
fn accounts_page_exposes_disconnect_actions_and_steam_one_click_connect(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;

    setup_with(cx, || {
        vec![
            TestStore::signed_in(Runner::Legendary, "EpicPlayer"),
            TestStore::local_found(Runner::Steam),
        ]
    });
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = true);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1400.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("disconnect-legendary").is_some());
    assert!(vcx.debug_bounds("accounts-disconnect-all").is_some());

    // Clicking Disconnect opens the confirmation dialog.
    click(&mut vcx, "disconnect-legendary");
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "clicking Disconnect asks for confirmation"
    );
    vcx.update(|window, cx| window.close_dialog(cx));
    vcx.run_until_parked();

    // Select Steam in the rail and verify Disconnect -> Connect toggle.
    click(&mut vcx, "account-steam");
    assert!(vcx.debug_bounds("disconnect-steam").is_some());

    // Turning steam_local off returns Steam to Available with 1-click Connect.
    vcx.update(|window, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = false);
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("connect-steam").is_some());
    assert!(vcx.debug_bounds("disconnect-steam").is_none());

    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = true);
    });
}

#[gpui_kit::test]
fn stores_page_offers_steam_connect_without_false_connected_badge(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::signed_out(Runner::Steam)]);
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = false);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::StoresView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert!(
        vcx.debug_bounds("store-connected-steam").is_none(),
        "disconnected Steam must not show a false Connected badge"
    );
    assert!(
        vcx.debug_bounds("connect-steam").is_some(),
        "Stores page offers 1-click Connect for disconnected Steam"
    );
    assert!(
        vcx.debug_bounds("store-open-steam").is_some(),
        "Stores page keeps storefront access on disconnected store tiles"
    );

    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = true);
    });
}

#[gpui_kit::test]
fn onboarding_step2_keeps_footer_visible_on_compact_window(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Steam),
            TestStore::signed_out(Runner::Legendary),
            TestStore::signed_out(Runner::Gog),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_out(Runner::Itch),
            TestStore::signed_out(Runner::Xbox),
        ]
    });

    // Non-maximized compact window height (640 px) with Heroic row shown:
    // Skip / Back / Continue must remain inside the viewport without scrolling.
    let compact_opts = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(640.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(compact_opts, cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(true, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let skip = vcx.debug_bounds("onboarding-skip").expect("skip button");
    let next = vcx.debug_bounds("onboarding-next").expect("next button");
    assert!(
        skip.bottom() <= px(640.) && next.bottom() <= px(640.),
        "onboarding footer must stay visible without scrolling on compact window: skip={skip:?}, next={next:?}"
    );

    // Tall / maximized window height (1200 px): footer sits right below the card.
    vcx.simulate_resize(size(px(1400.), px(1200.)));
    vcx.run_until_parked();
    let card = vcx
        .debug_bounds("onboarding-card")
        .expect("onboarding card");
    let next_tall = vcx.debug_bounds("onboarding-next").expect("next button");
    assert!(
        next_tall.top() >= card.bottom() && next_tall.top() - card.bottom() < px(64.),
        "on tall windows, footer stays close below the card: card={card:?}, next={next_tall:?}"
    );

    // Step 1 store tiles sit in a 2-column grid (Epic and GOG share the same row).
    let epic = vcx
        .debug_bounds("login-legendary")
        .expect("Epic login button");
    let gog = vcx.debug_bounds("login-gog").expect("GOG login button");
    assert_eq!(
        epic.top(),
        gog.top(),
        "Epic and GOG sit side by side in the 2-column grid"
    );

    // Clicking the named stepper jumps directly to Step 3 (Done).
    click(&mut vcx, "onboarding-step-2");
    assert!(vcx.debug_bounds("onboarding-take-tour").is_some());
    assert!(vcx.debug_bounds("onboarding-getting-started").is_some());
}

#[gpui_kit::test]
fn steam_library_dialog_offers_installed_only_when_steam_local_is_off(cx: &mut TestAppContext) {
    use irori_core::{AppSettings, EventBus};

    let dir = tempfile::tempdir().expect("temp dir").keep();
    let steam = dir.join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).expect("mkdir");
    let data = steam.join("irori");
    std::fs::create_dir_all(data.join("cache")).expect("mkdir");
    let app = Arc::new(AppSettings::default());
    let dead = "http://127.0.0.1:9".to_string();
    let store = irori_steam::SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        steam,
        &data,
        irori_steam_api::Endpoints {
            api: dead.clone(),
            store: dead.clone(),
            login: dead.clone(),
            assets: dead,
        },
    );
    let registered: DynStore = store.clone();
    setup_with(cx, move || vec![registered]);
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        // Skip the 250ms dialog SlideDown entrance animation so simulating a
        // click on a slow runner never misses the card mid-slide.
        cx.set_reduce_motion(true);
        crate::install_steam_library_store(crate::test_ports::steam_port(store.clone()), cx);
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = false);
    });
    let (handle, _view) = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                Default::default(),
                size(px(1200.), px(900.)),
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(false, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    click(&mut vcx, "onboarding-steam-connect");

    let footer = vcx
        .debug_bounds("steam-library-dialog-footer")
        .expect("dialog footer rendered");
    let cancel = vcx
        .debug_bounds("steam-library-dialog-cancel")
        .expect("cancel button rendered");
    let confirm = vcx
        .debug_bounds("steam-library-dialog-confirm")
        .expect("primary confirm button rendered");
    assert!(
        cancel.left() >= footer.left()
            && confirm.right() <= footer.right()
            && cancel.top() == confirm.top(),
        "footer has a single clean row of 2 buttons: footer={footer:?}, cancel={cancel:?}, confirm={confirm:?}"
    );
    assert!(
        vcx.debug_bounds("steam-library-sign-in").is_some(),
        "Sign in with account pill renders on the left of the dialog footer"
    );
    assert!(
        vcx.debug_bounds("steam-library-dialog-warning").is_some(),
        "remote debugging note renders when Full library is selected"
    );
    assert!(
        vcx.debug_bounds("steam-library-auto-sync").is_some(),
        "auto-sync switch renders inline inside Full library"
    );
    assert!(
        vcx.debug_bounds("steam-library-dialog-installed-only")
            .is_some(),
        "Installed games only option renders when steam_local is off"
    );

    // Selecting Installed games only hides the auto-sync switch and restart note.
    click(&mut vcx, "steam-library-dialog-installed-only");
    assert!(
        vcx.debug_bounds("steam-library-dialog-warning").is_none(),
        "remote debugging note hides when Installed games only is selected"
    );
    assert!(
        vcx.debug_bounds("steam-library-auto-sync").is_none(),
        "auto-sync switch hides when Installed games only is selected"
    );

    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = true);
    });
}

#[gpui_kit::test]
fn stores_capsule_tabs_share_compact_header_row_with_actions(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::signed_in(Runner::Gog, "Edward")]);
    let _settings_guard = write_settings_lock();
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::StoresView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let tabs = vcx
        .debug_bounds("stores-tabs")
        .expect("capsule tabs bar renders");
    let actions = vcx
        .debug_bounds("stores-header-actions")
        .expect("connected Stores actions render");
    assert!(vcx.debug_bounds("stores-tab-stores").is_some());
    assert!(vcx.debug_bounds("stores-tab-deals").is_some());
    assert!(vcx.debug_bounds("stores-tab-news").is_some());
    assert!(vcx.debug_bounds("stores-tab-recomp").is_some());
    assert!(vcx.debug_bounds("accounts-summary").is_some());
    assert!(vcx.debug_bounds("accounts-sync-all").is_some());
    assert!(
        actions.left() >= tabs.right()
            && actions.top() < tabs.bottom()
            && tabs.top() < actions.bottom(),
        "capsule tabs and Stores actions share one compact header row: tabs={tabs:?}, actions={actions:?}"
    );

    click(&mut vcx, "stores-tab-news");
    assert!(vcx.debug_bounds("stores-tabs").is_some());
    assert!(
        vcx.debug_bounds("accounts-summary").is_none(),
        "Stores summary hides on News tab"
    );
    assert!(
        vcx.debug_bounds("accounts-sync-all").is_none(),
        "Sync all hides on News tab"
    );

    click(&mut vcx, "stores-tab-stores");
    assert!(vcx.debug_bounds("accounts-summary").is_some());
    assert!(vcx.debug_bounds("accounts-sync-all").is_some());
}

#[gpui_kit::test]
fn stores_open_store_opens_default_browser_without_duplicate_button(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_in(Runner::Legendary, "EpicUser"),
            TestStore::signed_in(Runner::Gog, "GogUser"),
            TestStore::local_found(Runner::Steam),
        ]
    });
    let _settings_guard = write_settings_lock();
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1400.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "store-open-legendary");
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://store.epicgames.com/"),
        "clicking Open store on Epic opens the default browser"
    );

    click(&mut vcx, "account-gog");
    click(&mut vcx, "store-open-gog");
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://www.gog.com/"),
        "clicking Open store on GOG opens the default browser"
    );

    vcx.update(|_, cx| {
        let stores = crate::store_window_stores(cx);
        assert!(stores.contains(&Runner::Legendary));
        assert!(stores.contains(&Runner::Gog));
        assert!(stores.contains(&Runner::Steam));
        crate::open_store_in_browser(Runner::Steam, cx);
    });
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://store.steampowered.com/"),
        "palette open_store_in_browser opens Steam in the default browser"
    );
}

#[gpui_kit::test]
fn deals_free_claim_and_store_deals_open_default_browser(cx: &mut TestAppContext) {
    use irori_extras::discounts::{CatalogPrice, CatalogProduct, DealStore, FreeGame, FreeStore};

    setup_with(cx, || {
        vec![
            TestStore::signed_in(Runner::Legendary, "EpicUser"),
            TestStore::signed_in(Runner::Gog, "GogUser"),
        ]
    });
    let _settings_guard = write_settings_lock();
    cx.update(|cx| {
        crate::deals::seed_deals_cache_for_test(
            vec![FreeGame {
                id: "epic-free".into(),
                title: "Bread and Fred".into(),
                store: FreeStore::Epic,
                image_url: None,
                claim_url: "https://store.epicgames.com/en-US/p/bread-and-fred".into(),
                original_price: Some("$14.99".into()),
                ends_at: None,
                upcoming: false,
                steam_app_id: None,
                from_gamerpower: false,
            }],
            vec![CatalogProduct {
                id: "gog-deal".into(),
                title: "Hades".into(),
                store: DealStore::Gog,
                store_link: "https://www.gog.com/en/game/hades".into(),
                price: CatalogPrice {
                    r#final: "$9.99".into(),
                    base: "$24.99".into(),
                    discount: "-60%".into(),
                    ..Default::default()
                },
                ..Default::default()
            }],
            cx,
        );
    });

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1400.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::deals::DealsSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "deal-grid-art-gog-deal");
    click(&mut vcx, "deals-buy-best");
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://www.gog.com/en/game/hades"),
        "clicking Buy on a connected GOG deal falls back to default browser without helper"
    );

    click(&mut vcx, "deals-tab-free");
    click(&mut vcx, "free-claim-epic-free");
    assert_eq!(
        vcx.opened_url().as_deref(),
        Some("https://store.epicgames.com/en-US/p/bread-and-fred"),
        "clicking Claim on the Free tab falls back to default browser without helper"
    );
}

#[gpui_kit::test]
fn news_section_caps_reader_width_and_collapses_empty_release_days(cx: &mut TestAppContext) {
    use chrono::{Datelike as _, Duration, Utc};
    use irori_services::{
        FeedArticle, GameNewsEntry, NewsFeedSnapshot, NewsKind, ReleasesSnapshot, SteamNewsItem,
        StoreReleaseItem,
    };

    use crate::news::{NewsSection, NewsSubTab};

    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1920.), px(1080.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| NewsSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Seed one Steam patch note so the My games reader renders immediately offline.
    let now_ts = u64::try_from(Utc::now().timestamp().max(0)).unwrap_or(0);
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            // Invalidate the initial background load spawned by `NewsSection::new`
            // so it cannot overwrite the seeded offline snapshot mid-test.
            this.load_gen = this.load_gen.wrapping_add(1);
            this.my_games.initial_loading = false;
            this.my_games.loaded = true;
            this.my_games.snapshot = NewsFeedSnapshot {
                entries: vec![GameNewsEntry {
                    game_id: GameId::new(Runner::Steam, "570"),
                    title: "Dota 2".into(),
                    store: Runner::Steam,
                    via_steam: false,
                    app_id: 570,
                    is_installed: true,
                    item: SteamNewsItem {
                        gid: "g1".into(),
                        title: "Cosmic Chaos Update".into(),
                        url: "https://store.steampowered.com/news/app/570/view/g1".into(),
                        author: "Valve".into(),
                        contents: "Patch notes body paragraph.".into(),
                        feedlabel: "Community Announcements".into(),
                        feedname: "steam_community_announcements".into(),
                        appid: 570,
                        is_external_url: false,
                        tags: Vec::new(),
                        date: now_ts,
                        kind: NewsKind::PatchNotes,
                    },
                }],
                ..NewsFeedSnapshot::default()
            };
            this.my_games.sync_selection(&this.news_state);
            cx.notify();
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("news-unified-header").is_some());
    assert!(vcx.debug_bounds("news-my-games-toolbar").is_some());
    let reader_panel = vcx
        .debug_bounds("news-my-games-reader-panel")
        .expect("reader panel renders");
    let reader_col = vcx
        .debug_bounds("news-my-games-reader-column")
        .expect("reader column renders");
    assert!(
        reader_col.size.width > px(840.) && reader_col.size.width <= reader_panel.size.width,
        "my-games reader uses full pane width on wide screens: col={reader_col:?}, panel={reader_panel:?}"
    );
    assert!(
        vcx.debug_bounds("news-my-games-hero").is_some(),
        "my-games reader renders ambient hero header"
    );

    // Switch to Releases with one release on Monday of the current week so empty
    // non-today columns collapse into compact rails.
    let today = Utc::now().date_naive();
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
    let monday_ts = monday
        .and_hms_opt(12, 0, 0)
        .expect("valid noon")
        .and_utc()
        .timestamp() as u64;

    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.subtab = NewsSubTab::Releases;
            this.releases.loaded = true;
            this.releases.initial_loading = false;
            this.releases.apply_snapshot(ReleasesSnapshot {
                new_this_week: vec![StoreReleaseItem {
                    appid: 42,
                    name: "Monday Launch".into(),
                    release_date: Some(monday_ts),
                    windows: true,
                    genres: vec!["Action".into()],
                    store_url: "https://store.steampowered.com/app/42".into(),
                    ..Default::default()
                }],
                coming_soon: Vec::new(),
                offline: false,
                rate_limited: false,
            });
            cx.notify();
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });

    let releases_toolbar = vcx
        .debug_bounds("news-releases-toolbar")
        .expect("releases toolbar renders");
    let day_strip = vcx
        .debug_bounds("releases-day-strip")
        .expect("releases should render the Week + 7-day strip");
    let releases_body = vcx
        .debug_bounds("releases-body-viewport")
        .expect("releases body viewport renders");
    let highlights = vcx
        .debug_bounds("releases-highlights")
        .expect("releases Week view should render the Highlights Bento when releases exist");
    assert!(
        day_strip.size.height < px(64.),
        "releases day strip must keep compact row height instead of filling the viewport: {day_strip:?}"
    );
    assert!(
        day_strip.top() >= releases_toolbar.bottom()
            && day_strip.top() - releases_toolbar.bottom() < px(32.),
        "releases day strip must sit directly below the toolbar: toolbar={releases_toolbar:?}, strip={day_strip:?}"
    );
    assert!(
        releases_body.size.height > px(600.),
        "releases scrollable body must occupy the remaining viewport below the day strip: {releases_body:?}"
    );
    assert!(
        highlights.top() >= releases_body.top() && highlights.top() < releases_body.top() + px(32.),
        "releases Highlights Bento must start inside the visible body viewport: body={releases_body:?}, highlights={highlights:?}"
    );

    // Selecting a specific day hides Highlights and shows that day's grid directly.
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.releases.selected_day = Some(monday);
            cx.notify();
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("releases-highlights").is_none(),
        "selecting a single day should hide the Week Highlights Bento"
    );

    // Switch to Press (GamingNews) with 24 articles (4 Bento + 20 grid) and
    // verify variable-height rows place "Latest stories" and the first grid row
    // tightly below the Bento with no empty gap.
    let sources = [
        ("polygon", "Polygon"),
        ("rps", "Rock Paper Shotgun"),
        ("eurogamer", "Eurogamer"),
        ("gamingonlinux", "GamingOnLinux"),
    ];
    let articles: Vec<FeedArticle> = (0..24)
        .map(|ix| {
            let (source_id, source_name) = sources[ix % sources.len()];
            FeedArticle {
                id: format!("press-{ix}"),
                source_id: source_id.into(),
                source_name: source_name.into(),
                title: format!("Press Story #{ix}"),
                summary: format!("Summary for story {ix}."),
                url: format!("https://example.com/press/{ix}"),
                published_at: now_ts.saturating_sub((ix as u64 + 1) * 600),
                ..Default::default()
            }
        })
        .collect();
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.subtab = NewsSubTab::GamingNews;
            this.gaming.loaded = true;
            this.gaming.initial_loading = false;
            this.gaming.articles = articles;
            this.gaming.reset_pagination();
            cx.notify();
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });

    let gaming_toolbar = vcx
        .debug_bounds("news-gaming-toolbar")
        .expect("gaming toolbar renders");
    let gaming_viewport = vcx
        .debug_bounds("gaming-list-viewport")
        .expect("gaming list viewport renders");
    let bento = vcx
        .debug_bounds("gaming-press-bento")
        .expect("gaming press bento renders");
    let latest_heading = vcx
        .debug_bounds("gaming-latest-stories-heading")
        .expect("gaming Latest stories heading renders");
    let first_grid_row = vcx
        .debug_bounds("gaming-first-grid-row")
        .expect("gaming first grid row renders");
    assert!(
        gaming_toolbar.size.height < px(64.),
        "gaming toolbar must keep compact height: {gaming_toolbar:?}"
    );
    assert!(
        gaming_viewport.size.height > px(600.),
        "gaming list viewport must fill remaining height: {gaming_viewport:?}"
    );
    assert!(
        latest_heading.size.height < px(48.),
        "Latest stories heading must keep compact height instead of inheriting Bento height: {latest_heading:?}"
    );
    assert!(
        latest_heading.top() >= bento.bottom() - px(1.)
            && latest_heading.top() - bento.bottom() < px(16.),
        "Latest stories heading must sit directly below Bento: bento={bento:?}, heading={latest_heading:?}"
    );
    assert!(
        first_grid_row.top() >= latest_heading.bottom() - px(1.)
            && first_grid_row.top() - latest_heading.bottom() < px(16.),
        "first Press grid row must sit immediately below Latest stories without a gap: heading={latest_heading:?}, row={first_grid_row:?}"
    );
    assert!(
        first_grid_row.bottom() <= gaming_viewport.bottom(),
        "first Press grid row must be fully visible inside the viewport: viewport={gaming_viewport:?}, row={first_grid_row:?}"
    );

    // Scrolling down in Press moves the Bento upward smoothly.
    let initial_bento_top = bento.top();
    vcx.simulate_event(gpui_kit::ScrollWheelEvent {
        position: gaming_viewport.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-160.))),
        ..Default::default()
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    let scrolled_bento = vcx
        .debug_bounds("gaming-press-bento")
        .expect("bento still mounted after small scroll");
    assert!(
        scrolled_bento.top() < initial_bento_top,
        "Press list must scroll smoothly: before={initial_bento_top:?}, after={:?}",
        scrolled_bento.top()
    );
}

#[gpui_kit::test]
fn mod_detail_header_renders_selected_game_banner_backdrop(cx: &mut TestAppContext) {
    use irori_services::{ModStoreAction, ModStoreCard, StoreModProviderKind};

    setup(cx);
    let tmp = tempfile::tempdir().expect("temp dir");
    let hero_path = tmp.path().join("hero.png");
    let img = image::RgbaImage::from_pixel(64, 32, image::Rgba([24, 96, 180, 255]));
    img.save(&hero_path).expect("write test hero png");
    let hero_str = hero_path.to_string_lossy().into_owned();

    let game = GameInfo {
        app_name: "3241660".into(),
        title: "R.E.P.O.".into(),
        runner: Some(Runner::Steam),
        is_installed: true,
        art_background: Some(hero_str),
        ..GameInfo::default()
    };

    let card = ModStoreCard {
        id: "ts:Zehs-REPOLib".into(),
        name: "REPOLib".into(),
        author: "Zehs".into(),
        summary: "Library for adding content to R.E.P.O.".into(),
        version: Some("4.5.1".into()),
        downloads: 12_800_000,
        likes: 150,
        icon_url: None,
        page_url: None,
        updated_at: None,
        categories: vec!["Mods".into(), "Libraries".into()],
        dependencies: Vec::new(),
        provider: StoreModProviderKind::Thunderstore,
        action: ModStoreAction::DirectThunderstore {
            community: "repo".into(),
            namespace: "Zehs".into(),
            name: "REPOLib".into(),
            version: "4.5.1".into(),
            dep_count: 0,
        },
        installed_mod_id: Some("repolib".into()),
        installed_version: Some("4.5.1".into()),
        has_update: false,
    };

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1440.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::mod_store::ModStoreSection::new(None, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.seed_detail_for_test(Arc::new(game), card);
            cx.notify();
        });
    });

    // Draw once to kick off local hero decode, then settle and redraw.
    for _ in 0..4 {
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        if vcx.debug_bounds("mod-hero-backdrop").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    let header = vcx
        .debug_bounds("mod-detail-header")
        .expect("mod detail header renders");
    let backdrop = vcx
        .debug_bounds("mod-hero-backdrop")
        .expect("mod detail header renders the selected game's banner backdrop");
    assert!(
        backdrop.size.width >= header.size.width - px(4.)
            && backdrop.size.height >= header.size.height - px(4.),
        "mod detail backdrop must fill the header banner: header={header:?}, backdrop={backdrop:?}"
    );
}

#[gpui_kit::test]
fn deals_hide_stores_filters_hidden_store_cards(cx: &mut TestAppContext) {
    use irori_extras::discounts::{CatalogProduct, DealStore};

    let make_deal = |id: &str, title: &str, store: DealStore| CatalogProduct {
        id: id.into(),
        title: title.into(),
        store,
        store_link: "https://example.com/deal".into(),
        ..Default::default()
    };

    setup_with(cx, Vec::new);
    let _settings_guard = write_settings_lock();
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.deals_hidden_stores = vec!["fanatical".into()]);
        crate::deals::seed_deals_cache_for_test(
            Vec::new(),
            vec![
                make_deal("fanatical-deal", "Hades II", DealStore::Fanatical),
                make_deal("steam-deal", "It Takes Two", DealStore::Steam),
            ],
            cx,
        );
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| crate::deals::DealsSection::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("deal-grid-art-steam-deal").is_some());
    assert!(vcx.debug_bounds("deal-grid-art-fanatical-deal").is_none());
    assert!(vcx.debug_bounds("deals-stores-menu").is_some());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.deals_hidden_stores.clear());
    });
}

#[gpui_kit::test]
fn onboarding_sources_shows_only_detected_launchers_and_locate_button(cx: &mut TestAppContext) {
    use crate::onboarding::launchers::Launcher;

    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Legendary),
            TestStore::signed_out(Runner::Gog),
        ]
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                OnboardingView::with_launchers(
                    vec![Launcher::Heroic, Launcher::Faugus, Launcher::Lutris],
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("onboarding-launcher-heroic").is_some());
    assert!(vcx.debug_bounds("onboarding-launcher-faugus").is_some());
    assert!(vcx.debug_bounds("onboarding-launcher-lutris").is_some());
    assert!(
        vcx.debug_bounds("onboarding-launcher-bottles").is_none(),
        "undetected launchers stay hidden so onboarding does not look bloated"
    );
    assert!(
        vcx.debug_bounds("onboarding-locate-launcher").is_some(),
        "discreet locate button is available for custom/portable installs"
    );
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn accounts_importer_detail_exposes_custom_folder_change_and_reset(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("temp dir");
    let custom_faugus = dir.path().join("disk2/faugus-launcher");
    std::fs::create_dir_all(&custom_faugus).expect("mkdir");
    std::fs::write(custom_faugus.join("games.json"), b"[]").expect("write");

    setup_with(cx, || vec![TestStore::signed_out(Runner::Legendary)]);
    let _settings_guard = write_settings_lock();
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.launcher_paths.faugus = custom_faugus.to_string_lossy().into_owned();
        });
    });

    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    // Wait for background importer probe to settle on the Tokio blocking pool.
    for _ in 0..20 {
        if vcx.debug_bounds("importer-rail-faugus").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }

    click(&mut vcx, "importer-rail-faugus");
    assert!(
        vcx.debug_bounds("importer-detail-faugus").is_some(),
        "custom Faugus folder is detected and selectable in the detected importers rail"
    );
    assert!(vcx.debug_bounds("importer-folder-change-faugus").is_some());
    assert!(vcx.debug_bounds("importer-folder-reset-faugus").is_some());

    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.launcher_paths = Default::default();
        });
    });
}

#[gpui_kit::test]
fn steam_detail_toggles_silent_launch_setting(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::signed_in(Runner::Steam, "gordon")]);
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_silent_launch = true);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "account-steam");
    assert!(
        vcx.debug_bounds("steam-silent-launch-switch").is_some(),
        "Stores > Steam renders the silent launch switch"
    );
    wait_for_settings_model(
        &mut vcx,
        "initial steam_silent_launch propagates to SettingsModel",
        |app| app.steam_silent_launch,
    );
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(cx.update(|cx| irori_ui::backend(cx).settings.app().steam_silent_launch));

    click(&mut vcx, "steam-silent-launch-switch");
    wait_for_settings_model(
        &mut vcx,
        "clicking the switch disables steam_silent_launch",
        |app| !app.steam_silent_launch,
    );
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        !cx.update(|cx| irori_ui::backend(cx).settings.app().steam_silent_launch),
        "clicking the switch disables steam_silent_launch"
    );

    click(&mut vcx, "steam-silent-launch-switch");
    wait_for_settings_model(
        &mut vcx,
        "clicking the switch again re-enables steam_silent_launch",
        |app| app.steam_silent_launch,
    );
    assert!(
        cx.update(|cx| irori_ui::backend(cx).settings.app().steam_silent_launch),
        "clicking the switch again re-enables steam_silent_launch"
    );
}

#[gpui_kit::test]
fn steam_detail_toggles_steam_china_and_edits_collapsed_launch_flags(cx: &mut TestAppContext) {
    setup_with(cx, || vec![TestStore::signed_in(Runner::Steam, "gordon")]);
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.steam_china = false;
            s.steam_client_args.clear();
        });
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    click(&mut vcx, "account-steam");
    let card_bounds = vcx
        .debug_bounds("store-install-folder-steam")
        .expect("Steam folder card renders");

    // 1-click Steam China toggle sits inside the Steam folder card and persists.
    let china_bounds = vcx
        .debug_bounds("steam-china-switch")
        .expect("Stores > Steam renders the Steam China switch");
    assert!(
        china_bounds.right() <= card_bounds.right() + px(1.),
        "Steam China switch fits inside Steam folder card"
    );
    click(&mut vcx, "steam-china-switch");
    wait_for_settings_model(
        &mut vcx,
        "toggling steam-china-switch enables steam_china",
        |app| app.steam_china,
    );
    click(&mut vcx, "steam-china-switch");
    wait_for_settings_model(
        &mut vcx,
        "toggling steam-china-switch again disables steam_china",
        |app| !app.steam_china,
    );

    // Freeform launch flags stay collapsed by default with no 0-count badge.
    assert!(
        vcx.debug_bounds("steam-client-args-input").is_none(),
        "Steam launch flags input starts collapsed"
    );
    assert!(
        vcx.debug_bounds("steam-client-args-active-badge").is_none(),
        "No count badge renders when launch flags are empty"
    );

    // Expanding the disclosure reveals the input inside the Steam folder card.
    click(&mut vcx, "steam-client-args-toggle");
    let input_bounds = vcx
        .debug_bounds("steam-client-args-input")
        .expect("Expanding disclosure reveals the Steam launch flags input");
    assert!(
        input_bounds.right() <= card_bounds.right() + px(1.),
        "Steam launch flags input fits inside Steam folder card"
    );

    // Typing flags and pressing Enter trims, persists, and shows the count badge.
    vcx.update(|window, cx| {
        let input = view.read(cx).steam_client_args_input().clone();
        input.update(cx, |state, cx| {
            state.set_value("  -nochatui  ", window, cx);
            cx.emit(gpui_kit::component::input::InputEvent::PressEnter {
                secondary: false,
                shift: false,
            });
        });
    });
    wait_for_settings_model(
        &mut vcx,
        "PressEnter commits trimmed steam_client_args",
        |app| app.steam_client_args == "-nochatui",
    );
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("steam-client-args-active-badge").is_some(),
        "Active flag count badge appears when launch flags are set"
    );
    assert_eq!(
        cx.update(|cx| {
            irori_ui::backend(cx)
                .settings
                .app()
                .steam_client_args
                .clone()
        }),
        "-nochatui"
    );

    // Clearing the field via the clear button path (`clean`) emits Change,
    // persists immediately without requiring blur, and hides the count badge.
    vcx.update(|window, cx| {
        let input = view.read(cx).steam_client_args_input().clone();
        input.update(cx, |state, cx| {
            state.clean(window, cx);
        });
    });
    wait_for_settings_model(
        &mut vcx,
        "clearing steam_client_args persists immediately",
        |app| app.steam_client_args.is_empty(),
    );
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(
        vcx.debug_bounds("steam-client-args-active-badge").is_none(),
        "Active flag count badge hides when launch flags are cleared"
    );
    assert!(cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .app()
            .steam_client_args
            .is_empty()
    }));
}

#[gpui_kit::test]
fn onboarding_revamp_fits_steam_deck_without_scroll_and_spans_orphan_emulation_tile(
    cx: &mut TestAppContext,
) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Steam),
            TestStore::signed_out(Runner::Legendary),
            TestStore::signed_out(Runner::Gog),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_out(Runner::Itch),
            TestStore::signed_out(Runner::GameJolt),
            TestStore::signed_out(Runner::Xbox),
            TestStore::signed_out(Runner::Psn),
        ]
    });
    // Steam Deck 1280x800 (16:10, ~1240x760 visible after Linux CSD margins) with
    // 2 detected launchers + local Steam + Emulators & ROMs + all 9 stores must fit
    // inside onboarding-body without needing vertical scroll.
    let deck_opts = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (deck_handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(deck_opts, cx, |window, cx| {
            cx.new(|cx| {
                OnboardingView::with_launchers(
                    vec![
                        crate::onboarding::launchers::Launcher::Heroic,
                        crate::onboarding::launchers::Launcher::Lutris,
                    ],
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut deck = VisualTestContext::from_window(deck_handle, cx);
    deck.update(|window, cx| {
        window.set_rem_size(px(18.));
        window.refresh();
        let _ = window.draw(cx);
    });
    deck.run_until_parked();
    let body = deck
        .debug_bounds("onboarding-body")
        .expect("1280x800: onboarding-body rendered");
    let emu_tile = deck
        .debug_bounds("onboarding-emulation-tile")
        .expect("1280x800: onboarding-emulation-tile rendered");
    let steam_login = deck
        .debug_bounds("login-steam")
        .expect("1280x800: login-steam rendered in Stores grid");
    let psn_login = deck
        .debug_bounds("enable-login-psn")
        .expect("1280x800: enable-login-psn rendered in Stores grid");
    assert!(
        f32::from(emu_tile.bottom()) <= f32::from(body.bottom()) + 1.,
        "1280x800: emulation card must fit without scroll ({emu_tile:?} vs {body:?})"
    );
    assert!(
        f32::from(steam_login.bottom()) <= f32::from(body.bottom()) + 1.,
        "1280x800: Steam store chip must fit without scroll ({steam_login:?} vs {body:?})"
    );
    assert!(
        f32::from(psn_login.bottom()) <= f32::from(body.bottom()) + 1.,
        "1280x800: final store chip (PSN) must fit without scroll ({psn_login:?} vs {body:?})"
    );

    // Desktop 1600x1000 with an odd local-card count (Heroic + Steam + Emulators = 3):
    // Emulators and ROMs must span the full row width (no half-width orphan gap).
    for (w, h) in [(1600., 1000.), (1920., 1080.), (2560., 1080.), (960., 600.)] {
        let opts = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(w), px(h)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _v) = cx.update(|cx| {
            gpui_kit::open_window(opts, cx, |window, cx| {
                cx.new(|cx| OnboardingView::with_heroic(true, window, cx))
            })
            .expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| {
            window.set_rem_size(px(18.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        let b = vcx
            .debug_bounds("onboarding-body")
            .expect("onboarding-body rendered");
        let emu = vcx
            .debug_bounds("onboarding-emulation-tile")
            .expect("onboarding-emulation-tile rendered");
        assert!(
            f32::from(emu.size.width) >= f32::from(b.size.width) * 0.85,
            "{w}x{h}: trailing emulation tile must span full width, not half ({emu:?} vs {b:?})"
        );
        assert!(
            f32::from(emu.right()) <= f32::from(b.right()) + 1.,
            "{w}x{h}: emulation tile must not overflow horizontally ({emu:?} vs {b:?})"
        );
    }
}

#[gpui_kit::test]
fn found_sources_revamp_has_unique_launcher_ids_all_stores_and_spans_trailing_card(
    cx: &mut TestAppContext,
) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Steam),
            TestStore::signed_out(Runner::Legendary),
            TestStore::signed_out(Runner::Gog),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_out(Runner::Itch),
            TestStore::signed_out(Runner::GameJolt),
            TestStore::signed_out(Runner::Xbox),
            TestStore::signed_out(Runner::Psn),
        ]
    });

    for (w, h) in [
        (1280., 800.),
        (1600., 1000.),
        (1920., 1080.),
        (2560., 1080.),
        (960., 600.),
    ] {
        let opts = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(w), px(h)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _view) = cx.update(|cx| {
            gpui_kit::open_window(opts, cx, |window, cx| {
                cx.new(|cx| {
                    crate::onboarding::found::FoundSourcesView::with_state(
                        vec![
                            crate::onboarding::launchers::Launcher::Heroic,
                            crate::onboarding::launchers::Launcher::Lutris,
                            crate::onboarding::launchers::Launcher::Faugus,
                        ],
                        Some(crate::onboarding::found::Looked {
                            rom_systems: 0,
                            engines: 2,
                        }),
                        window,
                        cx,
                    )
                })
            })
            .expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| {
            window.set_rem_size(px(18.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();

        let card = vcx
            .debug_bounds("found-sources-card")
            .expect("found-sources-card rendered");
        let heroic = vcx
            .debug_bounds("found-importer-heroic")
            .expect("Heroic card has unique ID");
        let lutris = vcx
            .debug_bounds("found-importer-lutris")
            .expect("Lutris card has unique ID");
        let faugus = vcx
            .debug_bounds("found-importer-faugus")
            .expect("Faugus card has unique ID");
        let emu = vcx
            .debug_bounds("found-emulation")
            .expect("Emulators and ROMs card rendered");
        let gamejolt = vcx
            .debug_bounds("found-enable-login-gamejolt")
            .expect("Game Jolt included in Stores grid");
        let pc = vcx
            .debug_bounds("found-pc-launchers")
            .expect("PC launchers footer strip rendered");

        assert!(
            heroic.origin != lutris.origin && lutris.origin != faugus.origin,
            "{w}x{h}: launcher cards must render at distinct positions ({heroic:?}, {lutris:?}, {faugus:?})"
        );
        assert!(
            f32::from(emu.size.width) >= f32::from(card.size.width) * 0.85,
            "{w}x{h}: odd trailing emulation card must span full row ({emu:?} vs {card:?})"
        );
        assert!(
            f32::from(gamejolt.right()) <= f32::from(card.right()) + 1.,
            "{w}x{h}: Game Jolt store chip must stay within card ({gamejolt:?} vs {card:?})"
        );
        assert!(
            f32::from(pc.right()) <= f32::from(card.right()) + 1.,
            "{w}x{h}: PC launchers strip must stay within card ({pc:?} vs {card:?})"
        );
    }
}

//! Offline GPUI tests for `irori-downloads`.

use gpui_kit::component::WindowExt as _;
use std::sync::{Arc, Once, RwLock};

use anyhow::Result;
use futures::future::BoxFuture;
use gpui_kit::{
    AppContext as _, Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, px, size,
};
use irori_core::{GameId, InstallRequest, Paths, Runner};
use irori_services::{
    Backend, DownloadItem, DownloadKind, DownloadQueueSnapshot, DownloadState, Permission,
    PowerAction, PowerSystem,
};
use irori_settings_schema::DynStore;
use irori_ui::models;

use crate::DownloadsView;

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

fn queued(runner: Runner, app: &str, state: DownloadState) -> DownloadItem {
    DownloadItem {
        id: GameId::new(runner, app),
        title: format!("Game {app}"),
        kind: DownloadKind::Install(InstallRequest::default()),
        state,
        user_paused: false,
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
                summary: None,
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
                view: irori_services::DownloadQueueView {
                    active: vec![
                        queued(Runner::Gog, "a", DownloadState::Running),
                        queued(Runner::Zoom, "b", DownloadState::Queued),
                        queued(Runner::Sideload, "c", DownloadState::Queued),
                    ],
                    finished: vec![queued(Runner::Nile, "d", DownloadState::Failed)],
                    paused: false,
                },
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
    // Dismissing a destructive prompt must leave the same transfer in place.
    vcx.simulate_resize(size(px(1280.), px(800.)));
    vcx.update(|window, cx| view.update(cx, |v, cx| v.confirm_cancel(window, cx)));
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    // The slide-down moves the hitboxes between mouse-down and mouse-up.
    // It uses wall time, so advancing GPUI's test executor cannot settle it.
    std::thread::sleep(*gpui_kit::component::dialog::ANIMATION_DURATION);
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    assert!(vcx.debug_bounds("download-delete-confirm").is_some());
    click(&mut vcx, "download-delete-back");
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(vcx.debug_bounds("download-delete-confirm").is_none());
    assert!(vcx.debug_bounds("download-delete-back").is_none());
    assert_eq!(
        vcx.update(|_, cx| view
            .read(cx)
            .queue_for_tests()
            .current
            .as_ref()
            .map(|c| c.item.id.clone())),
        current
    );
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
                view: irori_services::DownloadQueueView {
                    active: vec![
                        queued(Runner::Gog, "a", DownloadState::Running),
                        queued(Runner::Zoom, "b", DownloadState::Queued),
                    ],
                    paused: false,
                    ..Default::default()
                },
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
                view: irori_services::DownloadQueueView {
                    active: Vec::new(),
                    finished: vec![queued(Runner::Gog, "dawn", DownloadState::Done)],
                    paused: false,
                },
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
            v.expand_telemetry_for_tests();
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
            v.expand_telemetry_for_tests();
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
fn downloads_installing_row_exposes_actions_menu_and_add_to_library_fallback(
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
                finished: (1..=4)
                    .map(|ix| irori_services::WebDownload {
                        id: format!("done{ix}").into(),
                        title: "Custom Folder Game".into(),
                        state: irori_services::WebDownloadState::Done,
                        post_action: irori_services::PostAction::AddToLibrary,
                        ..Default::default()
                    })
                    .collect(),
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
        vcx.debug_bounds("web-active-menu-inst1").is_some(),
        "Installing row must expose cancellation in its menu"
    );
    assert!(
        vcx.debug_bounds("web-add-library-done1").is_some(),
        "completed download with AddToLibrary fallback must expose Add to library button"
    );
    assert!(vcx.debug_bounds("web-history-done3").is_some());
    assert!(vcx.debug_bounds("web-history-done4").is_none());
    click(&mut vcx, "history-more");
    assert!(vcx.debug_bounds("web-history-done4").is_some());
}

/// A store with fixed accounts and no games.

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
        summary: None,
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
            current_summary: None,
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
            current_summary: None,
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
            current_summary:None,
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
            current_summary: None,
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
            current_summary: None,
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
            current_summary: None,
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
fn downloads_page_renders_two_concurrent_store_downloads_cleanly(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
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

    let id_a = GameId::new(Runner::Gog, "a");
    let id_b = GameId::new(Runner::Zoom, "b");
    let id_c = GameId::new(Runner::Sideload, "c");
    vcx.update(|window, cx| {
        let downloads = models(cx).downloads.clone();
        downloads.update(cx, |d, cx| {
            d.queue = DownloadQueueSnapshot {
                view: irori_services::DownloadQueueView {
                    active: vec![
                        queued(Runner::Gog, "a", DownloadState::Running),
                        queued(Runner::Zoom, "b", DownloadState::Running),
                        queued(Runner::Sideload, "c", DownloadState::Queued),
                    ],
                    finished: vec![],
                    paused: false,
                },
                ..Default::default()
            };
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert_eq!(
        vcx.read(|cx| view.read(cx).queue_for_tests().running.len()),
        2
    );
    assert_eq!(
        vcx.read(|cx| view.read(cx).queue_for_tests().waiting.len()),
        1
    );
    assert!(
        vcx.debug_bounds("active-store-zoom:b").is_some(),
        "second concurrent store download renders as a compact active row"
    );
    assert!(
        vcx.debug_bounds("queue-sideload:c").is_some(),
        "third queued store download renders in Up next"
    );
    let _ = (id_a, id_b, id_c);
}

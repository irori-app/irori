use super::*;
use crate::downloads::queue::tests::item;
use irori_core::Runner;
use irori_services::DownloadState;

fn progress(percent: f32, speed: u64, eta: u64) -> Option<InstallProgress> {
    Some(InstallProgress {
        percent: Some(percent),
        download_speed: Some(speed),
        eta_secs: Some(eta),
        ..Default::default()
    })
}

#[test]
fn running_download_with_others_waiting() {
    let queue = DownloadQueueSnapshot {
        view: irori_services::DownloadQueueView {
            active: vec![
                item(Runner::Gog, "a", DownloadState::Running),
                item(Runner::Gog, "b", DownloadState::Queued),
                item(Runner::Gog, "c", DownloadState::Queued),
            ],
            ..Default::default()
        },
        ..Default::default()
    };
    let s = Indicator::new(&queue, progress(42.7, 3 * SPEED_STEP + 5, 125), 4);
    assert_eq!(s.title.as_deref(), Some("A"));
    assert_eq!(s.percent, Some(42));
    assert_eq!(s.speed, Some(3 * SPEED_STEP), "rounded down to the step");
    assert_eq!(s.eta, Some(180), "rounded up to the minute");
    assert_eq!(s.waiting, 2);
    assert_eq!(s.badge().as_deref(), Some("42%"));
    // A rate that moves inside its step doesn't change what shows.
    assert_eq!(
        s,
        Indicator::new(&queue, progress(42.9, 3 * SPEED_STEP + 900, 121), 4)
    );
}

#[test]
fn paused_and_idle_queues() {
    let paused = DownloadQueueSnapshot {
        view: irori_services::DownloadQueueView {
            active: vec![
                item(Runner::Gog, "a", DownloadState::Paused),
                item(Runner::Gog, "b", DownloadState::Queued),
            ],
            paused: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let s = Indicator::new(&paused, progress(50.0, SPEED_STEP, 60), 5);
    assert!(s.paused);
    assert_eq!(s.percent, None, "a paused download shows no live numbers");
    assert_eq!(s.speed, None);
    assert_eq!(
        s.badge().as_deref(),
        Some("2"),
        "queue count wins over pending updates while paused"
    );
    let idle = Indicator::new(&DownloadQueueSnapshot::default(), None, 0);
    assert!(!idle.is_active());
    assert_eq!(idle.badge(), None);
    let idle_updates = Indicator::new(&DownloadQueueSnapshot::default(), None, 3);
    assert!(!idle_updates.is_active());
    assert_eq!(
        idle_updates.badge().as_deref(),
        Some("3"),
        "idle badge surfaces pending updates"
    );
}

#[test]
fn aggregates_web_downloads_alone_and_with_store_queue() {
    let web = WebDownloadSnapshot {
        active: vec![irori_services::WebDownload {
            id: "w1".into(),
            title: "OpenArena Portable".into(),
            state: WebDownloadState::Running,
            bytes_total: 1_000,
            bytes_done: 580,
            download_speed: 2 * SPEED_STEP,
            eta_secs: Some(45),
            ..Default::default()
        }],
        finished: Vec::new(),
        paused: false,
        total_speed: 2 * SPEED_STEP,
    };
    let web_only = Indicator::from_snapshots(&DownloadQueueSnapshot::default(), &web, None, 0);
    assert_eq!(web_only.title.as_deref(), Some("OpenArena Portable"));
    assert_eq!(web_only.percent, Some(58));
    assert_eq!(web_only.speed, Some(2 * SPEED_STEP));
    assert_eq!(web_only.waiting, 0);
    assert_eq!(web_only.badge().as_deref(), Some("58%"));

    let queue = DownloadQueueSnapshot {
        view: irori_services::DownloadQueueView {
            active: vec![item(Runner::Gog, "a", DownloadState::Running)],
            ..Default::default()
        },
        ..Default::default()
    };
    let both = Indicator::from_snapshots(&queue, &web, progress(40.0, 3 * SPEED_STEP, 90), 0);
    assert_eq!(both.title.as_deref(), Some("A"));
    assert_eq!(both.percent, Some(40));
    assert_eq!(both.speed, Some(5 * SPEED_STEP));
    assert_eq!(both.also_running, 1);
    assert_eq!(both.waiting, 0);

    let paused_store = DownloadQueueSnapshot {
        view: irori_services::DownloadQueueView {
            active: vec![item(Runner::Gog, "a", DownloadState::Paused)],
            paused: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let paused_store_running_web =
        Indicator::from_snapshots(&paused_store, &web, progress(40.0, 3 * SPEED_STEP, 90), 0);
    assert_eq!(
        paused_store_running_web.title.as_deref(),
        Some("OpenArena Portable"),
        "running web download takes precedence over a paused store item"
    );
    assert_eq!(paused_store_running_web.percent, Some(58));
    assert_eq!(paused_store_running_web.speed, Some(2 * SPEED_STEP));
    assert_eq!(paused_store_running_web.eta, Some(45));
    assert!(!paused_store_running_web.paused);
    assert_eq!(paused_store_running_web.also_running, 0);
    assert_eq!(paused_store_running_web.waiting, 1);
    assert_eq!(paused_store_running_web.badge().as_deref(), Some("58%"));

    let paused_web = WebDownloadSnapshot {
        active: vec![irori_services::WebDownload {
            id: "w1".into(),
            title: "OpenArena Portable".into(),
            state: WebDownloadState::Paused,
            bytes_total: 1_000,
            bytes_done: 580,
            ..Default::default()
        }],
        finished: Vec::new(),
        paused: true,
        total_speed: 0,
    };
    let both_paused = Indicator::from_snapshots(&paused_store, &paused_web, None, 0);
    assert!(both_paused.paused);
    assert_eq!(both_paused.title.as_deref(), Some("A"));
    assert_eq!(both_paused.percent, None);
    assert_eq!(both_paused.speed, None);
    assert_eq!(both_paused.also_running, 0);
    assert_eq!(both_paused.waiting, 1);
    assert_eq!(both_paused.badge().as_deref(), Some("2"));
}

#[test]
fn separates_concurrent_running_downloads_from_waiting_items() {
    crate::i18n::register();
    let make_web =
        |id: &str, title: &str, state: WebDownloadState, speed: u64| irori_services::WebDownload {
            id: id.into(),
            title: title.into(),
            state,
            bytes_total: 1_000,
            bytes_done: 250,
            download_speed: speed,
            ..Default::default()
        };

    let two_running = WebDownloadSnapshot {
        active: vec![
            make_web("w1", "Game One", WebDownloadState::Running, SPEED_STEP),
            make_web("w2", "Game Two", WebDownloadState::Running, SPEED_STEP),
        ],
        finished: Vec::new(),
        paused: false,
        total_speed: 2 * SPEED_STEP,
    };
    let ind = Indicator::from_snapshots(&DownloadQueueSnapshot::default(), &two_running, None, 0);
    assert_eq!(ind.title.as_deref(), Some("Game One"));
    assert_eq!(ind.also_running, 1);
    assert_eq!(ind.waiting, 0);
    assert_eq!(
        ind.secondary_summary().as_deref(),
        Some("1 more downloading")
    );

    let mixed = WebDownloadSnapshot {
        active: vec![
            make_web("w1", "Game One", WebDownloadState::Running, SPEED_STEP),
            make_web("w2", "Game Two", WebDownloadState::Running, SPEED_STEP),
            make_web("w3", "Game Three", WebDownloadState::Running, SPEED_STEP),
            make_web("w4", "Game Four", WebDownloadState::Queued, 0),
            make_web("w5", "Game Five", WebDownloadState::Paused, 0),
        ],
        finished: Vec::new(),
        paused: false,
        total_speed: 3 * SPEED_STEP,
    };
    let mixed_ind = Indicator::from_snapshots(&DownloadQueueSnapshot::default(), &mixed, None, 0);
    assert_eq!(mixed_ind.also_running, 2);
    assert_eq!(mixed_ind.waiting, 2);
    assert_eq!(
        mixed_ind.secondary_summary().as_deref(),
        Some("2 more downloading · 2 waiting")
    );

    // Installing/Extracting items never falsely report 100% and defer to
    // actively transferring downloads when both exist.
    let installing_only = WebDownloadSnapshot {
        active: vec![irori_services::WebDownload {
            id: "i1".into(),
            title: "Repack Setup".into(),
            state: WebDownloadState::Installing,
            bytes_total: 1_000,
            bytes_done: 1_000,
            ..Default::default()
        }],
        finished: Vec::new(),
        paused: true,
        total_speed: 0,
    };
    let inst_ind =
        Indicator::from_snapshots(&DownloadQueueSnapshot::default(), &installing_only, None, 0);
    assert_eq!(inst_ind.title.as_deref(), Some("Repack Setup"));
    assert_eq!(inst_ind.percent, None);
    assert!(!inst_ind.paused);

    let installing_and_running = WebDownloadSnapshot {
        active: vec![
            irori_services::WebDownload {
                id: "i1".into(),
                title: "Repack Setup".into(),
                state: WebDownloadState::Installing,
                bytes_total: 1_000,
                bytes_done: 1_000,
                ..Default::default()
            },
            irori_services::WebDownload {
                id: "w2".into(),
                title: "Active Download".into(),
                state: WebDownloadState::Running,
                bytes_total: 1_000,
                bytes_done: 350,
                download_speed: SPEED_STEP,
                ..Default::default()
            },
        ],
        finished: Vec::new(),
        paused: false,
        total_speed: SPEED_STEP,
    };
    let both_ind = Indicator::from_snapshots(
        &DownloadQueueSnapshot::default(),
        &installing_and_running,
        None,
        0,
    );
    assert_eq!(both_ind.title.as_deref(), Some("Active Download"));
    assert_eq!(both_ind.percent, Some(35));
    assert_eq!(both_ind.also_running, 1);
    assert_eq!(both_ind.waiting, 0);
}

#[test]
fn surfaces_active_local_tasks_alone_and_alongside_store_downloads() {
    use irori_services::{LocalTask, LocalTaskId, LocalTaskKind, LocalTaskState};

    let local = LocalTaskSnapshot {
        active: vec![LocalTask {
            id: LocalTaskId(1),
            kind: LocalTaskKind::PrefixBackup,
            title: "Cyberpunk 2077".into(),
            state: LocalTaskState::Running,
            bytes_done: 500,
            bytes_total: 1_000,
            percent: Some(50),
            error: None,
            started_at: 1,
            finished_at: None,
        }],
        finished: Vec::new(),
    };

    let alone = Indicator::from_all_snapshots(
        &DownloadQueueSnapshot::default(),
        &WebDownloadSnapshot::default(),
        &local,
        None,
        2,
    );
    assert!(alone.is_active());
    assert!(!alone.paused);
    assert!(!alone.pausable);
    assert_eq!(alone.title.as_deref(), Some("Cyberpunk 2077"));
    assert_eq!(alone.percent, Some(50));
    assert_eq!(alone.also_running, 0);
    assert_eq!(alone.local_also_running, 0);
    assert_eq!(alone.waiting, 0);
    assert_eq!(alone.pill_mode(), PillMode::Running { percent: 50 });
    assert_eq!(alone.badge().as_deref(), Some("50%"));

    let queue = DownloadQueueSnapshot {
        view: irori_services::DownloadQueueView {
            active: vec![item(Runner::Gog, "a", DownloadState::Running)],
            ..Default::default()
        },
        ..Default::default()
    };
    let with_store = Indicator::from_all_snapshots(
        &queue,
        &WebDownloadSnapshot::default(),
        &local,
        progress(35.0, 2 * SPEED_STEP, 60),
        0,
    );
    assert!(with_store.pausable);
    assert_eq!(with_store.title.as_deref(), Some("A"));
    assert_eq!(with_store.percent, Some(35));
    assert_eq!(with_store.also_running, 0);
    assert_eq!(with_store.local_also_running, 1);
    assert_eq!(with_store.waiting, 0);
    assert!(!with_store.paused);

    let paused_store = DownloadQueueSnapshot {
        view: irori_services::DownloadQueueView {
            active: vec![item(Runner::Gog, "a", DownloadState::Paused)],
            paused: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let with_paused_store = Indicator::from_all_snapshots(
        &paused_store,
        &WebDownloadSnapshot::default(),
        &local,
        None,
        0,
    );
    assert!(with_paused_store.pausable);
    assert!(!with_paused_store.paused);
    assert_eq!(with_paused_store.title.as_deref(), Some("Cyberpunk 2077"));
    assert_eq!(with_paused_store.percent, Some(50));
    assert_eq!(with_paused_store.waiting, 1);
}

#[gpui_kit::test]
fn idle_badge_counts_available_irori_update(cx: &mut gpui_kit::TestAppContext) {
    use irori_services::{InstallKind, Release, SelfInstall};

    crate::ui_tests::setup(cx);
    let badge = cx.update(|cx| cx.new(DownloadsBadge::new));
    cx.update(|cx| {
        let app_update = models(cx).app_update.clone();
        app_update.update(cx, |m, cx| {
            m.status.kind = InstallKind::Manual;
            m.status.available = None;
            m.status.install = SelfInstall::Idle;
            cx.notify();
        });
    });
    assert_eq!(cx.read(|cx| badge.read(cx).state.badge()), None);

    cx.update(|cx| {
        let app_update = models(cx).app_update.clone();
        app_update.update(cx, |m, cx| {
            m.status.available = Some(Release {
                summary: None,
                version: "9.9.9".into(),
                url: "https://github.com/irori-app/irori/releases/tag/v9.9.9".into(),
            });
            cx.notify();
        });
    });
    assert_eq!(
        cx.read(|cx| badge.read(cx).state.badge()).as_deref(),
        Some("1"),
        "idle Downloads badge should count an available Irori update"
    );

    // Staged Ready update still counts even if `available` is cleared.
    cx.update(|cx| {
        let app_update = models(cx).app_update.clone();
        app_update.update(cx, |m, cx| {
            m.status.available = None;
            m.status.install = SelfInstall::Ready {
                version: "9.9.9".into(),
            };
            cx.notify();
        });
    });
    assert_eq!(
        cx.read(|cx| badge.read(cx).state.badge()).as_deref(),
        Some("1"),
        "idle Downloads badge should count a staged Ready Irori update"
    );

    cx.update(|cx| {
        let app_update = models(cx).app_update.clone();
        app_update.update(cx, |m, cx| {
            m.status.install = SelfInstall::Idle;
            cx.notify();
        });
    });
    assert_eq!(cx.read(|cx| badge.read(cx).state.badge()), None);
}

#[test]
fn pill_mode_distinguishes_idle_updates_running_paused_and_countdown() {
    let idle = Indicator::new(&DownloadQueueSnapshot::default(), None, 0);
    assert_eq!(idle.pill_mode(), PillMode::Idle);

    let updates = Indicator::new(&DownloadQueueSnapshot::default(), None, 2);
    assert_eq!(updates.pill_mode(), PillMode::Updates);

    let running_queue = DownloadQueueSnapshot {
        view: irori_services::DownloadQueueView {
            active: vec![item(Runner::Gog, "a", DownloadState::Running)],
            ..Default::default()
        },
        ..Default::default()
    };
    let running = Indicator::new(&running_queue, progress(64.2, 4 * SPEED_STEP, 30), 2);
    assert_eq!(running.pill_mode(), PillMode::Running { percent: 64 });

    let paused_queue = DownloadQueueSnapshot {
        view: irori_services::DownloadQueueView {
            active: vec![item(Runner::Gog, "a", DownloadState::Paused)],
            paused: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let paused = Indicator::new(&paused_queue, None, 2);
    assert_eq!(paused.pill_mode(), PillMode::Paused);

    let queued_only = Indicator::new(&running_queue, None, 2);
    assert_eq!(queued_only.pill_mode(), PillMode::Active);
}

#[gpui_kit::test]
fn downloads_pill_shows_primary_dot_only_when_updates_are_pending(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{VisualTestContext, px, size};
    use irori_services::{InstallKind, Release, SelfInstall};

    crate::ui_tests::setup(cx);
    let window = cx.open_window(size(px(300.), px(60.)), |_, cx| DownloadsPill::new(cx));
    let mut vcx = VisualTestContext::from_window(window.into(), cx);

    let draw = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
    };

    vcx.update(|_, cx| {
        let app_update = models(cx).app_update.clone();
        app_update.update(cx, |m, cx| {
            m.status.kind = InstallKind::Manual;
            m.status.available = None;
            m.status.install = SelfInstall::Idle;
            cx.notify();
        });
    });
    draw(&mut vcx);
    assert!(
        vcx.debug_bounds("title-downloads-update-dot").is_none(),
        "idle pill should not show an update dot"
    );

    vcx.update(|_, cx| {
        let app_update = models(cx).app_update.clone();
        app_update.update(cx, |m, cx| {
            m.status.available = Some(Release {
                summary: None,
                version: "9.9.9".into(),
                url: "https://github.com/irori-app/irori/releases/tag/v9.9.9".into(),
            });
            cx.notify();
        });
    });
    draw(&mut vcx);
    assert!(
        vcx.debug_bounds("title-downloads-update-dot").is_some(),
        "pill should render the primary update dot when updates are pending"
    );

    // Active download takes precedence over pending updates and renders a
    // legible square progress ring (`medium`, 1 rem = 16 px) rather than an 8 px dot.
    window
        .update(&mut vcx, |pill, _, cx| {
            pill.state = Indicator {
                title: Some("Hades II".into()),
                percent: Some(64),
                speed: Some(83 * 1024 * 1024),
                pending_updates: 1,
                ..Indicator::default()
            };
            cx.notify();
        })
        .expect("set running indicator state");
    draw(&mut vcx);
    assert!(
        vcx.debug_bounds("title-downloads-running").is_some(),
        "running download should render expanded progress pill"
    );
    assert!(
        vcx.debug_bounds("title-downloads-update-dot").is_none(),
        "running download should replace the idle update dot"
    );
    let ring = vcx
        .debug_bounds("title-download-progress")
        .expect("progress circle rendered");
    assert!(
        ring.size.width >= px(14.)
            && (ring.size.width.as_f32() - ring.size.height.as_f32()).abs() < 0.5,
        "progress circle should render as a legible square ring: {ring:?}"
    );

    // Clean up shared update model state.
    vcx.update(|_, cx| {
        let app_update = models(cx).app_update.clone();
        app_update.update(cx, |m, cx| {
            m.status.available = None;
            m.status.install = SelfInstall::Idle;
            cx.notify();
        });
    });
}

#[test]
fn indicator_aggregates_concurrent_store_downloads() {
    let queue = DownloadQueueSnapshot {
        view: irori_services::DownloadQueueView {
            active: vec![
                item(Runner::Gog, "a", DownloadState::Running),
                item(Runner::Nile, "b", DownloadState::Running),
                item(Runner::Zoom, "c", DownloadState::Queued),
            ],
            ..Default::default()
        },
        ..Default::default()
    };
    let s = Indicator::from_all_snapshots_with(
        &queue,
        &WebDownloadSnapshot::default(),
        &LocalTaskSnapshot::default(),
        |id| match id.app_name.as_ref() {
            "a" => Some(InstallProgress {
                percent: Some(50.0),
                bytes_done: Some(500),
                bytes_total: Some(1_000),
                download_speed: Some(2 * SPEED_STEP),
                ..Default::default()
            }),
            "b" => Some(InstallProgress {
                percent: Some(10.0),
                bytes_done: Some(100),
                bytes_total: Some(1_000),
                download_speed: Some(3 * SPEED_STEP),
                ..Default::default()
            }),
            _ => None,
        },
        0,
    );
    assert_eq!(s.active_stores.len(), 2);
    assert_eq!(s.also_running, 1);
    assert_eq!(s.waiting, 1);
    assert_eq!(s.speed, Some(5 * SPEED_STEP));
    assert_eq!(s.percent, Some(30));
    assert_eq!(s.badge().as_deref(), Some("30%"));
}

use super::*;

fn queued(app: &str, state: DownloadState) -> DownloadItem {
    DownloadItem {
        id: GameId::new(irori_core::Runner::Gog, app),
        title: app.into(),
        kind: DownloadKind::Update(UpdateRequest::default()),
        state,
        added_at: 0,
        started_at: None,
        finished_at: None,
        download_size: 0,
        error: None,
        progress: None,
    }
}

#[test]
fn places_in_line() {
    let id = |app| GameId::new(irori_core::Runner::Gog, app);
    let running = DownloadQueueSnapshot {
        active: vec![
            queued("a", DownloadState::Running),
            queued("b", DownloadState::Queued),
            queued("c", DownloadState::Queued),
        ],
        ..Default::default()
    };
    assert_eq!(running.queue_place(&id("a")), None, "it is downloading");
    assert_eq!(running.queue_place(&id("b")), Some(1));
    assert_eq!(running.queue_place(&id("c")), Some(2));
    assert_eq!(running.queue_place(&id("x")), None);
    let paused = DownloadQueueSnapshot {
        active: vec![
            queued("a", DownloadState::Paused),
            queued("b", DownloadState::Queued),
        ],
        paused: true,
        ..Default::default()
    };
    assert_eq!(paused.queue_place(&id("a")), Some(1), "resumes first");
    assert_eq!(paused.queue_place(&id("b")), Some(2));
}

#[test]
fn paused_snapshot_keeps_totals_only() {
    let p = InstallProgress {
        percent: Some(22.4),
        bytes_done: Some(144_000_000),
        bytes_total: Some(656_000_000),
        eta_secs: Some(90),
        download_speed: Some(9_000_000),
        disk_speed: Some(12_000_000),
        bottleneck: Some(irori_core::Bottleneck::Network),
        preparing: Some(irori_core::Preparing {
            stage: irori_core::PrepareStage::CheckingFiles,
            done: 1,
            total: 2,
        }),
    };
    let snap = paused_snapshot(p);
    assert_eq!(snap.percent, Some(22.4));
    assert_eq!(snap.bytes_done, Some(144_000_000));
    assert_eq!(snap.bytes_total, Some(656_000_000));
    assert_eq!(snap.eta_secs, None);
    assert_eq!(snap.download_speed, None);
    assert_eq!(snap.disk_speed, None);
    assert_eq!(snap.bottleneck, None);
    assert_eq!(snap.preparing, None);
}

#[test]
fn prioritize_swaps_paused_and_running_items() {
    let id = |app| GameId::new(irori_core::Runner::Gog, app);
    let mut paused_a = queued("a", DownloadState::Paused);
    paused_a.progress = Some(InstallProgress {
        percent: Some(14.0),
        ..Default::default()
    });
    let mut state = QueueState {
        active: vec![paused_a, queued("b", DownloadState::Queued)],
        paused: true,
        ..Default::default()
    };
    assert!(state.prioritize(&id("b")));
    assert!(!state.paused);
    assert_eq!(state.active[0].id, id("b"));
    assert_eq!(state.active[1].id, id("a"));
    assert_eq!(state.active[1].state, DownloadState::Paused);
    assert_eq!(state.active[1].progress.and_then(|p| p.percent), Some(14.0));

    // Promoting another item while one runs cancels the running one with Pause.
    let token = CancellationToken::new();
    let mut running = QueueState {
        active: vec![
            queued("a", DownloadState::Running),
            queued("b", DownloadState::Queued),
        ],
        running: Some(Running {
            id: id("a"),
            cancel: token.clone(),
            stop: None,
            done: tokio::sync::watch::channel(false).0,
        }),
        ..Default::default()
    };
    assert!(!running.prioritize(&id("a")), "already downloading");
    assert!(running.prioritize(&id("b")));
    assert_eq!(running.active[0].id, id("b"));
    assert_eq!(running.active[1].id, id("a"));
    assert!(token.is_cancelled());
    assert!(matches!(
        running.running.as_ref().and_then(|r| r.stop),
        Some(StopReason::Pause)
    ));
}

#[tokio::test]
async fn gives_up_on_work_that_ignores_a_stop() {
    let cancel = CancellationToken::new();
    let grace = Duration::from_millis(50);
    let quick = stop_within(async { 7 }, &cancel, grace).await;
    assert_eq!(quick, Some(7));
    cancel.cancel();
    let stuck = tokio::time::timeout(
        Duration::from_secs(2),
        stop_within(std::future::pending::<()>(), &cancel, grace),
    )
    .await
    .expect("returns after the grace period");
    assert_eq!(stuck, None);
}

#[test]
fn load_clears_paused_when_active_queue_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("downloads.json");
    let empty_paused = QueueState {
        active: Vec::new(),
        paused: true,
        ..Default::default()
    };
    json_store::write(&path, &empty_paused).unwrap();
    let loaded = QueueState::load_from(&path);
    assert!(!loaded.paused);
}

#[test]
fn install_failed_distinguishes_download_and_install_phases() {
    let install = DownloadKind::Install(InstallRequest::default());
    let update = DownloadKind::Update(UpdateRequest::default());

    assert!(is_install_phase_failure(
        &install,
        Some("Running installer")
    ));
    assert!(is_install_phase_failure(
        &install,
        Some("Extracting setup.exe")
    ));
    assert!(is_install_phase_failure(
        &install,
        Some("Creating Wine prefix")
    ));
    assert!(is_install_phase_failure(&install, Some("Finishing")));

    assert!(!is_install_phase_failure(&install, Some("Downloading")));
    assert!(!is_install_phase_failure(
        &install,
        Some("Fetching file list")
    ));
    assert!(!is_install_phase_failure(&install, None));
    assert!(!is_install_phase_failure(
        &update,
        Some("Running installer")
    ));
}

#[test]
fn finished_notice_says_ready_and_how_big() {
    let mut item = queued("a", DownloadState::Done);
    let notice = finished_notice(&item);
    assert_eq!(notice.title_key, Some("shell.notice.updated"));
    assert_eq!(notice.message_key, Some("shell.notice.ready_to_play"));
    assert_eq!(notice.game, Some(item.id.clone()));

    item.kind = DownloadKind::Install(InstallRequest::default());
    item.download_size = 3 * 1024 * 1024 * 1024;
    let notice = finished_notice(&item);
    assert_eq!(notice.title_key, Some("shell.notice.installed"));
    assert_eq!(notice.message_key, Some("shell.notice.ready_to_play_size"));
    assert!(notice.args.contains(&("size", "3.0 GiB".to_string())));
}

#[test]
fn a_download_that_is_only_an_installer_says_so() {
    let game = |runner, executable: &str| irori_core::GameInfo {
        runner: Some(runner),
        install: Some(irori_core::InstalledInfo {
            executable: executable.into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let added = irori_core::Runner::Sideload;
    assert!(starts_an_installer(&game(
        added.clone(),
        "/games/Hades/Setup_Hades_1.0.exe"
    )));
    assert!(!starts_an_installer(&game(
        added.clone(),
        "/setup/Hades.exe"
    )));
    assert!(!starts_an_installer(&game(added, "/games/setup.sh")));
    assert!(!starts_an_installer(&game(
        irori_core::Runner::Gog,
        "setup.exe"
    )));
    let item = queued("a", DownloadState::Done);
    let notice = installer_notice(&item);
    assert_eq!(notice.title_key, Some("shell.notice.pc_installer"));
    assert_eq!(notice.game, Some(item.id.clone()));
}

#[tokio::test]
async fn retry_requeues_only_a_last_failure() {
    static ROOT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    backend.pause_downloads();
    let failed = queued("retry-failed", DownloadState::Failed);
    let done_after_failure = queued("retry-done", DownloadState::Done);
    {
        let mut q = backend.downloads.lock();
        q.finished = vec![
            done_after_failure.clone(),
            failed.clone(),
            queued("retry-done", DownloadState::Failed),
        ];
    }

    assert!(!backend.retry_download(&done_after_failure.id));
    assert!(!backend.retry_download(&GameId::new(irori_core::Runner::Gog, "unknown")));
    assert!(backend.retry_download(&failed.id));

    {
        let q = backend.downloads.lock();
        assert!(q.active.iter().any(|i| i.id == failed.id));
        assert!(!q.finished.iter().any(|i| i.id == failed.id));
    }
    assert!(!backend.retry_download(&failed.id), "already queued");
}

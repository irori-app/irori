use std::time::Duration;

use super::*;
use irori_core::{InstallProgress, InstallRequest};
use irori_core_io::json_store;

fn queued(app: &str, state: DownloadState) -> DownloadItem {
    DownloadItem {
        id: GameId::new(irori_core::Runner::Gog, app),
        title: app.into(),
        kind: DownloadKind::Update(UpdateRequest::default()),
        state,
        user_paused: false,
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
        view: DownloadQueueView {
            active: vec![
                queued("a", DownloadState::Running),
                queued("b", DownloadState::Running),
                queued("c", DownloadState::Queued),
                queued("d", DownloadState::Queued),
            ],
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(running.queue_place(&id("a")), None, "it is downloading");
    assert_eq!(running.queue_place(&id("b")), None, "it is downloading");
    assert_eq!(running.queue_place(&id("c")), Some(1));
    assert_eq!(running.queue_place(&id("d")), Some(2));
    assert_eq!(running.queue_place(&id("x")), None);
    let paused = DownloadQueueSnapshot {
        view: DownloadQueueView {
            active: vec![
                queued("a", DownloadState::Paused),
                queued("b", DownloadState::Queued),
            ],
            paused: true,
            ..Default::default()
        },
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
fn prioritize_moves_to_top_without_cancelling_running_items() {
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
    assert!(state.active[1].user_paused);
    assert_eq!(state.active[1].progress.and_then(|p| p.percent), Some(14.0));

    // Promoting a queued item while others run moves it ahead of waiting items
    // without cancelling any running download.
    let token_a = CancellationToken::new();
    let token_b = CancellationToken::new();
    let mut running = QueueState {
        active: vec![
            queued("a", DownloadState::Running),
            queued("b", DownloadState::Running),
            queued("c", DownloadState::Queued),
            queued("d", DownloadState::Queued),
        ],
        running: std::collections::HashMap::from([
            (
                id("a"),
                Running {
                    cancel: token_a.clone(),
                    stop: None,
                    done: tokio::sync::watch::channel(false).0,
                    admitted: true,
                },
            ),
            (
                id("b"),
                Running {
                    cancel: token_b.clone(),
                    stop: None,
                    done: tokio::sync::watch::channel(false).0,
                    admitted: true,
                },
            ),
        ]),
        ..Default::default()
    };
    assert!(!running.prioritize(&id("a")), "already downloading");
    assert!(running.prioritize(&id("d")));
    assert_eq!(running.active[0].id, id("a"));
    assert_eq!(running.active[1].id, id("b"));
    assert_eq!(running.active[2].id, id("d"));
    assert_eq!(running.active[3].id, id("c"));
    assert!(!token_a.is_cancelled());
    assert!(!token_b.is_cancelled());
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

mod concurrent_tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        LaunchOption, LaunchPlan, LaunchRequest, LoginFlow, Runner, Store, UserInfo, async_trait,
    };
    use irori_settings_schema::{GameSettings, OpContext};
    use parking_lot::Mutex;
    use tokio::sync::Notify;

    struct GateStore {
        runner: Runner,
        in_flight: AtomicUsize,
        max_in_flight: AtomicUsize,
        started: Mutex<HashMap<String, Arc<Notify>>>,
        release: Mutex<HashMap<String, Arc<Notify>>>,
        started_flags: Mutex<HashMap<String, bool>>,
        installed: Mutex<HashMap<String, bool>>,
    }

    impl GateStore {
        fn new(runner: Runner) -> Arc<Self> {
            Arc::new(Self {
                runner,
                in_flight: AtomicUsize::new(0),
                max_in_flight: AtomicUsize::new(0),
                started: Mutex::new(HashMap::new()),
                release: Mutex::new(HashMap::new()),
                started_flags: Mutex::new(HashMap::new()),
                installed: Mutex::new(HashMap::new()),
            })
        }

        fn started_notify(&self, app: &str) -> Arc<Notify> {
            self.started
                .lock()
                .entry(app.to_string())
                .or_insert_with(|| Arc::new(Notify::new()))
                .clone()
        }

        fn release_notify(&self, app: &str) -> Arc<Notify> {
            self.release
                .lock()
                .entry(app.to_string())
                .or_insert_with(|| Arc::new(Notify::new()))
                .clone()
        }

        async fn wait_started(&self, app: &str) {
            let n = self.started_notify(app);
            if self.started_flags.lock().get(app).copied().unwrap_or(false) {
                return;
            }
            tokio::time::timeout(Duration::from_secs(5), n.notified())
                .await
                .unwrap_or_else(|_| panic!("timed out waiting for {app} to start"));
        }

        fn release(&self, app: &str) {
            self.release_notify(app).notify_waiters();
        }
    }

    #[async_trait]
    impl Store<GameSettings> for GateStore {
        fn runner(&self) -> Runner {
            self.runner.clone()
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("unused")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            Vec::new()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            let is_installed = self
                .installed
                .lock()
                .get(app_name)
                .copied()
                .unwrap_or(false);
            Some(Arc::new(GameInfo {
                runner: Some(self.runner.clone()),
                app_name: app_name.to_string(),
                title: app_name.to_string(),
                is_installed,
                installable: true,
                ..Default::default()
            }))
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            Ok(InstallInfo::default())
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            app_name: &str,
            _: &InstallRequest,
            ctx: OpContext,
        ) -> anyhow::Result<Outcome> {
            let cur = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_in_flight.fetch_max(cur, Ordering::SeqCst);
            let rel = self.release_notify(app_name);
            let started = self.started_notify(app_name);
            self.started_flags.lock().insert(app_name.to_string(), true);
            started.notify_waiters();
            let outcome = tokio::select! {
                biased;
                () = ctx.cancel.cancelled() => Outcome::Abort,
                () = rel.notified() => {
                    self.installed.lock().insert(app_name.to_string(), true);
                    Outcome::Done
                }
            };
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            Ok(outcome)
        }
        async fn update(
            &self,
            app_name: &str,
            _: &UpdateRequest,
            ctx: OpContext,
        ) -> anyhow::Result<Outcome> {
            self.install(app_name, &InstallRequest::default(), ctx)
                .await
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(
            &self,
            _: &str,
            _: &std::path::Path,
            _: InstallPlatform,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &std::path::Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch_options(&self, _: &str) -> anyhow::Result<Vec<LaunchOption>> {
            Ok(Vec::new())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest<GameSettings>,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("unused")
        }
    }

    async fn wait_for_cond(mut pred: impl FnMut() -> bool, msg: &str) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !pred() {
            assert!(tokio::time::Instant::now() < deadline, "timed out: {msg}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    static QUEUE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn test_backend(store: Arc<GateStore>) -> Backend {
        crate::tests::isolate_paths();
        let s = store.clone();
        let b = Backend::start_for_tests(move |_, _| vec![s]).expect("backend");
        {
            let mut q = b.downloads.lock();
            q.active.clear();
            q.finished.clear();
            q.paused = false;
            q.save();
        }
        b
    }

    fn cleanup_backend(b: &Backend) {
        b.settings.update_app(|s| s.max_concurrent_downloads = 2);
        let mut q = b.downloads.lock();
        q.active.clear();
        q.finished.clear();
        q.paused = false;
        q.save();
    }

    #[test]
    fn concurrent_two_slots_with_three_queued_and_independent_controls() {
        let _guard = QUEUE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = GateStore::new(Runner::Gog);
        let b = test_backend(store.clone());
        let id = |app: &str| GameId::new(Runner::Gog, app);
        b.rt.block_on(async {
            assert!(b.wait_until_stores_ready(Duration::from_secs(5)).await);
            b.settings.update_app(|s| s.max_concurrent_downloads = 2);

            for app in ["conc-a", "conc-b", "conc-c", "conc-d"] {
                b.enqueue_install(id(app), app.into(), InstallRequest::default(), 0);
            }
            store.wait_started("conc-a").await;
            store.wait_started("conc-b").await;
            wait_for_cond(|| b.downloads().running_count() == 2, "two running").await;

            let snap = b.downloads();
            assert_eq!(store.max_in_flight.load(Ordering::SeqCst), 2);
            assert_eq!(snap.queue_place(&id("conc-a")), None);
            assert_eq!(snap.queue_place(&id("conc-b")), None);
            assert_eq!(snap.queue_place(&id("conc-c")), Some(1));
            assert_eq!(snap.queue_place(&id("conc-d")), Some(2));

            // Prioritize D without cancelling A or B.
            b.prioritize_download(&id("conc-d"));
            let snap = b.downloads();
            assert_eq!(snap.running_count(), 2);
            assert_eq!(snap.queue_place(&id("conc-d")), Some(1));
            assert_eq!(snap.queue_place(&id("conc-c")), Some(2));

            // Pause ONLY A: B keeps running, D starts in the freed slot.
            b.pause_download(&id("conc-a"));
            store.wait_started("conc-d").await;
            wait_for_cond(
                || {
                    let s = b.downloads();
                    s.active.iter().any(|i| {
                        i.id == id("conc-a") && i.state == DownloadState::Paused && i.user_paused
                    }) && s.running_count() == 2
                },
                "a paused and d running",
            )
            .await;

            // Same-game repair/uninstall guard refuses while queued/running.
            assert!(b.repair(&id("conc-b")).await.is_err());

            // Cancel ONLY B: D keeps running uninterrupted.
            b.cancel_download(&id("conc-b"), true);
            store.wait_started("conc-c").await;
            wait_for_cond(
                || {
                    b.downloads()
                        .finished
                        .iter()
                        .any(|i| i.id == id("conc-b") && i.state == DownloadState::Canceled)
                },
                "b canceled",
            )
            .await;
            assert!(b.downloads().running().any(|i| i.id == id("conc-d")));

            // Finish C and D, then resume A.
            store.release("conc-c");
            store.release("conc-d");
            wait_for_cond(|| b.downloads().running_count() == 0, "c and d done").await;
            store.started_flags.lock().insert("conc-a".into(), false);
            b.resume_download(&id("conc-a"));
            store.wait_started("conc-a").await;
            store.release("conc-a");
            wait_for_cond(|| b.downloads().active.is_empty(), "all finished").await;
            assert_eq!(store.max_in_flight.load(Ordering::SeqCst), 2);
        });
        cleanup_backend(&b);
    }

    #[test]
    fn simultaneous_start_disk_admission_rejects_second_without_failing_first() {
        let _guard = QUEUE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = GateStore::new(Runner::Gog);
        let b = test_backend(store.clone());
        let id = |app: &str| GameId::new(Runner::Gog, app);
        let gib = 1024u64 * 1024 * 1024;
        b.rt.block_on(async {
            assert!(b.wait_until_stores_ready(Duration::from_secs(5)).await);
            b.settings.update_app(|s| s.max_concurrent_downloads = 2);
            b.pause_downloads();
            // Inject deterministic 120 GiB free space on `/mnt/disk0`.
            b.downloads.lock().disk_probe = Some(Arc::new(move |p| {
                if p.starts_with("/mnt/disk0") {
                    Some(("disk0".to_string(), Some(120 * gib), Some(500 * gib)))
                } else {
                    None
                }
            }));

            let req = |sub: &str| InstallRequest {
                path: PathBuf::from(format!("/mnt/disk0/{sub}")),
                ..Default::default()
            };
            // Queue A (80 GiB), B (60 GiB), C (30 GiB) on the same 120 GiB mount.
            b.enqueue_install(id("disk-a"), "A".into(), req("a"), 80 * gib);
            b.enqueue_install(id("disk-b"), "B".into(), req("b"), 60 * gib);
            b.enqueue_install(id("disk-c"), "C".into(), req("c"), 30 * gib);
            b.resume_downloads();

            store.wait_started("disk-a").await;
            store.wait_started("disk-c").await;
            wait_for_cond(
                || {
                    let s = b.downloads();
                    s.finished
                        .iter()
                        .any(|i| i.id == id("disk-b") && i.state == DownloadState::Failed)
                        && s.running().any(|i| i.id == id("disk-a"))
                        && s.running().any(|i| i.id == id("disk-c"))
                },
                "a and c admitted while b fails space admission",
            )
            .await;

            store.release("disk-a");
            store.release("disk-c");
            wait_for_cond(|| b.downloads().active.is_empty(), "a and c done").await;
        });
        cleanup_backend(&b);
    }

    #[test]
    fn live_concurrency_setting_change_wakes_and_drains() {
        let _guard = QUEUE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = GateStore::new(Runner::Gog);
        let b = test_backend(store.clone());
        let id = |app: &str| GameId::new(Runner::Gog, app);
        b.rt.block_on(async {
            assert!(b.wait_until_stores_ready(Duration::from_secs(5)).await);
            b.settings.update_app(|s| s.max_concurrent_downloads = 1);
            for app in ["live-a", "live-b", "live-c", "live-d"] {
                b.enqueue_install(id(app), app.into(), InstallRequest::default(), 0);
            }
            store.wait_started("live-a").await;
            tokio::time::sleep(Duration::from_millis(60)).await;
            assert_eq!(b.downloads().running_count(), 1);
            assert_eq!(store.max_in_flight.load(Ordering::SeqCst), 1);

            // Increasing the cap live wakes the worker via SettingsWatcher and
            // starts B and C without requeuing.
            b.settings.update_app(|s| s.max_concurrent_downloads = 3);
            store.wait_started("live-b").await;
            store.wait_started("live-c").await;
            wait_for_cond(|| b.downloads().running_count() == 3, "scaled up to 3").await;

            // Lowering the cap live to 1 lets A/B/C keep running without
            // cancelling them, and holds D until in-flight drops below 1.
            b.settings.update_app(|s| s.max_concurrent_downloads = 1);
            tokio::time::sleep(Duration::from_millis(40)).await;
            assert_eq!(b.downloads().running_count(), 3);
            store.release("live-a");
            wait_for_cond(|| b.downloads().running_count() == 2, "a drained").await;
            tokio::time::sleep(Duration::from_millis(40)).await;
            assert!(
                !b.downloads().running().any(|i| i.id == id("live-d")),
                "d must wait while 2 downloads are still draining under cap 1"
            );

            store.release("live-b");
            store.release("live-c");
            store.wait_started("live-d").await;
            store.release("live-d");
            wait_for_cond(|| b.downloads().active.is_empty(), "all drained").await;
        });
        cleanup_backend(&b);
    }
}

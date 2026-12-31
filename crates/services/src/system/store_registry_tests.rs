use std::collections::HashSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use irori_core::{
    ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store, StoreCapabilities, StoreDescriptor,
    StoreIconHint, SyncDirection, UpdateRequest, UserInfo, async_trait,
};
use irori_settings_schema::{LaunchRequest, OpContext};
use tokio::sync::Notify;

use super::*;
use crate::games::SessionEnd;
use crate::{DownloadState, MultiAccountStore, RunningGame, UserData};

struct MockExtStore {
    runner: Runner,
    display_name: String,
    init_calls: AtomicUsize,
    install_started: Arc<Notify>,
    install_started_count: AtomicUsize,
    install_release: Arc<Notify>,
    install_finished: Arc<AtomicBool>,
    install_finished_count: AtomicUsize,
    after_exit_calls: AtomicUsize,
    sync_saves_calls: AtomicUsize,
    cloud_saves: bool,
    games: Vec<Arc<GameInfo>>,
}

impl MockExtStore {
    fn new(ext_id: &str) -> Arc<Self> {
        Arc::new(Self {
            runner: Runner::extension(ext_id).expect("valid ext id"),
            display_name: format!("Ext {ext_id}"),
            init_calls: AtomicUsize::new(0),
            install_started: Arc::new(Notify::new()),
            install_started_count: AtomicUsize::new(0),
            install_release: Arc::new(Notify::new()),
            install_finished: Arc::new(AtomicBool::new(false)),
            install_finished_count: AtomicUsize::new(0),
            after_exit_calls: AtomicUsize::new(0),
            sync_saves_calls: AtomicUsize::new(0),
            cloud_saves: false,
            games: Vec::new(),
        })
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for MockExtStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }

    fn descriptor(&self) -> StoreDescriptor {
        StoreDescriptor {
            runner: self.runner.clone(),
            display_name: self.display_name.clone(),
            short_name: "Ext".into(),
            icon: StoreIconHint::Named("puzzle".into()),
            capabilities: StoreCapabilities {
                manages_installs: true,
                read_only: false,
                has_client: false,
                has_account: true,
                optional_account: false,
                multi_account: false,
                refreshes_offline: false,
                auto_group_copies: true,
                cloud_saves: self.cloud_saves,
                executable_picker: false,
                store_prepare: false,
            },
        }
    }

    fn manages_installs(&self) -> bool {
        true
    }

    fn supports_cloud_saves(&self) -> bool {
        self.cloud_saves
    }

    async fn init(&self) -> Result<()> {
        self.init_calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn user(&self) -> Option<UserInfo> {
        None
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
        self.games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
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

    async fn install(&self, _: &str, _: &InstallRequest, ctx: OpContext) -> Result<Outcome> {
        self.install_started_count.fetch_add(1, Ordering::SeqCst);
        self.install_started.notify_waiters();
        tokio::select! {
            _ = ctx.cancel.cancelled() => {
                // Simulate cleanup delay so unregister_store must actually await completion.
                tokio::time::sleep(Duration::from_millis(40)).await;
                self.install_finished_count.fetch_add(1, Ordering::SeqCst);
                self.install_finished.store(true, Ordering::SeqCst);
                Ok(Outcome::Abort)
            }
            _ = self.install_release.notified() => {
                self.install_finished_count.fetch_add(1, Ordering::SeqCst);
                self.install_finished.store(true, Ordering::SeqCst);
                Ok(Outcome::Done)
            }
        }
    }

    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        Ok(Outcome::Done)
    }

    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        Ok(Outcome::Done)
    }

    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        Ok(())
    }

    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        Ok(())
    }

    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        Ok(())
    }

    async fn default_save_path(&self, _: &str, _: Option<&Path>) -> Result<String> {
        Ok("/tmp/ext-saves".into())
    }

    async fn sync_saves(&self, _: &str, _: SyncDirection, _: &str, _: OpContext) -> Result<String> {
        self.sync_saves_calls.fetch_add(1, Ordering::SeqCst);
        Ok("ok".into())
    }

    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("unused")
    }

    async fn after_exit(&self, _: &str, _: u64) -> Result<()> {
        self.after_exit_calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn multi_account_store_delegates_descriptor_with_multi_account_true() {
    let dir = tempfile::tempdir().unwrap();
    let main = MockExtStore::new("community.multi");
    assert!(!main.descriptor().capabilities.multi_account);

    let bus = irori_core::EventBus::new();
    let wrapped = MultiAccountStore::with_roots(
        main.clone(),
        bus,
        Arc::new(|_| MockExtStore::new("community.multi")),
        dir.path().join("cfg"),
        dir.path().join("cache"),
    );

    let desc = wrapped.descriptor();
    assert_eq!(desc.runner, main.runner());
    assert_eq!(desc.display_name, "Ext community.multi");
    assert_eq!(desc.icon, StoreIconHint::Named("puzzle".into()));
    assert!(desc.capabilities.multi_account);
    assert!(desc.capabilities.manages_installs);
}

#[test]
fn download_worker_pauses_not_fails_suppressed_and_pending_consent_extensions() {
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    backend.rt.block_on(async {
        assert!(
            backend
                .wait_until_stores_ready(Duration::from_secs(5))
                .await
        );

        let reg = backend.stores_registry();
        let ext_pending = Runner::extension("community.pending").unwrap();
        let ext_suppressed = Runner::extension("community.suppressed").unwrap();

        // 1. PendingConsent: item stays Paused in active queue, never Failed.
        reg.set_pending_consent("community.pending", true);
        let pending_id = GameId::new(ext_pending.clone(), "game1");
        backend.enqueue_install(
            pending_id.clone(),
            "Pending Game".into(),
            Default::default(),
            10,
        );
        tokio::time::sleep(Duration::from_millis(60)).await;
        let snap = backend.downloads();
        assert_eq!(
            snap.finished.len(),
            0,
            "pending extension download must never fail"
        );
        let item = snap
            .active
            .iter()
            .find(|i| i.id == pending_id)
            .expect("still active");
        assert_eq!(item.state, DownloadState::Paused);

        // 2. Suppressed (--safe-mode): item stays Paused, never Failed.
        backend.ext_host.set_suppressed(true);
        let sup_id = GameId::new(ext_suppressed, "game2");
        backend.enqueue_install(
            sup_id.clone(),
            "Suppressed Game".into(),
            Default::default(),
            10,
        );
        tokio::time::sleep(Duration::from_millis(60)).await;
        let snap = backend.downloads();
        assert_eq!(
            snap.finished.len(),
            0,
            "suppressed extension download must never fail"
        );
        let item = snap
            .active
            .iter()
            .find(|i| i.id == sup_id)
            .expect("still active");
        assert_eq!(item.state, DownloadState::Paused);

        // Clean up active queue so other tests in process do not observe leftover items.
        backend.cancel_download(&pending_id, true);
        backend.cancel_download(&sup_id, true);
    });
}

#[test]
fn unregister_store_defers_while_running_and_cancels_and_awaits_active_downloads() {
    crate::tests::isolate_paths();
    let store = MockExtStore::new("community.dltest");
    let runner = store.runner();
    let store_clone = store.clone();
    let backend = Backend::start_for_tests(move |_, _| vec![store_clone]).unwrap();

    backend.rt.block_on(async {
        assert!(
            backend
                .wait_until_stores_ready(Duration::from_secs(5))
                .await
        );
        assert_eq!(store.init_calls.load(Ordering::SeqCst), 1);

        let reg = backend.stores_registry();
        let running_id = GameId::new(runner.clone(), "playing");

        // 1. Refuse/defer while a game for this store is in `self.running`.
        backend.running.lock().insert(
            running_id.clone(),
            RunningGame {
                pid: 4242,
                started: Instant::now(),
                stopping: false,
                watch: None,
                sandbox: None,
                sandbox_job: None,
                elevated: false,
                handoff: None,
                wine_prefix: None,
                background: Default::default(),
                auto_play_revert: None,
            },
        );
        let deferred = reg.unregister_store(&runner).await.unwrap();
        assert_eq!(
            deferred,
            UnregisterStoreResult::DeferredRunningGames(vec![running_id.clone()])
        );
        assert!(
            backend.store(&runner).is_some(),
            "store must remain registered"
        );
        backend.running.lock().remove(&running_id);

        // 2. Cancel and await active download before removing store from map.
        let dl_id = GameId::new(runner.clone(), "downloading");
        let started = store.install_started.notified();
        backend.enqueue_install(
            dl_id.clone(),
            "Downloading Game".into(),
            Default::default(),
            100,
        );
        tokio::time::timeout(Duration::from_secs(5), started)
            .await
            .expect("download started");
        assert!(!store.install_finished.load(Ordering::SeqCst));

        let result = reg.unregister_store(&runner).await.unwrap();
        assert_eq!(result, UnregisterStoreResult::Unregistered);
        assert!(
            store.install_finished.load(Ordering::SeqCst),
            "unregister_store must await download cancellation before removing store"
        );
        assert!(backend.store(&runner).is_none());
    });
}

#[test]
fn unregister_store_cancels_and_awaits_multiple_concurrent_downloads() {
    crate::tests::isolate_paths();
    let store = MockExtStore::new("community.dlmulti");
    let runner = store.runner();
    let store_clone = store.clone();
    let backend = Backend::start_for_tests(move |_, _| vec![store_clone]).unwrap();

    backend.rt.block_on(async {
        assert!(
            backend
                .wait_until_stores_ready(Duration::from_secs(5))
                .await
        );
        backend
            .settings
            .update_app(|s| s.max_concurrent_downloads = 2);
        backend.enqueue_install(
            GameId::new(runner.clone(), "dl1"),
            "Download 1".into(),
            Default::default(),
            100,
        );
        backend.enqueue_install(
            GameId::new(runner.clone(), "dl2"),
            "Download 2".into(),
            Default::default(),
            100,
        );
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while store.install_started_count.load(Ordering::SeqCst) < 2 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "both concurrent downloads should start"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(store.install_finished_count.load(Ordering::SeqCst), 0);

        let result = backend
            .stores_registry()
            .unregister_store(&runner)
            .await
            .unwrap();
        assert_eq!(result, UnregisterStoreResult::Unregistered);
        assert_eq!(
            store.install_finished_count.load(Ordering::SeqCst),
            2,
            "unregister_store must await all active downloads for the store"
        );
        assert!(backend.store(&runner).is_none());
    });
}

#[test]
fn finish_session_uses_retained_store_for_after_exit_and_cloud_saves_after_removal() {
    crate::tests::isolate_paths();
    let runner = Runner::extension("community.session").unwrap();
    let game_id = GameId::new(runner.clone(), "app1");
    let game = Arc::new(GameInfo {
        runner: Some(runner.clone()),
        app_name: "app1".into(),
        title: "Session Game".into(),
        is_installed: true,
        cloud_save_enabled: true,
        ..Default::default()
    });
    let store = Arc::new(MockExtStore {
        runner: runner.clone(),
        display_name: "Ext session".into(),
        init_calls: AtomicUsize::new(0),
        install_started: Arc::new(Notify::new()),
        install_started_count: AtomicUsize::new(0),
        install_release: Arc::new(Notify::new()),
        install_finished: Arc::new(AtomicBool::new(false)),
        install_finished_count: AtomicUsize::new(0),
        after_exit_calls: AtomicUsize::new(0),
        sync_saves_calls: AtomicUsize::new(0),
        cloud_saves: true,
        games: vec![game.clone()],
    });

    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    backend.rt.block_on(async {
        assert!(
            backend
                .wait_until_stores_ready(Duration::from_secs(5))
                .await
        );
        // Store is NOT in backend.stores (simulating reload/removal), yet retained in SessionEnd.
        assert!(backend.store(&runner).is_none());

        let mut settings = backend.settings.game(&game_id);
        settings.auto_sync_saves = true;
        settings.saves_path = "/tmp/ext-saves".into();

        backend
            .finish_session(SessionEnd {
                id: game_id.clone(),
                game: Some(game),
                store: Some(store.clone()),
                settings,
                started: Instant::now(),
                started_at: irori_core::util::now_rfc3339(),
                exit: None,
                mods: false,
                record_session: false,
                delegated_launch: false,
                log_file: std::path::PathBuf::from("/dev/null"),
            })
            .await;

        assert_eq!(store.after_exit_calls.load(Ordering::SeqCst), 1);
        assert_eq!(store.sync_saves_calls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn copies_respects_non_auto_group_and_breaks_extension_ties_by_runner_id() {
    let ext_b = Runner::extension("community.beta").unwrap();
    let ext_a = Runner::extension("community.alpha").unwrap();
    let ext_no_group = Runner::extension("community.custom").unwrap();
    let make = |runner: Runner, app: &str| {
        Arc::new(
            GameInfo {
                runner: Some(runner),
                app_name: app.into(),
                title: "Hades".into(),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let games = vec![
        make(ext_b.clone(), "b1"),
        make(ext_a.clone(), "a1"),
        make(ext_no_group.clone(), "c1"),
    ];
    let non_auto_group = HashSet::from([ext_no_group.clone()]);
    let grouped = crate::copies::group_with_enrichment(
        games,
        &UserData::default(),
        true,
        &[],
        &non_auto_group,
        &[],
    );
    // ext_a and ext_b auto-group together with ext_a leading (alphabetical runner.id()),
    // while ext_no_group remains separate.
    assert_eq!(grouped.entries.len(), 2);
    assert_eq!(grouped.groups.len(), 1);
    assert_eq!(
        grouped.groups[0]
            .iter()
            .map(GameId::key)
            .collect::<Vec<_>>(),
        vec!["ext.community.alpha:a1", "ext.community.beta:b1"]
    );
}

#[test]
fn running_wine_prefix_populates_from_launch_environment() {
    let mut settings = irori_settings_schema::GameSettings::default();
    settings.wine_version.name = "GE-Proton9-20".into();
    settings.wine_version.lib = Some("/opt/proton/lib64".into());
    settings.wine_version.lib32 = Some("/opt/proton/lib".into());
    settings.wine_version.wineserver = Some("/opt/proton/wineserver".into());

    assert!(
        crate::games::launch::running_wine_prefix_from(&Default::default(), &settings).is_none()
    );

    let env = irori_core::LaunchEnvironment {
        wine: Some(irori_core::WineLaunch {
            bin: PathBuf::from("/usr/bin/umu-run"),
            build_bin: PathBuf::from("/opt/proton/proton"),
            kind: irori_core::WineKind::Proton,
            prefix: PathBuf::from("/prefixes/ext-game"),
            uses_umu: true,
            proton_verb: "waitforexitandrun",
        }),
        ..Default::default()
    };
    let (wine, prefix) = crate::games::launch::running_wine_prefix_from(&env, &settings)
        .expect("wine_prefix populated for Wine/Proton launch");
    assert_eq!(wine.bin, "/opt/proton/proton");
    assert_eq!(wine.name, "GE-Proton9-20");
    assert_eq!(wine.kind, irori_core::WineKind::Proton);
    assert_eq!(wine.lib.as_deref(), Some("/opt/proton/lib64"));
    assert_eq!(wine.lib32.as_deref(), Some("/opt/proton/lib"));
    assert_eq!(wine.wineserver.as_deref(), Some("/opt/proton/wineserver"));
    assert_eq!(prefix, PathBuf::from("/prefixes/ext-game"));
}

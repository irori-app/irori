use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Result, bail};
use irori_core::{
    CommandSpec, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, InstalledInfo, LaunchPlan, LoginFlow, Outcome, PrepareMode, PrepareReport,
    PrepareStepOutcome, RemoveArgs, Runner, Store, UpdateRequest, UserInfo, async_trait,
};
use irori_settings_schema::{LaunchRequest, OpContext, PrepareRequest};
use tokio::sync::Notify;

use crate::Backend;

struct PrepareTestStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
    prepared: AtomicBool,
    prepare_calls: AtomicUsize,
    launch_calls: AtomicUsize,
    hold_prepare: Option<Arc<Notify>>,
    prepare_started: Arc<Notify>,
}

impl PrepareTestStore {
    fn new(runner: Runner, games: Vec<Arc<GameInfo>>) -> Self {
        Self {
            runner,
            games,
            prepared: AtomicBool::new(false),
            prepare_calls: AtomicUsize::new(0),
            launch_calls: AtomicUsize::new(0),
            hold_prepare: None,
            prepare_started: Arc::new(Notify::new()),
        }
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for PrepareTestStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo::default())
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("not supported")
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
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        Ok(Outcome::Done)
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
    async fn needs_prepare(&self, _app_name: &str, _prefix: Option<&Path>) -> bool {
        !self.prepared.load(Ordering::SeqCst)
    }
    async fn prepare(
        &self,
        _app_name: &str,
        request: &PrepareRequest,
        _ctx: OpContext,
    ) -> Result<PrepareReport> {
        self.prepare_calls.fetch_add(1, Ordering::SeqCst);
        self.prepare_started.notify_one();
        if let Some(gate) = &self.hold_prepare {
            gate.notified().await;
        }
        self.prepared.store(true, Ordering::SeqCst);
        let mut report = PrepareReport {
            steps: Vec::new(),
            log_file: Some(request.log_file.clone()),
        };
        report.push("Visual C++ 2015-2022", PrepareStepOutcome::Installed);
        Ok(report)
    }
    async fn launch(
        &self,
        _app_name: &str,
        _request: &LaunchRequest,
        _ctx: OpContext,
    ) -> Result<LaunchPlan> {
        self.launch_calls.fetch_add(1, Ordering::SeqCst);
        let command = if cfg!(windows) {
            CommandSpec::new("cmd").args(["/C", "exit 0"])
        } else {
            CommandSpec::new("true")
        };
        Ok(LaunchPlan {
            command,
            track_wineserver: false,
            watch: None,
        })
    }
}

fn native_game(runner: Runner, app_name: &str, dir: &Path) -> Arc<GameInfo> {
    let platform = if cfg!(target_os = "macos") {
        InstallPlatform::Mac
    } else if cfg!(windows) {
        InstallPlatform::Windows
    } else {
        InstallPlatform::Linux
    };
    Arc::new(GameInfo {
        app_name: app_name.into(),
        runner: Some(runner),
        title: format!("Game {app_name}"),
        is_installed: true,
        install: Some(InstalledInfo {
            install_path: dir.to_string_lossy().into_owned(),
            platform,
            ..Default::default()
        }),
        ..Default::default()
    })
}

fn windows_game(runner: Runner, app_name: &str, dir: &Path) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        app_name: app_name.into(),
        runner: Some(runner),
        title: format!("Win {app_name}"),
        is_installed: true,
        install: Some(InstalledInfo {
            install_path: dir.to_string_lossy().into_owned(),
            platform: InstallPlatform::Windows,
            ..Default::default()
        }),
        ..Default::default()
    })
}

#[test]
fn prepare_game_runs_store_prepare_without_launching_and_updates_needs_prepare() {
    crate::tests::isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let game = native_game(Runner::Gog, "prep-app", dir.path());
    let store = Arc::new(PrepareTestStore::new(Runner::Gog, vec![game]));
    let dyn_store: irori_settings_schema::DynStore = store.clone();
    let backend = Backend::start_for_tests(move |_, _| vec![dyn_store]).unwrap();
    let id = GameId::new(Runner::Gog, "prep-app");

    backend.runtime().block_on(async {
        backend.rebuild_library();
        assert!(backend.needs_prepare(&id).await);
        let report = backend
            .prepare_game(&id, PrepareMode::Interactive)
            .await
            .unwrap();
        assert!(!report.has_failures());
        assert_eq!(report.steps.len(), 1);
        assert_eq!(report.steps[0].label, "Visual C++ 2015-2022");
        assert_eq!(store.prepare_calls.load(Ordering::SeqCst), 1);
        assert_eq!(store.launch_calls.load(Ordering::SeqCst), 0);
        assert!(!backend.needs_prepare(&id).await);
        assert_eq!(backend.last_prepare_report(&id), Some(report));
    });
}

#[test]
fn launch_waits_for_active_prepare_then_starts_automatically() {
    crate::tests::isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let game = native_game(Runner::Gog, "wait-app", dir.path());
    let gate = Arc::new(Notify::new());
    let mut s = PrepareTestStore::new(Runner::Gog, vec![game]);
    s.hold_prepare = Some(gate.clone());
    let started = s.prepare_started.clone();
    let store = Arc::new(s);
    let dyn_store: irori_settings_schema::DynStore = store.clone();
    let backend = Backend::start_for_tests(move |_, _| vec![dyn_store]).unwrap();
    let id = GameId::new(Runner::Gog, "wait-app");

    backend.runtime().block_on(async {
        backend.rebuild_library();
        let b1 = backend.clone();
        let id1 = id.clone();
        let prep_task =
            tokio::spawn(async move { b1.prepare_game(&id1, PrepareMode::Interactive).await });
        started.notified().await;
        assert!(backend.is_preparing(&id));

        let b2 = backend.clone();
        let id2 = id.clone();
        let launch_task = tokio::spawn(async move { b2.launch(&id2, None, Vec::new()).await });
        tokio::task::yield_now().await;
        assert_eq!(store.launch_calls.load(Ordering::SeqCst), 0);

        gate.notify_one();
        prep_task.await.unwrap().unwrap();
        launch_task.await.unwrap().unwrap();
        assert_eq!(store.prepare_calls.load(Ordering::SeqCst), 1);
        assert_eq!(store.launch_calls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn first_launch_offer_persists_after_crash_and_clears_after_clean_run() {
    crate::tests::isolate_paths();
    crate::sessions::load_stats();
    let dir = tempfile::tempdir().unwrap();
    let game = windows_game(Runner::Gog, "offer-app", dir.path());
    let store = Arc::new(PrepareTestStore::new(Runner::Gog, vec![game]));
    let dyn_store: irori_settings_schema::DynStore = store.clone();
    let backend = Backend::start_for_tests(move |_, _| vec![dyn_store]).unwrap();
    let id = GameId::new(Runner::Gog, "offer-app");

    backend.runtime().block_on(async {
        backend.rebuild_library();

        // Fresh Windows install: offers first-launch prepare.
        let initial = backend.first_launch_offer(&id).await;
        assert!(initial.should_prompt);
        assert!(!initial.after_crash);

        // Even if the store marks itself prepared, a crashed first launch keeps
        // offering first-launch setup.
        store.prepared.store(true, Ordering::SeqCst);
        crate::sessions::append(&crate::sessions::Session {
            game: id.key(),
            started: "2026-12-03T05:00:00Z".into(),
            seconds: 2,
            crashed: true,
            exit_code: Some(1),
            ..Default::default()
        })
        .unwrap();
        let after_crash = backend.first_launch_offer(&id).await;
        assert!(after_crash.should_prompt);
        assert!(after_crash.after_crash);

        // Once the game completes one clean (non-crashed) session, never prompt again.
        crate::sessions::append(&crate::sessions::Session {
            game: id.key(),
            started: "2026-12-03T05:05:00Z".into(),
            seconds: 120,
            ..Default::default()
        })
        .unwrap();
        let after_clean = backend.first_launch_offer(&id).await;
        assert!(!after_clean.should_prompt);
    });
}

#[cfg(unix)]
#[test]
fn create_game_prefix_initializes_uninstalled_game_and_rejects_busy() {
    use irori_core::{CancellationToken, StatusKind, WineKind};
    use irori_settings_schema::WineInstallation;
    use std::os::unix::fs::PermissionsExt as _;

    crate::tests::isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let wine_bin = dir.path().join("wine");
    let wineserver_bin = dir.path().join("wineserver");
    std::fs::write(
        &wine_bin,
        b"#!/bin/sh\nmkdir -p \"$WINEPREFIX/drive_c\" \"$WINEPREFIX/dosdevices\"\ntouch \"$WINEPREFIX/system.reg\" \"$WINEPREFIX/user.reg\" \"$WINEPREFIX/userdef.reg\"\nexit 0\n",
    )
    .unwrap();
    std::fs::write(&wineserver_bin, b"#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&wine_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&wineserver_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    let uninstalled = Arc::new(
        GameInfo {
            runner: Some(Runner::Itch),
            app_name: "grimoire-pre".into(),
            title: "Grimoire Pre".into(),
            is_installed: false,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            ..Default::default()
        }
        .finalize(),
    );
    let store = Arc::new(PrepareTestStore::new(Runner::Itch, vec![uninstalled]));
    let dyn_store: irori_settings_schema::DynStore = store.clone();
    let backend = Backend::start_for_tests(move |_, _| vec![dyn_store]).unwrap();
    let id = GameId::new(Runner::Itch, "grimoire-pre");
    let prefix = dir.path().join("grimoire-prefix");

    backend.runtime().block_on(async {
        backend.rebuild_library();
        let wine = WineInstallation {
            bin: wine_bin.to_string_lossy().into_owned(),
            name: "Test Wine".into(),
            wineserver: Some(wineserver_bin.to_string_lossy().into_owned()),
            kind: WineKind::Wine,
            ..Default::default()
        };
        backend.settings.set_game_value(
            &id,
            "wineVersion",
            Some(serde_json::to_value(&wine).unwrap()),
        );
        backend.settings.set_game_value(
            &id,
            "winePrefix",
            Some(serde_json::Value::String(
                prefix.to_string_lossy().into_owned(),
            )),
        );

        let first = backend
            .create_game_prefix(&id, CancellationToken::new())
            .await
            .unwrap();
        assert!(first.newly_initialized);
        assert_eq!(first.prefix, prefix);
        assert!(prefix.join("system.reg").is_file());

        let second = backend
            .create_game_prefix(&id, CancellationToken::new())
            .await
            .unwrap();
        assert!(!second.newly_initialized);

        let _busy = backend.statuses.guard(&id, StatusKind::Installing);
        let err = backend
            .create_game_prefix(&id, CancellationToken::new())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("in progress"), "{err:#}");
    });
}

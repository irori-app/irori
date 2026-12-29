//! Backend behaviour across stores, over an in-memory store.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};

use anyhow::{Result, bail};
use irori_core::{
    Event, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, Paths, RemoveArgs, Runner,
    SessionExpired, Store, UpdateRequest, UserInfo, async_trait,
};

use crate::Backend;

/// Keep every file the backend writes in a private temporary directory.
///
/// Panics when another test has already resolved the real folders: the
/// tests would otherwise write to the user's own library and settings.
pub(crate) fn isolate_paths() {
    static ONCE: Once = Once::new();
    let root = std::env::temp_dir().join(format!("irori-services-{}", std::process::id()));
    ONCE.call_once(|| {
        let _ = irori_core::fs_guard::remove_dir_all(&root);
        Paths::init(Paths::under(&root));
    });
    assert!(
        Paths::get().config.starts_with(&root),
        "a test used Irori's folders before isolate_paths(); call it first there"
    );
}

/// A GOG-like store whose saved login can be refused and whose games can
/// have updates.
#[derive(Default)]
struct LoginStore {
    refused: AtomicBool,
    updates: parking_lot::Mutex<Vec<String>>,
    /// The games removed, and whether their files went too.
    removed: parking_lot::Mutex<Vec<(String, bool)>>,
}

#[async_trait]
impl Store for LoginStore {
    fn runner(&self) -> Runner {
        Runner::Gog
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
        if self.refused.load(Ordering::SeqCst) {
            return Err(anyhow::Error::new(SessionExpired::new(
                Runner::Gog,
                "GOG refused the login (401)",
            ))
            .context("Could not refresh the GOG library"));
        }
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
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(self.updates.lock().clone())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, app: &str, args: RemoveArgs) -> Result<()> {
        self.removed
            .lock()
            .push((app.to_string(), args.delete_files));
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

#[test]
fn working_offline_refreshes_only_stores_that_read_this_computer() {
    use irori_core::net::NetworkMode;
    assert_eq!(crate::decided_online(NetworkMode::Offline), Some(false));
    assert_eq!(crate::decided_online(NetworkMode::Online), Some(true));
    assert_eq!(crate::decided_online(NetworkMode::Auto), None);
    for runner in [
        Runner::Steam,
        Runner::Launchers,
        Runner::Emulation,
        Runner::Sideload,
    ] {
        assert!(
            irori_core::StoreDescriptor::native(
                runner.clone(),
                runner.manages_installs(),
                false,
                false,
                false
            )
            .capabilities
            .refreshes_offline,
            "{runner}"
        );
    }
    for runner in [
        Runner::Legendary,
        Runner::Gog,
        Runner::Nile,
        Runner::Zoom,
        Runner::Itch,
        Runner::Xbox,
        Runner::BattleNet,
    ] {
        assert!(
            !irori_core::StoreDescriptor::native(
                runner.clone(),
                runner.manages_installs(),
                false,
                false,
                false
            )
            .capabilities
            .refreshes_offline,
            "{runner}"
        );
    }
}

#[test]
fn canceling_a_stopped_install_deletes_what_it_downloaded() {
    isolate_paths();
    let store = Arc::new(LoginStore::default());
    let dyn_store: irori_core::DynStore = store.clone();
    let b = Backend::start_headless(move |_, _| vec![dyn_store]).unwrap();
    // Paused, so the items wait as a paused download (or one a restart left
    // queued) does, with whatever it wrote already on disk.
    b.pause_downloads();
    let install = |app: &str| {
        let id = irori_core::GameId::new(Runner::Gog, app);
        b.enqueue_install(id.clone(), app.into(), InstallRequest::default(), 0);
        id
    };
    let (kept, deleted) = (install("kept"), install("deleted"));
    b.enqueue_update(
        irori_core::GameId::new(Runner::Gog, "updated"),
        "updated".into(),
        UpdateRequest::default(),
    );
    b.cancel_download(&kept, true);
    b.cancel_download(&deleted, false);
    b.cancel_download(&irori_core::GameId::new(Runner::Gog, "updated"), false);
    let removed = b.runtime().block_on(async {
        for _ in 0..200 {
            if !store.removed.lock().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        store.removed.lock().clone()
    });
    assert_eq!(removed, [("deleted".to_string(), true)]);
    b.resume_downloads();
}

/// Title keys of the notices sent on `rx` so far.
fn notices(rx: &mut tokio::sync::broadcast::Receiver<Event>) -> Vec<&'static str> {
    let mut keys = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let Event::Notice(notice) = event
            && let Some(key) = notice.title_key
        {
            keys.push(key);
        }
    }
    keys
}

#[test]
fn asks_once_to_log_in_again_and_forgets_after_a_good_refresh() {
    isolate_paths();
    let store = Arc::new(LoginStore::default());
    let dyn_store: irori_core::DynStore = store.clone();
    let b = Backend::start_headless(move |_, _| vec![dyn_store]).unwrap();
    let mut rx = b.subscribe();

    store.refused.store(true, Ordering::SeqCst);
    for _ in 0..2 {
        let e = b
            .runtime()
            .block_on(b.refresh_store(&Runner::Gog, false))
            .unwrap_err();
        assert!(SessionExpired::of(&e).is_some());
    }
    assert_eq!(
        b.expired_logins().get(&Runner::Gog).map(String::as_str),
        Some("GOG refused the login (401)")
    );
    assert_eq!(
        notices(&mut rx),
        ["shell.notice.login_expired"],
        "told once, not on every refresh"
    );

    store.refused.store(false, Ordering::SeqCst);
    b.runtime()
        .block_on(b.refresh_store(&Runner::Gog, false))
        .unwrap();
    assert!(b.expired_logins().is_empty());
}

#[test]
fn tells_about_updates_released_while_running() {
    isolate_paths();
    let store = Arc::new(LoginStore::default());
    let dyn_store: irori_core::DynStore = store.clone();
    let b = Backend::start_headless(move |_, _| vec![dyn_store]).unwrap();
    let rt = b.runtime();
    // The first check of a session only fills the badges.
    *store.updates.lock() = vec!["a".into()];
    rt.block_on(b.refresh_updates());
    let mut rx = b.subscribe();
    rt.block_on(b.refresh_updates());
    assert!(notices(&mut rx).is_empty(), "nothing new");
    *store.updates.lock() = vec!["a".into(), "b".into()];
    rt.block_on(b.refresh_updates());
    assert_eq!(notices(&mut rx), ["shell.notice.update_available"]);
    *store.updates.lock() = vec!["a".into(), "b".into(), "c".into(), "d".into()];
    rt.block_on(b.refresh_updates());
    assert_eq!(notices(&mut rx), ["shell.notice.updates_available"]);
}

struct LoggedOutUpdateStore {
    runner: Runner,
    updates: Vec<String>,
    calls: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl Store for LoggedOutUpdateStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
    }
    fn login_flow(&self) -> LoginFlow {
        if self.runner.has_account() || self.runner.has_optional_account() {
            LoginFlow::InApp
        } else {
            LoginFlow::None
        }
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
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.updates.clone())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

#[test]
fn refresh_updates_includes_accountless_managed_stores_and_skips_logged_out_accounts() {
    isolate_paths();
    let recomp = Arc::new(LoggedOutUpdateStore {
        runner: Runner::Recomp,
        updates: vec!["babel-recomp-companion".into()],
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let gog = Arc::new(LoggedOutUpdateStore {
        runner: Runner::Gog,
        updates: vec!["gog-game".into()],
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let steam = Arc::new(LoggedOutUpdateStore {
        runner: Runner::Steam,
        updates: vec!["steam-game".into()],
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let launchers = Arc::new(LoggedOutUpdateStore {
        runner: Runner::Launchers,
        updates: vec!["launcher-game".into()],
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let stores: Vec<irori_core::DynStore> = vec![
        recomp.clone(),
        gog.clone(),
        steam.clone(),
        launchers.clone(),
    ];
    let b = Backend::start_headless(move |_, _| stores).unwrap();
    b.runtime().block_on(b.refresh_updates());

    assert_eq!(recomp.calls.load(Ordering::SeqCst), 1);
    assert_eq!(gog.calls.load(Ordering::SeqCst), 0);
    assert_eq!(steam.calls.load(Ordering::SeqCst), 0);
    assert_eq!(launchers.calls.load(Ordering::SeqCst), 0);
    let updates = b.updates();
    assert!(updates.contains(&irori_core::GameId::new(
        Runner::Recomp,
        "babel-recomp-companion"
    )));
    assert_eq!(updates.len(), 1);
}

#[test]
fn never_touches_files_of_games_steam_manages() {
    isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let id = irori_core::GameId::new(Runner::Steam, "620");
    let dir = tempfile::tempdir().unwrap();
    let rt = b.runtime();
    let refusals = [
        rt.block_on(b.move_install(&id, dir.path().to_path_buf())),
        rt.block_on(b.uninstall(&id, RemoveArgs::default())),
        rt.block_on(b.repair(&id)),
        rt.block_on(b.set_install_path(&id, dir.path())),
        rt.block_on(b.import(&id, dir.path(), InstallPlatform::Windows)),
    ];
    for result in refusals {
        let e = result.unwrap_err().to_string();
        assert!(e.contains("Steam installs, updates and removes"), "{e}");
    }
}

const MENU_SCRIPT: &str = r#"
name: Test Game
game_slug: test-game
version: Local
slug: test-game-local
runner: linux
script:
  game:
    exe: $GAMEDIR/lang.cfg
  installer:
  - input_menu:
      id: lang
      description: Choose the language
      options:
      - en: English
      - de: Deutsch
      preselect: en
  - write_file:
      file: $GAMEDIR/lang.cfg
      content: lang=$INPUT_lang
"#;

fn script_install(game_dir: &Path) -> crate::ScriptInstall {
    let script = irori_scripts::Script::parse(MENU_SCRIPT).unwrap();
    let ctx = crate::scripts::script_context(&Default::default(), &script, game_dir);
    let approvals = irori_scripts::Approvals::all(&irori_scripts::consent(&script, &ctx));
    crate::ScriptInstall {
        script: Arc::new(script),
        game_dir: game_dir.to_path_buf(),
        approvals,
        picked: Default::default(),
        source_url: Some("file:///scripts/test-game.yml".into()),
        resolution: None,
        sandbox: Default::default(),
    }
}

#[test]
fn script_installs_ask_the_ui_and_produce_a_library_entry() {
    use futures::StreamExt as _;
    isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let game_dir = tmp.path().join("test-game");
    let mut run = b.start_script_install(script_install(&game_dir));
    let rt = b.runtime();
    match rt.block_on(run.prompts.next()) {
        Some(crate::ScriptPrompt::Menu { request, reply }) => {
            assert_eq!(request.preselect.as_deref(), Some("en"));
            reply.send(Some("de".into())).unwrap();
        }
        other => panic!("expected the language menu, got {other:?}"),
    }
    let outcome = rt.block_on(run.result).unwrap().unwrap();
    assert_eq!(
        std::fs::read_to_string(game_dir.join("lang.cfg")).unwrap(),
        "lang=de"
    );
    let progress = run.progress.lock().clone();
    assert_eq!(progress.step.map(|s| (s.number, s.total)), Some((2, 2)));
    assert!(progress.wine.is_none(), "a Linux script uses no Wine");
    assert!(run.log_file.is_file());

    let game =
        crate::scripts::script_game(&outcome, &game_dir, None, None, Default::default()).unwrap();
    assert!(matches!(
        game.entry,
        crate::scripts::ScriptLibraryEntry::App { windows: false, .. }
    ));
    let record = game
        .settings
        .iter()
        .find(|(k, _)| *k == "iroriLutrisScript")
        .map(|(_, v)| v.clone())
        .unwrap();
    assert_eq!(record["slug"], "test-game");
    assert_eq!(record["sourceUrl"], "file:///scripts/test-game.yml");
}

#[test]
fn unanswered_script_questions_cancel_and_roll_back() {
    use futures::StreamExt as _;
    isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let game_dir = tmp.path().join("test-game");
    let mut run = b.start_script_install(script_install(&game_dir));
    let rt = b.runtime();
    // The window closed the question: its reply sender is dropped.
    drop(rt.block_on(run.prompts.next()));
    let e = rt.block_on(run.result).unwrap().unwrap_err();
    assert!(irori_runtime::is_cancelled(&e), "{e:#}");
    assert!(!game_dir.exists());
    assert!(run.progress.lock().rolling_back);
}

/// An added Linux game that runs a shell command.
#[cfg(unix)]
pub(crate) struct PlayStore {
    pub(crate) game: Arc<GameInfo>,
    pub(crate) command: irori_core::process::CommandSpec,
    /// Has cloud saves, and the cloud can't be reached.
    pub(crate) saves_fail: bool,
}

#[cfg(unix)]
#[async_trait]
impl Store for PlayStore {
    fn runner(&self) -> Runner {
        Runner::Sideload
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("no accounts")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        vec![self.game.clone()]
    }
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        (*self.game.app_name == *app).then(|| self.game.clone())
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
        bail!("added apps aren't installed")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("added apps aren't installed")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("added apps aren't updated")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("added apps aren't repaired")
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
    fn supports_cloud_saves(&self) -> bool {
        self.saves_fail
    }
    async fn default_save_path(&self, _: &str, prefix: Option<&Path>) -> Result<String> {
        // Inside the prefix, as Windows games' saves are.
        Ok(prefix.map_or_else(
            || "/saves".into(),
            |p| p.join("saves").display().to_string(),
        ))
    }
    async fn sync_saves(
        &self,
        _: &str,
        _: irori_core::SyncDirection,
        _: &str,
        _: OpContext,
    ) -> Result<String> {
        bail!("the cloud can't be reached")
    }
    async fn launch(&self, _: &str, request: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        Ok(LaunchPlan {
            command: self.command.clone().envs(request.environment.env.clone()),
            track_wineserver: false,
            watch: None,
        })
    }
}

#[cfg(target_os = "linux")]
#[test]
fn programs_alongside_start_and_stop_with_the_game() {
    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let marks = dir.path().join("marks");
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "programs-alongside".into(),
            title: "Programs Alongside".into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: dir.path().display().to_string(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_core::DynStore = Arc::new(PlayStore {
        game,
        command: irori_core::process::CommandSpec::new("sh").args(["-c", "sleep 2"]),
        saves_fail: false,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    // The first program writes its game's name and then lives on until it is
    // stopped; the second would start after the game is over.
    let programs = serde_json::json!([
        {
            "name": "Voice",
            "path": "sh",
            "args": format!("-c 'echo \"$IRORI_GAME_TITLE\" > {}; exec sleep 60'", marks.display()),
        },
        {"name": "Trainer", "path": "sh", "args": "-c true", "delaySeconds": 30},
    ]);
    b.settings
        .set_game_value(&id, "iroriLaunchPrograms", Some(programs));
    let mut rx = b.subscribe();
    b.runtime()
        .block_on(b.launch(&id, None, Vec::new()))
        .unwrap();
    let exited = b.runtime().block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            loop {
                if let Ok(Event::GameExited { id: e, .. }) = rx.recv().await
                    && e == id
                {
                    return;
                }
            }
        })
        .await
    });
    assert!(exited.is_ok(), "the game ended");
    assert_eq!(
        std::fs::read_to_string(&marks).unwrap().trim(),
        "Programs Alongside"
    );
    let log = std::fs::read_to_string(b.game_log(&id)).unwrap();
    assert!(log.contains("Starting Voice"), "{log}");
    assert!(log.contains("Stopping Voice: the game ended"), "{log}");
    assert!(
        log.contains("Not starting Trainer: the game ended first"),
        "{log}"
    );
}

/// A backend with one added game that runs `script` through `sh -c`.
#[cfg(unix)]
fn play(app: &str, script: &str) -> (Backend, irori_core::GameId) {
    play_with(app, script, false)
}

/// [`play`], with cloud saves that can't be reached when `saves_fail`.
#[cfg(unix)]
fn play_with(app: &str, script: &str, saves_fail: bool) -> (Backend, irori_core::GameId) {
    isolate_paths();
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: app.into(),
            title: app.into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: std::env::temp_dir().display().to_string(),
                platform: if cfg!(target_os = "macos") {
                    InstallPlatform::Mac
                } else {
                    InstallPlatform::Linux
                },
                ..Default::default()
            }),
            cloud_save_enabled: saves_fail,
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_core::DynStore = Arc::new(PlayStore {
        game,
        command: irori_core::process::CommandSpec::new("sh").args(["-c", script]),
        saves_fail,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    b.settings.set_game_value(
        &id,
        "iroriSandbox",
        Some(serde_json::to_value(irori_core::SandboxSettings::default()).unwrap()),
    );
    (b, id)
}

#[cfg(unix)]
#[test]
fn a_failed_save_download_stops_the_launch_until_the_user_plays_anyway() {
    let (b, id) = play_with("saves-unreachable", "exit 0", true);
    b.settings
        .set_game_value(&id, "autoSyncSaves", Some(serde_json::Value::Bool(true)));
    let e = b
        .runtime()
        .block_on(b.launch(&id, None, Vec::new()))
        .unwrap_err();
    let failed = irori_core::SaveDownloadFailed::of(&e).expect("a failed download");
    assert!(failed.reason.contains("can't be reached"), "{e:#}");
    assert!(!b.is_running(&id));

    let mut rx = b.subscribe();
    let params = crate::LaunchParams {
        skip_save_download: true,
        ..Default::default()
    };
    b.runtime().block_on(b.launch_with(&id, params)).unwrap();
    let ended = session_end(&b, &mut rx, &id, std::time::Duration::from_secs(15));
    assert!(ended.is_some(), "the game ran");
}

/// Heroic #5968: the force-upload question says when the save folder holds
/// no files, since the cloud saves are then deleted.
#[cfg(unix)]
#[test]
fn knows_when_a_forced_upload_deletes_cloud_saves() {
    let (b, id) = play_with("saves-empty-folder", "exit 0", true);
    let dir = tempfile::tempdir().unwrap();
    let saves = dir.path().join("saves");
    std::fs::create_dir_all(&saves).unwrap();
    b.settings.set_game_value(
        &id,
        "savesPath",
        Some(serde_json::Value::String(saves.display().to_string())),
    );
    let deletes = || {
        b.runtime()
            .block_on(b.forced_upload_deletes_cloud_saves(&id))
            .unwrap()
    };
    assert!(deletes());
    std::fs::write(saves.join("slot1.sav"), "x").unwrap();
    assert!(!deletes());
}

/// Heroic #6081: a save folder Irori worked out inside the game's prefix
/// follows the prefix when it changes; one the user chose stays.
#[cfg(unix)]
#[test]
fn a_found_save_folder_follows_the_prefix() {
    let (b, id) = play_with("saves-follow-prefix", "exit 0", true);
    let dir = tempfile::tempdir().unwrap();
    let prefix = |name: &str| dir.path().join(name);
    let set_prefix = |name: &str| {
        b.settings.set_game_value(
            &id,
            "winePrefix",
            Some(serde_json::Value::String(
                prefix(name).display().to_string(),
            )),
        );
    };
    let saves = || b.settings.game(&id).saves_path;
    let resolve = || {
        b.runtime()
            .block_on(b.forced_upload_deletes_cloud_saves(&id))
            .unwrap();
    };

    set_prefix("first");
    resolve();
    assert_eq!(saves(), prefix("first").join("saves").display().to_string());
    // Nothing changed: the found folder stays.
    assert!(!b.forget_stale_save_path(&id));

    set_prefix("second");
    resolve();
    assert_eq!(
        saves(),
        prefix("second").join("saves").display().to_string()
    );

    // A folder the user typed over the found one is theirs from then on.
    let own = dir.path().join("my saves").display().to_string();
    b.settings.set_game_value(
        &id,
        "savesPath",
        Some(serde_json::Value::String(own.clone())),
    );
    set_prefix("third");
    resolve();
    assert_eq!(saves(), own);
    assert!(b.settings.game(&id).saves_path_found.is_none());
}

/// Wait up to `limit` for `id`'s session to end; how long that took.
#[cfg(unix)]
fn session_end(
    b: &Backend,
    rx: &mut tokio::sync::broadcast::Receiver<Event>,
    id: &irori_core::GameId,
    limit: std::time::Duration,
) -> Option<std::time::Duration> {
    let started = std::time::Instant::now();
    b.runtime().block_on(async {
        tokio::time::timeout(limit, async {
            loop {
                if let Ok(Event::GameExited { id: e, .. }) = rx.recv().await
                    && e == *id
                {
                    return started.elapsed();
                }
            }
        })
        .await
        .ok()
    })
}

#[cfg(unix)]
#[test]
fn a_launcher_that_hands_over_keeps_the_session_until_the_game_ends() {
    // The launcher starts the "game" and exits at once, as crack and
    // publisher launchers do.
    let (b, id) = play("hand-over", "sleep 3 & exit 0");
    let mut rx = b.subscribe();
    b.runtime()
        .block_on(b.launch(&id, None, Vec::new()))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert!(b.is_running(&id), "the session outlives the launcher");
    let took = session_end(&b, &mut rx, &id, std::time::Duration::from_secs(15));
    assert!(took.is_some(), "the session ended with the game");
    let log = std::fs::read_to_string(b.game_log(&id)).unwrap();
    assert!(log.contains("left the game running"), "{log}");
}

#[cfg(unix)]
#[test]
fn stopping_ends_the_game_a_launcher_handed_over_to() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("game.pid");
    let (b, id) = play(
        "hand-over-stop",
        &format!("sleep 60 & echo $! > {}; exit 0", pid_file.display()),
    );
    let mut rx = b.subscribe();
    b.runtime()
        .block_on(b.launch(&id, None, Vec::new()))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(800));
    assert!(b.is_running(&id));
    b.runtime().block_on(b.stop(&id)).unwrap();
    let took = session_end(&b, &mut rx, &id, std::time::Duration::from_secs(15));
    assert!(took.is_some(), "stopping ended the session");
    let pid = std::fs::read_to_string(&pid_file).unwrap();
    assert!(!signal(pid.trim(), "-0"), "the handed-over game is gone");
}

/// Send `kill <flag> <pid>`; whether it reached the process.
#[cfg(unix)]
fn signal(pid: &str, flag: &str) -> bool {
    std::process::Command::new("kill")
        .args([flag, pid])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(unix)]
#[test]
fn a_daemon_the_launcher_starts_does_not_hold_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("daemon.pid");
    // A session of its own, as daemons (and wineserver) start.
    let script = format!(
        r#"perl -MPOSIX -e 'POSIX::setsid(); open(F, ">{}"); print F $$; close F; sleep 30' & sleep 1; exit 0"#,
        pid_file.display()
    );
    let (b, id) = play("hand-over-daemon", &script);
    let mut rx = b.subscribe();
    b.runtime()
        .block_on(b.launch(&id, None, Vec::new()))
        .unwrap();
    let took = session_end(&b, &mut rx, &id, std::time::Duration::from_secs(10));
    let pid = std::fs::read_to_string(&pid_file).ok();
    if let Some(pid) = &pid {
        signal(pid.trim(), "-9");
    }
    assert!(pid.is_some(), "the daemon started");
    let took = took.expect("the session ended without the daemon");
    assert!(took < std::time::Duration::from_secs(6), "{took:?}");
}

/// Wait up to five seconds for `done`.
#[cfg(unix)]
fn eventually(done: impl Fn() -> bool) -> bool {
    for _ in 0..100 {
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    done()
}

#[cfg(unix)]
#[test]
fn a_launch_cancelled_while_its_script_runs_starts_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let started = dir.path().join("started");
    let script_pid = dir.path().join("script.pid");
    let script = dir.path().join("before.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho $$ > {}.tmp; mv {0}.tmp {0}\nexec sleep 60\n",
            script_pid.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (b, id) = play(
        "cancel-while-preparing",
        &format!("touch {}", started.display()),
    );
    b.settings.set_game_value(
        &id,
        "beforeLaunchScriptPath",
        Some(serde_json::Value::String(script.display().to_string())),
    );
    let launch = {
        let (b, id) = (b.clone(), id.clone());
        b.runtime()
            .spawn(async move { b.launch(&id, None, Vec::new()).await })
    };
    assert!(eventually(|| script_pid.is_file()), "the script runs");
    assert_eq!(
        b.statuses.get(&id).map(|s| s.kind),
        Some(irori_core::StatusKind::Launching)
    );
    assert!(b.cancel_launch(&id));
    let result = b
        .runtime()
        .block_on(async { tokio::time::timeout(std::time::Duration::from_secs(15), launch).await })
        .expect("the launch ends at once")
        .unwrap();
    let e = result.expect_err("cancelled");
    assert!(crate::LaunchCancelled::of(&e), "{e:#}");
    assert!(!b.is_running(&id));
    assert!(b.statuses.get(&id).is_none(), "the status is cleared");
    assert!(!b.cancel_launch(&id), "nothing left to cancel");
    let pid = std::fs::read_to_string(&script_pid).unwrap();
    assert!(
        eventually(|| !signal(pid.trim(), "-0")),
        "the script was stopped"
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!started.exists(), "the game never started");
}

/// Whether `id` has a session recorded as running on disk.
#[cfg(unix)]
fn recorded_running(id: &irori_core::GameId) -> Option<crate::running::Record> {
    crate::running::read()
        .into_iter()
        .find(|r| r.game == id.key())
}

#[cfg(unix)]
#[test]
fn a_running_session_is_kept_on_disk_until_it_ends() {
    let (b, id) = play("kept-on-disk", "sleep 2");
    let mut rx = b.subscribe();
    b.runtime()
        .block_on(b.launch(&id, None, Vec::new()))
        .unwrap();
    let record = recorded_running(&id).expect("recorded while it runs");
    assert_eq!(Some(record.pid), b.running_pid(&id));
    assert!(record.process_start.is_some());
    assert!(session_end(&b, &mut rx, &id, std::time::Duration::from_secs(15)).is_some());
    assert!(recorded_running(&id).is_none(), "forgotten when it ended");
}

#[cfg(unix)]
#[test]
fn a_game_still_running_after_a_restart_is_followed_to_its_end() {
    use std::os::unix::process::CommandExt as _;
    let (b, id) = play("followed-again", "exit 0");
    // The game an Irori that closed left running, in its own process group
    // as Irori starts games.
    let mut game = std::process::Command::new("sh")
        .args(["-c", "sleep 4"])
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = game.id();
    // Nobody else reaps it: a zombie would look alive.
    let reaper = std::thread::spawn(move || game.wait());
    let record = crate::running::Record {
        game: id.key(),
        pid,
        started_at: (chrono::Utc::now() - chrono::Duration::seconds(90)).to_rfc3339(),
        process_start: crate::running::process_start(pid),
        folder: None,
        mods: false,
        elevated: false,
    };
    crate::running::remember(record.clone());
    // A game that ended while Irori was closed is only forgotten.
    let ended = std::process::Command::new("true").spawn().unwrap().wait();
    assert!(ended.is_ok());
    let gone = irori_core::GameId::new(Runner::Sideload, "ended-meanwhile");
    let stale = crate::running::Record {
        game: gone.key(),
        pid: 999_999,
        ..record.clone()
    };
    crate::running::remember(stale.clone());

    let mut rx = b.subscribe();
    b.runtime().block_on(b.adopt_records(vec![record, stale]));
    assert!(b.is_running(&id));
    assert_eq!(
        b.statuses.get(&id).map(|s| s.kind),
        Some(irori_core::StatusKind::Playing)
    );
    assert!(b.playing_for(&id).unwrap() >= std::time::Duration::from_secs(89));
    assert!(!b.is_running(&gone));
    assert!(recorded_running(&gone).is_none());

    let seconds = b.runtime().block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(20), async {
            loop {
                if let Ok(Event::GameExited { id: e, seconds, .. }) = rx.recv().await
                    && e == id
                {
                    return seconds;
                }
            }
        })
        .await
        .expect("the session ended with the game")
    });
    let _ = reaper.join();
    assert!(seconds >= 90, "counted from its start: {seconds}");
    assert!(!b.is_running(&id));
    assert!(recorded_running(&id).is_none());
    let session = b
        .sessions()
        .into_iter()
        .rfind(|s| s.game == id.key())
        .expect("the session was recorded");
    assert!(!session.crashed);
}

#[test]
fn launch_presets_save_apply_and_go() {
    isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let (from, to) = (
        irori_core::GameId::new(Runner::Sideload, "preset-from"),
        irori_core::GameId::new(Runner::Sideload, "preset-to"),
    );
    assert!(b.settings.save_launch_preset("Empty", Some(&from)).is_err());
    b.settings
        .set_game_value(&from, "showMangohud", Some(serde_json::Value::Bool(true)));
    b.settings.set_game_value(
        &from,
        "launcherArgs",
        Some(serde_json::Value::String("-windowed".into())),
    );
    let preset = b
        .settings
        .save_launch_preset(" Overlay ", Some(&from))
        .unwrap();
    assert_eq!(preset.name, "Overlay");
    assert!(b.settings.launch_presets().contains(&preset));

    b.settings
        .apply_launch_preset(&preset, std::slice::from_ref(&to));
    let overrides = b.settings.overrides(&to);
    assert!(overrides.is_overridden("showMangohud"));
    assert!(
        !overrides.is_overridden("launcherArgs"),
        "not a launch preset key"
    );
    assert!(b.settings.game(&to).show_mangohud);

    b.settings.remove_launch_preset(&preset.id);
    assert!(
        !b.settings
            .launch_presets()
            .iter()
            .any(|p| p.id == preset.id)
    );
    assert!(b.settings.game(&to).show_mangohud, "applied settings stay");
}

/// A store of fixed games, for library tests.
struct ListStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
}

impl ListStore {
    fn store(runner: Runner, games: &[(&str, &str)]) -> irori_core::DynStore {
        let games = games
            .iter()
            .map(|(app, title)| {
                Arc::new(
                    GameInfo {
                        runner: Some(runner.clone()),
                        app_name: (*app).into(),
                        title: (*title).into(),
                        ..Default::default()
                    }
                    .finalize(),
                )
            })
            .collect();
        Arc::new(Self { runner, games })
    }
}

#[async_trait]
impl Store for ListStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    fn observe_activity(
        &self,
        _: irori_core::activity::ObserverOptions,
    ) -> Option<Box<dyn irori_core::activity::Observer>> {
        // One stable local process per title. Never inspect host processes in tests.
        use irori_core::{
            GameId,
            activity::{Observer, ProcessId},
        };
        struct Fixed(Vec<(GameId, ProcessId)>);
        impl Observer for Fixed {
            fn scan(&mut self, _: bool) -> Vec<(GameId, ProcessId)> {
                self.0.clone()
            }
        }
        let items = self
            .games
            .iter()
            .enumerate()
            .map(|(i, game)| {
                (
                    game.id(),
                    ProcessId {
                        pid: 100 + i as u32,
                        started: 1,
                    },
                )
            })
            .collect();
        Some(Box::new(Fixed(items)))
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
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app).cloned()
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
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("not supported")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

#[test]
fn changing_observation_preferences_keeps_other_games_and_owned_sessions() {
    use irori_core::{GameId, activity::Origin};
    use std::time::Duration;

    isolate_paths();
    let names = ["13501", "13502"];
    let [first, second] = names.map(|name| GameId::new(Runner::Steam, name));
    let games = names
        .into_iter()
        .map(|name| {
            Arc::new(
                GameInfo {
                    runner: Some(Runner::Steam),
                    title: name.into(),
                    app_name: name.into(),
                    is_installed: true,
                    ..Default::default()
                }
                .finalize(),
            )
        })
        .collect();
    let store = ListStore {
        runner: Runner::Steam,
        games,
    };
    let b = Backend::start_for_tests(move |_, _| vec![Arc::new(store)]).unwrap();
    b.runtime().block_on(async {
        b.wait_until_sessions_adopted().await;
        b.rebuild_library();
        let own = GameId::new(Runner::Gog, "local");
        let lease = b
            .session_events
            .begin(&own, Origin::Recovered, None)
            .unwrap();
        let wait = |first_visible, second_visible| {
            let mut changes = b.activity.subscribe();
            let (first, second, own) = (first.clone(), second.clone(), own.clone());
            let generation = lease.generation();
            async move {
                let next = tokio::time::timeout(
                    Duration::from_secs(4),
                    changes.wait_for(|snapshot| {
                        snapshot.get(&first).is_some() == first_visible
                            && snapshot.get(&second).is_some() == second_visible
                    }),
                )
                .await
                .expect("observer responds to preference changes")
                .unwrap();
                assert_eq!(next.get(&own).unwrap().generation, generation);
                assert_eq!(next.controlled().collect::<Vec<_>>(), vec![&own]);
                next.get(&second).map(|e| e.generation)
            }
        };
        b.settings.update_app(|s| {
            s.observe_steam = false;
            s.steam_local = true;
        });
        let preferences = async {
            assert_eq!(b.activity.snapshot().entries().len(), 1);
            b.settings.update_app(|s| s.observe_steam = true);
            let other = wait(true, true).await.unwrap();
            b.settings
                .set_game_value(&first, "iroriIgnoreExternal", Some(true.into()));
            assert_eq!(wait(false, true).await, Some(other));
            b.settings
                .set_game_value(&first, "iroriIgnoreExternal", None);
            assert_eq!(wait(true, true).await, Some(other));
            b.settings.update_app(|s| s.steam_local = false);
            assert_eq!(wait(false, false).await, None);
            b.settings.update_app(|s| s.steam_local = true);
            assert_ne!(wait(true, true).await.unwrap(), other);
            b.settings.update_app(|s| s.observe_steam = false);
            assert_eq!(wait(false, false).await, None);
        };
        tokio::select! {
            biased;
            () = b.observe_games(Origin::Steam) => panic!("activity subscription closed"),
            () = preferences => {}
        }
        drop(lease);
        assert!(!b.activity.busy());
    });
}

#[test]
fn copies_combine_separate_and_prefer_as_the_user_says() {
    use irori_core::GameId;
    isolate_paths();
    let b = Backend::start_headless(|_, _| {
        vec![
            ListStore::store(
                Runner::Steam,
                &[
                    ("copies-620", "Copies: Portal 2"),
                    ("copies-1", "Copies: A"),
                ],
            ),
            ListStore::store(
                Runner::Gog,
                &[("copies-p2", "Copies: Portal 2"), ("copies-b", "Copies: B")],
            ),
        ]
    })
    .unwrap();
    let ids = |b: &Backend, id: &GameId| -> Vec<String> {
        b.library().copies_of(id).iter().map(GameId::key).collect()
    };
    // The bus's own debounced rebuild may still publish a snapshot of the
    // user data from before a change: let it finish, then rebuild.
    let settle = |b: &Backend| {
        std::thread::sleep(std::time::Duration::from_millis(150));
        b.rebuild_library();
    };
    let (steam, gog) = (
        GameId::new(Runner::Steam, "copies-620"),
        GameId::new(Runner::Gog, "copies-p2"),
    );
    let (a, other) = (
        GameId::new(Runner::Steam, "copies-1"),
        GameId::new(Runner::Gog, "copies-b"),
    );
    settle(&b);
    assert_eq!(ids(&b, &steam), ["gog:copies-p2", "steam:copies-620"]);
    assert!(ids(&b, &a).is_empty());

    // The user's choice leads.
    b.userdata
        .set_default_copy(&steam, &[gog.clone(), steam.clone()]);
    settle(&b);
    assert_eq!(ids(&b, &gog), ["steam:copies-620", "gog:copies-p2"]);
    assert_eq!(b.library().entry_of(&gog).unwrap().id(), steam);

    // Games of other titles combine only when the user says so.
    b.userdata.combine_copies(&[a.clone(), other.clone()]);
    settle(&b);
    assert_eq!(ids(&b, &other), ["steam:copies-1", "gog:copies-b"]);

    // Separated, each stands alone; editing a game's title keeps that.
    b.userdata
        .separate_copy(&steam, &[steam.clone(), gog.clone()]);
    b.userdata.set_overrides(
        &steam,
        irori_core::game::GameOverrides {
            title: Some("Copies: Portal 2".into()),
            ..Default::default()
        },
    );
    settle(&b);
    assert!(ids(&b, &steam).is_empty());
    assert!(ids(&b, &gog).is_empty());
    b.userdata.separate_copies(&[a.clone(), other.clone()]);
    settle(&b);
    assert!(ids(&b, &a).is_empty());
    assert_eq!(b.library().all_games().count(), 4);

    // Turned off, nothing is grouped.
    b.userdata.combine_copies(&[a.clone(), other.clone()]);
    b.settings.update_app(|s| s.ui.group_copies = false);
    settle(&b);
    assert!(ids(&b, &a).is_empty());
    b.settings.update_app(|s| s.ui.group_copies = true);
}

#[test]
fn third_party_launchers_are_rescanned_on_their_own_timer() {
    use std::time::Duration;
    let mut app = irori_core::AppSettings::default();
    assert_eq!(app.launchers_rescan, 5);
    let five = Duration::from_secs(5 * 60);
    assert!(!super::launchers_rescan_due(&app, five), "launchers off");
    app.third_party_launchers = true;
    assert!(!super::launchers_rescan_due(
        &app,
        Duration::from_secs(4 * 60)
    ));
    assert!(super::launchers_rescan_due(&app, five));
    app.launchers_rescan = 0;
    assert!(
        !super::launchers_rescan_due(&app, Duration::from_secs(86_400)),
        "0 is off"
    );
}

/// Held by tests that turn `iroriIgdb` on: the settings file is shared, so
/// a backend started meanwhile would read it on.
static IGDB_SETTING: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

#[test]
fn igdb_fills_store_gaps_only_while_on_and_after_the_users_choice() {
    use irori_core::GameId;
    use irori_depot::test_server::{Resp, TestServer};
    let _setting = IGDB_SETTING.lock();
    isolate_paths();
    let b = Backend::start_headless(|_, _| {
        vec![ListStore::store(
            Runner::Sideload,
            &[("igdb-lone", "IGDB: Lone Game")],
        )]
    })
    .unwrap();
    let _rt = b.runtime().enter();
    let server = TestServer::start(|req| match req.path.as_str() {
        "/token" => Resp::json(serde_json::json!({"access_token": "t", "expires_in": 3600})),
        "/v4/games" => {
            let body = String::from_utf8_lossy(&req.body).to_string();
            if body.contains("where id = 7;") {
                Resp::json(serde_json::json!([{"id": 7, "name": "Chosen", "summary": "Picked."}]))
            } else {
                Resp::json(serde_json::json!([
                    {"id": 1, "name": "IGDB: Lone Game", "summary": "Found by title.",
                     "genres": [{"id": 1, "name": "Puzzle"}]}
                ]))
            }
        }
        _ => Resp::status(404),
    });
    b.set_igdb_endpoints(irori_extras::igdb::Endpoints {
        token: server.url("/token"),
        api: server.url("/v4"),
    });
    b.rebuild_library();
    let id = GameId::new(Runner::Sideload, "igdb-lone");
    let creds = irori_extras::igdb::Credentials::new("client", "secret").unwrap();
    let rt = b.runtime();
    rt.block_on(b.set_igdb_credentials(Some(creds))).unwrap();
    assert_eq!(
        rt.block_on(b.igdb_status()).client_id.as_deref(),
        Some("client")
    );

    // Off: nothing is asked, nothing filled.
    let asked = server.requests().len();
    let info = rt.block_on(b.extra_info(&id)).unwrap();
    assert_eq!((info.description, info.details_from), (None, None));
    assert_eq!(server.requests().len(), asked);

    b.settings.update_app(|s| s.igdb = true);
    let info = rt.block_on(b.extra_info(&id)).unwrap();
    assert_eq!(info.description.as_deref(), Some("Found by title."));
    assert_eq!(info.genres, ["Puzzle"]);
    assert_eq!(info.details_from.as_deref(), Some("IGDB"));

    // The user's match wins over the title search.
    b.set_igdb_match(&id, Some("7".into()));
    let info = rt.block_on(b.extra_info(&id)).unwrap();
    assert_eq!(info.description.as_deref(), Some("Picked."));
    b.set_igdb_match(&id, Some(irori_extras::igdb::IGDB_NONE.into()));
    let info = rt.block_on(b.extra_info(&id)).unwrap();
    assert_eq!(info.details_from, None);

    rt.block_on(b.set_igdb_credentials(None)).unwrap();
    assert_eq!(rt.block_on(b.igdb_status()).client_id, None);
    b.settings.update_app(|s| s.igdb = false);
}

#[test]
fn a_linked_steam_app_lends_its_screenshots() {
    use irori_core::GameId;
    use irori_depot::test_server::{Resp, TestServer};
    isolate_paths();
    let b = Backend::start_headless(|_, _| {
        vec![ListStore::store(
            Runner::Sideload,
            &[("steam-linked", "Linked Game")],
        )]
    })
    .unwrap();
    let _rt = b.runtime().enter();
    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/appdetails?appids=4242") {
            Resp::json(serde_json::json!({"4242": {"success": true, "data": {
                "screenshots": [{"path_full": "https://cdn/shot.jpg"}],
                "ratings": {
                    "esrb": {"rating": "m", "descriptors": "Blood and Gore\r\nIntense Violence", "required_age": "17"},
                    "pegi": {"rating": "18", "descriptors": "Violence", "required_age": "18"},
                    "steam_germany": {"rating": "18", "required_age": "18"}
                }
            }}}))
        } else {
            Resp::status(404)
        }
    });
    b.set_steam_link_endpoints(irori_steam_api::Endpoints {
        api: server.base(),
        store: server.base(),
        login: server.base(),
        assets: server.base(),
    });
    b.rebuild_library();
    let id = GameId::new(Runner::Sideload, "steam-linked");
    let rt = b.runtime();

    // Not linked: Steam isn't asked.
    let info = rt.block_on(b.extra_info(&id)).unwrap();
    assert!(info.screenshots.is_empty());
    assert!(server.requests().is_empty());

    b.settings.set_game_value(
        &id,
        "iroriSteamAppId",
        Some(serde_json::Value::String("4242".into())),
    );
    let info = rt.block_on(b.extra_info(&id)).unwrap();
    assert_eq!(info.screenshots, ["https://cdn/shot.jpg"]);
    let titles: Vec<String> = info
        .age_ratings
        .iter()
        .map(irori_core::AgeRating::title)
        .collect();
    assert_eq!(titles, ["ESRB M", "PEGI 18"]);
    assert_eq!(
        info.age_ratings[0].descriptors,
        ["Blood and Gore", "Intense Violence"]
    );
    // Kept for the run: the page is asked once.
    let cached = rt.block_on(b.extra_info(&id)).unwrap();
    assert_eq!(cached.age_ratings, info.age_ratings);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn games_link_to_steam_by_exact_title_or_the_users_choice() {
    use crate::SteamLink;
    use irori_core::GameId;
    use irori_depot::test_server::{Resp, TestServer};
    use irori_steam_api::Endpoints;
    isolate_paths();
    let b = Backend::start_headless(|_, _| {
        vec![ListStore::store(
            Runner::Gog,
            &[
                ("steam-link-hades", "Hades - Deluxe Edition"),
                ("steam-link-other", "Nothing Alike"),
            ],
        )]
    })
    .unwrap();
    let _rt = b.runtime().enter();
    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/storesearch/?") {
            if req.path.contains("Hades") {
                Resp::json(serde_json::json!({"items": [
                    {"type": "app", "name": "Hades II", "id": 1145350},
                    {"type": "app", "name": "Hades", "id": 1145360}
                ]}))
            } else {
                Resp::json(serde_json::json!({"items": [
                    {"type": "app", "name": "Nothing Alike 2", "id": 9}
                ]}))
            }
        } else if req.path.starts_with("/api/appdetails?appids=1145360") {
            Resp::json(serde_json::json!({"1145360": {"success": true, "data": {
                "name": "Hades", "short_description": "Defy the god of the dead.",
                "genres": [{"description": "Action"}],
                "release_date": {"coming_soon": false, "date": "17 Sep, 2020"},
                "screenshots": [{"path_thumbnail": "https://cdn.example/t.jpg",
                                 "path_full": "https://cdn.example/1.jpg"}]
            }}}))
        } else if req.path.starts_with("/api/appdetails?appids=620") {
            Resp::json(serde_json::json!({"620": {"success": true, "data": {"name": "Portal 2"}}}))
        } else {
            Resp::status(404)
        }
    });
    b.set_steam_link_endpoints(Endpoints {
        api: server.base(),
        store: server.base(),
        login: server.base(),
        assets: server.base(),
    });
    b.rebuild_library();
    let hades = GameId::new(Runner::Gog, "steam-link-hades");
    let other = GameId::new(Runner::Gog, "steam-link-other");
    let game = |id: &GameId| b.library().get(id).cloned().unwrap();
    let rt = b.runtime();

    let report = rt.block_on(b.link_by_title(&[hades.clone(), other.clone()]));
    assert_eq!((report.linked, report.not_found), (1, 1), "{report:?}");
    assert_eq!(b.steam_link(&game(&hades)), SteamLink::Title(1145360));
    assert_eq!(b.steam_link(&game(&other)), SteamLink::Unknown);

    // The linked app's store page fills what the store's lacks.
    let info = rt.block_on(b.extra_info(&hades)).unwrap();
    assert_eq!(info.screenshots, ["https://cdn.example/1.jpg"]);
    assert_eq!(info.genres, ["Action"]);
    assert_eq!(info.details_from.as_deref(), Some("Steam"));

    // The user's choice wins, is kept in the game's settings, and "none"
    // takes the link away.
    b.set_steam_link(
        &hades,
        Some("https://store.steampowered.com/app/620/".into()),
    );
    assert_eq!(b.settings.game(&hades).steam_app_id, "620");
    assert_eq!(
        b.settings
            .game_string_override(&hades, crate::steam_link::LINK_KEY)
            .as_deref(),
        Some("620")
    );
    assert_eq!(b.steam_link(&game(&hades)), SteamLink::Chosen(620));
    assert_eq!(b.owned_steam_app_ids().get(&620), Some(&hades));
    b.set_steam_link(&hades, Some(crate::STEAM_NONE.into()));
    assert_eq!(b.steam_link(&game(&hades)), SteamLink::NoneChosen);
    assert!(!b.owned_steam_app_ids().contains_key(&620));
    assert_eq!(
        rt.block_on(b.link_by_title(std::slice::from_ref(&hades)))
            .skipped,
        1,
        "the user's choice stays"
    );
    b.set_steam_link(&hades, None);
    assert_eq!(b.settings.game(&hades).steam_app_id, "");
    assert_eq!(
        b.settings
            .game_string_override(&hades, crate::steam_link::LINK_KEY),
        None
    );
    assert_eq!(b.steam_link(&game(&hades)), SteamLink::Title(1145360));
    assert_eq!(b.owned_steam_app_ids().get(&1145360), Some(&hades));

    // A pasted id or store address names its app.
    let found = rt.block_on(b.search_steam("steam://store/620")).unwrap();
    assert_eq!((found[0].id, found[0].name.as_str()), (620, "Portal 2"));
}

#[test]
fn fetching_details_again_forgets_what_was_kept() {
    use irori_core::GameId;
    use irori_depot::test_server::{Resp, TestServer};
    let _setting = IGDB_SETTING.lock();
    isolate_paths();
    // ROMs skip the PC wikis, so nothing here reaches the network.
    let b = Backend::start_headless(|_, _| {
        vec![ListStore::store(
            Runner::Emulation,
            &[
                ("refetch-a", "Refetch Found"),
                ("refetch-b", "Refetch Missing"),
            ],
        )]
    })
    .unwrap();
    let _rt = b.runtime().enter();
    let server = TestServer::start(|req| match req.path.as_str() {
        "/token" => Resp::json(serde_json::json!({"access_token": "t", "expires_in": 3600})),
        "/v4/games" => {
            let body = String::from_utf8_lossy(&req.body).to_string();
            if body.contains("Refetch Found") {
                Resp::json(serde_json::json!([{"id": 3, "name": "Refetch Found"}]))
            } else {
                Resp::json(serde_json::json!([]))
            }
        }
        _ => Resp::status(404),
    });
    b.set_igdb_endpoints(irori_extras::igdb::Endpoints {
        token: server.url("/token"),
        api: server.url("/v4"),
    });
    b.rebuild_library();
    let rt = b.runtime();
    let creds = irori_extras::igdb::Credentials::new("client", "secret").unwrap();
    rt.block_on(b.set_igdb_credentials(Some(creds))).unwrap();
    b.settings.update_app(|s| s.igdb = true);
    let ids = [
        GameId::new(Runner::Emulation, "refetch-a"),
        GameId::new(Runner::Emulation, "refetch-b"),
        GameId::new(Runner::Emulation, "gone"),
    ];
    let searches = || {
        server
            .requests()
            .iter()
            .filter(|r| r.path == "/v4/games")
            .count()
    };
    let report = rt.block_on(b.refresh_details(&ids));
    assert_eq!(
        (report.refreshed, report.failed, report.not_on_igdb),
        (2, 1, 1)
    );
    let asked = searches();
    assert!(asked >= 2);
    // A page opened now reads the kept answers…
    rt.block_on(b.extra_info(&ids[0])).unwrap();
    assert_eq!(searches(), asked);
    // …and fetching again asks IGDB again.
    rt.block_on(b.refresh_details(&ids[..1]));
    assert!(searches() > asked);
    rt.block_on(b.set_igdb_credentials(None)).unwrap();
    b.settings.update_app(|s| s.igdb = false);
}

#[cfg(unix)]
#[test]
fn moves_games_into_a_library_folder_and_says_which_failed() {
    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let game_dir = dir.path().join("games").join("Celeste");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(game_dir.join("Celeste.x86_64"), b"x").unwrap();
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "folders-celeste".into(),
            title: "Celeste".into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: game_dir.display().to_string(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_core::DynStore = Arc::new(PlayStore {
        game,
        command: irori_core::process::CommandSpec::new("true"),
        saves_fail: false,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    let card = irori_core::settings::LibraryFolder {
        name: "SD card".into(),
        path: dir.path().join("sd").display().to_string(),
    };
    let missing = irori_core::GameId::new(Runner::Sideload, "folders-gone");
    let mut rx = b.subscribe();
    let report = b
        .runtime()
        .block_on(b.move_installs(&[id.clone(), missing], &card));
    assert_eq!(report.moved, 1);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].0, "folders-gone");
    assert!(dir.path().join("sd/Celeste/Celeste.x86_64").is_file());
    assert!(!game_dir.exists());
    // One summary is the caller's to give: no notice per game.
    assert!(notices(&mut rx).is_empty());
}

#[cfg(unix)]
#[test]
fn removing_a_prefix_forgets_it() {
    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("prefix");
    std::fs::create_dir_all(prefix.join("drive_c")).unwrap();
    std::fs::write(prefix.join("system.reg"), "").unwrap();
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "prefix-gone".into(),
            title: "Prefix Gone".into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: dir.path().join("game").display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_core::DynStore = Arc::new(PlayStore {
        game,
        command: irori_core::process::CommandSpec::new("true"),
        saves_fail: false,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    b.settings.set_game_value(
        &id,
        "winePrefix",
        Some(serde_json::Value::String(prefix.display().to_string())),
    );
    let args = RemoveArgs {
        remove_prefix: true,
        ..Default::default()
    };
    b.runtime().block_on(b.uninstall(&id, args)).unwrap();
    assert!(!prefix.exists());
    assert!(!b.settings.overrides(&id).is_overridden("winePrefix"));
}

/// The clean-up after a store removed a game goes on past a step that fails,
/// and the one notice names what was left.
#[cfg(unix)]
#[test]
fn uninstall_cleans_up_past_a_prefix_it_cannot_delete() {
    use std::os::unix::fs::PermissionsExt;
    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    // A prefix in a folder nobody may change: deleting it fails.
    let locked = dir.path().join("locked");
    let prefix = locked.join("prefix");
    std::fs::create_dir_all(&prefix).unwrap();
    std::fs::write(prefix.join("system.reg"), "WINE REGISTRY Version 2\n").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "cleanup-on".into(),
            title: "Cleanup On".into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: dir.path().display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_core::DynStore = Arc::new(PlayStore {
        game,
        command: irori_core::process::CommandSpec::new("true"),
        saves_fail: false,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    b.settings.set_game_value(
        &id,
        "winePrefix",
        Some(serde_json::Value::String(prefix.display().to_string())),
    );
    let settings_file = Paths::get().game_settings_file(&id);
    assert!(settings_file.is_file());
    let mut rx = b.subscribe();
    let args = RemoveArgs {
        remove_prefix: true,
        remove_settings: true,
        ..Default::default()
    };
    let result = b.runtime().block_on(b.uninstall(&id, args));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    result.unwrap();
    assert!(prefix.is_dir(), "the prefix could not go");
    assert!(!settings_file.exists(), "the settings went anyway");
    let mut library_changed = false;
    let mut notices = Vec::new();
    while let Ok(event) = rx.try_recv() {
        match event {
            Event::LibraryChanged(Runner::Sideload) => library_changed = true,
            Event::Notice(n) => notices.push(n),
            _ => {}
        }
    }
    assert!(library_changed);
    let [notice] = notices.as_slice() else {
        panic!("one notice: {notices:?}");
    };
    assert_eq!(
        notice.title_key,
        Some("shell.notice.uninstalled_with_problems")
    );
    assert_eq!(notice.level, irori_core::NoticeLevel::Warning);
    let message = notice.message.as_deref().unwrap_or_default();
    assert!(message.contains(&prefix.display().to_string()), "{message}");
}

/// A game whose folder is gone stops with a typed error the UI turns into
/// "locate the files or forget the install", never a plain message.
#[cfg(unix)]
#[test]
fn missing_game_files_stop_the_launch_with_a_typed_error() {
    isolate_paths();
    let gone = tempfile::tempdir().unwrap().path().join("Moved Away");
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "files-gone".into(),
            title: "Files Gone".into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: gone.display().to_string(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_core::DynStore = Arc::new(PlayStore {
        game,
        command: irori_core::process::CommandSpec::new("sh").args(["-c", "exit 0"]),
        saves_fail: false,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    let e = b
        .runtime()
        .block_on(b.launch(&id, None, Vec::new()))
        .unwrap_err();
    let missing = irori_core::GameFilesMissing::of(&e).expect("a typed error");
    assert_eq!(missing.title, "Files Gone");
    assert_eq!(missing.path.as_deref(), Some(gone.as_path()));
    assert!(!b.is_running(&id));
    // An added game is located again, never "forgotten".
    assert!(!Backend::can_forget_install(&id));
    assert!(b.runtime().block_on(b.forget_install(&id)).is_err());
    assert!(Backend::can_forget_install(&irori_core::GameId::new(
        Runner::Gog,
        "1"
    )));
    assert!(!Backend::can_forget_install(&irori_core::GameId::new(
        Runner::Steam,
        "1"
    )));
}

/// A store with one game whose achievements the test unlocks, reporting
/// unlocks the way `signal` says.
struct UnlockStore {
    list: ListStore,
    achievements: parking_lot::Mutex<Vec<irori_core::Achievement>>,
    signal: irori_core::AchievementSignal,
    /// How often the store was asked for the achievements.
    asked: std::sync::atomic::AtomicUsize,
}

impl UnlockStore {
    fn new(app: &str, signal: irori_core::AchievementSignal) -> Self {
        let achievement = |id: &str, at: Option<&str>| irori_core::Achievement {
            id: id.into(),
            name: id.to_uppercase(),
            visible: true,
            unlocked_at: at.map(String::from),
            ..Default::default()
        };
        Self {
            list: ListStore {
                runner: Runner::Sideload,
                games: vec![Arc::new(
                    GameInfo {
                        runner: Some(Runner::Sideload),
                        app_name: app.into(),
                        title: "Live".into(),
                        ..Default::default()
                    }
                    .finalize(),
                )],
            },
            achievements: parking_lot::Mutex::new(vec![
                achievement("a", Some("2026-01-01T00:00:00Z")),
                achievement("b", None),
            ]),
            signal,
            asked: Default::default(),
        }
    }

    fn unlock(&self, id: &str) {
        for a in self.achievements.lock().iter_mut().filter(|a| a.id == id) {
            a.unlocked_at = Some("2026-02-01T00:00:00Z".into());
        }
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Store for UnlockStore {
    fn runner(&self) -> Runner {
        self.list.runner()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        self.list.user()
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
        self.list.games()
    }
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        self.list.game(app)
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
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("not supported")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
    async fn achievements(&self, _: &str, _: &str) -> Result<Vec<irori_core::Achievement>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Ok(self.achievements.lock().clone())
    }
    async fn achievement_signal(&self, _: &str) -> irori_core::AchievementSignal {
        self.signal.clone()
    }
}

/// Wait up to ten seconds for `done`.
async fn soon(done: impl Fn() -> bool) -> bool {
    for _ in 0..200 {
        if done() {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}

/// Whether an `AchievementsUnlocked` for `id` comes within ten seconds.
async fn unlocked(
    events: &mut tokio::sync::broadcast::Receiver<Event>,
    id: &irori_core::GameId,
) -> bool {
    let wait = async {
        loop {
            match events.recv().await {
                Ok(Event::AchievementsUnlocked(game)) if game == *id => return true,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => return false,
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), wait)
        .await
        .unwrap_or(false)
}

/// A session's achievement watch over `store`'s game, with notices on.
fn watch(
    store: &Arc<UnlockStore>,
    app: &str,
) -> (
    Backend,
    irori_core::GameId,
    tokio::sync::broadcast::Receiver<Event>,
    tokio_util::sync::CancellationToken,
) {
    let shared: irori_core::DynStore = store.clone();
    let b = Backend::start_headless(move |_, _| vec![shared.clone()]).unwrap();
    b.settings.update_app(|a| a.achievement_notices = true);
    let id = irori_core::GameId::new(Runner::Sideload, app);
    let events = b.subscribe();
    let stop = tokio_util::sync::CancellationToken::new();
    let (watcher, game, until) = (b.clone(), id.clone(), stop.clone());
    b.runtime().spawn(async move {
        watcher
            .watch_achievements_while_playing(game, "Live".into(), until)
            .await
    });
    (b, id, events, stop)
}

#[test]
fn unlocks_follow_the_stores_reports_while_playing() {
    isolate_paths();
    let app = "live-unlocks-events";
    let store = Arc::new(UnlockStore::new(app, irori_core::AchievementSignal::Events));
    let (b, id, mut events, stop) = watch(&store, app);
    let rt = b.runtime();
    // What is unlocked when the session starts is only noted.
    assert!(rt.block_on(soon(|| store.asked() == 1)));
    assert!(b.take_live_unlocks(&id).is_empty());

    store.unlock("b");
    b.bus.emit(Event::AchievementSignal(id.clone()));
    assert!(rt.block_on(unlocked(&mut events, &id)));
    let live: Vec<String> = b.take_live_unlocks(&id).into_iter().map(|a| a.id).collect();
    assert_eq!(live, ["b"]);
    assert!(b.take_live_unlocks(&id).is_empty(), "taken once");
    // Nothing was asked in between: the store's reports are followed.
    assert_eq!(store.asked(), 2);
    stop.cancel();
}

#[test]
fn unlocks_follow_the_stores_files_while_playing() {
    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let stats = dir.path().join("UserGameStats_1_2.bin");
    std::fs::write(&stats, b"before").unwrap();
    let app = "live-unlocks-files";
    let store = Arc::new(UnlockStore::new(
        app,
        irori_core::AchievementSignal::Files(vec![stats.clone()]),
    ));
    let (b, id, mut events, stop) = watch(&store, app);
    let rt = b.runtime();
    assert!(rt.block_on(soon(|| store.asked() == 1)));
    // Let the watch begin before the store writes its file.
    std::thread::sleep(std::time::Duration::from_millis(500));
    store.unlock("b");
    std::fs::write(&stats, b"after").unwrap();
    assert!(rt.block_on(unlocked(&mut events, &id)));
    let live: Vec<String> = b.take_live_unlocks(&id).into_iter().map(|a| a.id).collect();
    assert_eq!(live, ["b"]);
    stop.cancel();
}

#[test]
fn vndb_fills_what_others_leave_only_while_on() {
    use irori_core::GameId;
    use irori_depot::test_server::{Resp, TestServer};
    isolate_paths();
    let b = Backend::start_headless(|_, _| {
        vec![ListStore::store(
            Runner::Sideload,
            &[("vndb-novel", "Ever17: The Out of Infinity")],
        )]
    })
    .unwrap();
    let _rt = b.runtime().enter();
    let server = TestServer::start(|req| {
        let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
        if body["filters"] == serde_json::json!(["id", "=", "v5"]) {
            return Resp::json(serde_json::json!({"results": [
                {"id": "v5", "title": "Chosen", "description": "Picked."}
            ]}));
        }
        Resp::json(serde_json::json!({"results": [{
            "id": "v17", "title": "Ever17 -the out of infinity-",
            "released": "2002-08-29",
            "description": "Under the sea.[spoiler] Twist.[/spoiler]",
            "developers": [{"id": "p8", "name": "KID"}],
            "screenshots": [
                {"url": "https://t.vndb.org/sf/1.jpg", "sexual": 0, "violence": 0},
                {"url": "https://t.vndb.org/sf/2.jpg", "sexual": 1, "violence": 0}
            ]
        }]}))
    });
    b.set_vndb_api(&server.url("/kana"));
    b.rebuild_library();
    let id = GameId::new(Runner::Sideload, "vndb-novel");
    let rt = b.runtime();

    // Off: nothing is asked, nothing filled.
    let info = rt.block_on(b.extra_info(&id)).unwrap();
    assert_eq!((info.description, info.details_from), (None, None));
    assert!(server.requests().is_empty());
    assert!(rt.block_on(b.search_vndb("Ever17")).is_err());

    b.settings.update_app(|s| s.vndb = true);
    let info = rt.block_on(b.extra_info(&id)).unwrap();
    assert_eq!(info.description.as_deref(), Some("Under the sea."));
    assert_eq!(info.release_date.as_deref(), Some("2002-08-29"));
    assert_eq!(info.developers, ["KID"]);
    assert_eq!(info.screenshots, ["https://t.vndb.org/sf/1.jpg"]);
    assert_eq!(info.details_from.as_deref(), Some("VNDB"));

    // The user's match wins over the title search.
    b.set_vndb_match(&id, Some("v5".into()));
    let info = rt.block_on(b.extra_info(&id)).unwrap();
    assert_eq!(info.description.as_deref(), Some("Picked."));
    b.set_vndb_match(&id, Some(irori_extras::vndb::VNDB_NONE.into()));
    let info = rt.block_on(b.extra_info(&id)).unwrap();
    assert_eq!(info.details_from, None);
    b.settings.update_app(|s| s.vndb = false);
}

#[test]
fn disconnect_store_clears_store_window_cookies_and_disables_steam_local() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingStore {
        runner: Runner,
        disconnects: Arc<AtomicUsize>,
        active_calls: Arc<AtomicUsize>,
        rescan_calls: Arc<AtomicUsize>,
        logged_in: Arc<std::sync::atomic::AtomicBool>,
    }

    #[irori_core::async_trait]
    impl irori_core::Store for CountingStore {
        fn runner(&self) -> Runner {
            self.runner.clone()
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<irori_core::UserInfo> {
            self.logged_in
                .load(Ordering::Relaxed)
                .then(|| irori_core::UserInfo {
                    account_id: "1".into(),
                    display_name: "Player".into(),
                })
        }
        fn login_flow(&self) -> irori_core::LoginFlow {
            irori_core::LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<irori_core::UserInfo> {
            anyhow::bail!("unused")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            self.logged_in.store(false, Ordering::Relaxed);
            Ok(())
        }
        async fn disconnect(&self) -> anyhow::Result<()> {
            self.disconnects.fetch_add(1, Ordering::Relaxed);
            self.logged_in.store(false, Ordering::Relaxed);
            Ok(())
        }
        async fn set_active(&self, active: bool) -> anyhow::Result<()> {
            self.active_calls.fetch_add(1, Ordering::Relaxed);
            self.logged_in.store(active, Ordering::Relaxed);
            Ok(())
        }
        async fn rescan_local(&self) -> anyhow::Result<bool> {
            self.rescan_calls.fetch_add(1, Ordering::Relaxed);
            Ok(true)
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<irori_core::GameInfo>> {
            Vec::new()
        }
        fn game(&self, _: &str) -> Option<Arc<irori_core::GameInfo>> {
            None
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
            Ok(irori_core::ExtraInfo::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: irori_core::InstallPlatform,
            _: &irori_core::InstallInfoQuery,
        ) -> anyhow::Result<irori_core::InstallInfo> {
            anyhow::bail!("unused")
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &irori_core::InstallRequest,
            _: irori_core::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("unused")
        }
        async fn update(
            &self,
            _: &str,
            _: &irori_core::UpdateRequest,
            _: irori_core::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("unused")
        }
        async fn repair(
            &self,
            _: &str,
            _: irori_core::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("unused")
        }
        async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> anyhow::Result<()> {
            anyhow::bail!("unused")
        }
        async fn import(
            &self,
            _: &str,
            _: &std::path::Path,
            _: irori_core::InstallPlatform,
        ) -> anyhow::Result<()> {
            anyhow::bail!("unused")
        }
        async fn set_install_path(&self, _: &str, _: &std::path::Path) -> anyhow::Result<()> {
            anyhow::bail!("unused")
        }
        async fn launch(
            &self,
            _: &str,
            _: &irori_core::LaunchRequest,
            _: irori_core::OpContext,
        ) -> anyhow::Result<irori_core::LaunchPlan> {
            anyhow::bail!("unused")
        }
    }

    isolate_paths();
    let gog_disc = Arc::new(AtomicUsize::new(0));
    let steam_disc = Arc::new(AtomicUsize::new(0));
    let steam_active = Arc::new(AtomicUsize::new(0));
    let steam_rescans = Arc::new(AtomicUsize::new(0));
    let gog_store: irori_core::DynStore = Arc::new(CountingStore {
        runner: Runner::Gog,
        disconnects: gog_disc.clone(),
        active_calls: Arc::new(AtomicUsize::new(0)),
        rescan_calls: Arc::new(AtomicUsize::new(0)),
        logged_in: Arc::new(std::sync::atomic::AtomicBool::new(true)),
    });
    let steam_store: irori_core::DynStore = Arc::new(CountingStore {
        runner: Runner::Steam,
        disconnects: steam_disc.clone(),
        active_calls: steam_active.clone(),
        rescan_calls: steam_rescans.clone(),
        logged_in: Arc::new(std::sync::atomic::AtomicBool::new(true)),
    });
    let b = Backend::start_headless(|_, _| vec![gog_store, steam_store]).unwrap();
    let rt = b.runtime();

    let cookies = irori_core::Paths::get().store_window_dir(&Runner::Gog);
    std::fs::create_dir_all(&cookies).unwrap();
    std::fs::write(cookies.join("Cookies"), "secret").unwrap();

    rt.block_on(b.disconnect_store(&Runner::Gog)).unwrap();
    assert_eq!(gog_disc.load(Ordering::Relaxed), 1);
    assert!(!cookies.exists(), "disconnect removes store window cookies");

    rt.block_on(b.disconnect_all_stores(&[Runner::Steam]))
        .unwrap();
    assert_eq!(steam_disc.load(Ordering::Relaxed), 1);
    assert!(!b.settings.app().steam_local);

    let connected = rt.block_on(b.connect_steam_local()).unwrap();
    assert!(connected);
    assert!(b.settings.app().steam_local);
    assert!(steam_active.load(Ordering::Relaxed) >= 1);

    let total_scans =
        || steam_active.load(Ordering::Relaxed) + steam_rescans.load(Ordering::Relaxed);
    let before_path_change = total_scans();
    b.settings
        .update_app(|s| s.default_steam_path = "/custom/steam/path".into());
    rt.block_on(async {
        for _ in 0..200 {
            if total_scans() > before_path_change {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    });
    assert!(
        total_scans() > before_path_change,
        "changing default_steam_path should immediately re-scan Steam"
    );
}

#[cfg(unix)]
fn setup_windows_file_backend(
    app_name: &str,
    wine_script: &str,
) -> (tempfile::TempDir, Backend, irori_core::GameId) {
    use std::os::unix::fs::PermissionsExt as _;

    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("prefix");
    std::fs::create_dir_all(prefix.join("dosdevices")).unwrap();
    std::fs::create_dir_all(prefix.join("drive_c")).unwrap();
    for reg in ["system.reg", "user.reg", "userdef.reg"] {
        std::fs::write(prefix.join(reg), "").unwrap();
    }
    let fake_wine = dir.path().join("fake-wine");
    std::fs::write(&fake_wine, wine_script).unwrap();
    std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let fake_wineserver = dir.path().join("fake-wineserver");
    let ws_log = dir.path().join("wineserver.log");
    std::fs::write(
        &fake_wineserver,
        format!(
            "#!/bin/sh\necho \"$*\" >> \"{}\"\nexit 0\n",
            ws_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_wineserver, std::fs::Permissions::from_mode(0o755)).unwrap();

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: app_name.into(),
            title: "ExampleGame1".into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: dir.path().display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_core::DynStore = Arc::new(PlayStore {
        game,
        command: irori_core::process::CommandSpec::new("true"),
        saves_fail: false,
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    b.settings
        .set_game_value(&id, "disableUMU", Some(serde_json::Value::Bool(true)));
    b.settings.set_game_value(
        &id,
        "winePrefix",
        Some(serde_json::Value::String(prefix.display().to_string())),
    );
    b.settings.set_game_value(
        &id,
        "wineVersion",
        Some(serde_json::json!({
            "bin": fake_wine.display().to_string(),
            "wineserver": fake_wineserver.display().to_string(),
            "name": "Fake Wine",
            "type": "wine",
        })),
    );
    (dir, b, id)
}

/// Issue #494: double-clicking a Windows file and opening it in a game's prefix
/// marks that game as running so the user can view live logs and stop it.
#[cfg(unix)]
#[test]
fn opening_a_windows_file_tracks_running_logs_and_stop() {
    let (dir, b, id) = setup_windows_file_backend(
        "winfile-track",
        "#!/bin/sh\necho \"opened $*\"\nexec sleep 60\n",
    );
    let exe = dir.path().join("ExampleTool.exe");
    std::fs::write(&exe, b"MZ").unwrap();

    let rt = b.runtime();
    rt.block_on(b.open_windows_file(&id, &exe)).unwrap();

    assert!(b.is_running(&id), "game appears as running");
    assert_eq!(
        b.statuses.get(&id).map(|s| s.kind),
        Some(irori_core::StatusKind::Playing)
    );
    assert!(b.running_pid(&id).is_some());

    let log_path = b.game_log(&id);
    let saw_output = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Ok(text) = std::fs::read_to_string(&log_path)
                && text.contains("opened ")
                && text.contains("ExampleTool.exe")
            {
                return Some(text);
            }
            if tokio::time::Instant::now() >= deadline {
                return std::fs::read_to_string(&log_path).ok();
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });
    let log = saw_output.expect("game log exists");
    assert!(log.contains("Launch command:"), "{log}");
    assert!(
        log.contains("opened ") && log.contains("ExampleTool.exe"),
        "{log}"
    );

    rt.block_on(b.stop(&id)).unwrap();
    let cleared = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if !b.is_running(&id) && b.statuses.get(&id).is_none() {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });
    assert!(
        cleared,
        "stop terminates the prefix process and clears status"
    );
    assert!(
        std::fs::read_to_string(dir.path().join("wineserver.log"))
            .unwrap_or_default()
            .contains("-k"),
        "stop kills the prefix wineserver"
    );
    assert!(
        !b.sessions().iter().any(|s| s.game == id.key()),
        "opening a Windows file does not pollute play session history"
    );
}

/// Opening a second Windows file while the game is already running appends to
/// the active game log without replacing or clearing the running session.
#[cfg(unix)]
#[test]
fn opening_a_second_windows_file_while_running_keeps_active_session() {
    let (dir, b, id) = setup_windows_file_backend(
        "winfile-second",
        "#!/bin/sh\ncase \"$*\" in\n  *Helper.exe*) echo \"helper ran\"; exit 0 ;;\n  *) echo \"main running\"; exec sleep 60 ;;\nesac\n",
    );
    let main_exe = dir.path().join("Main.exe");
    let helper_exe = dir.path().join("Helper.exe");
    std::fs::write(&main_exe, b"MZ").unwrap();
    std::fs::write(&helper_exe, b"MZ").unwrap();

    let rt = b.runtime();
    rt.block_on(b.open_windows_file(&id, &main_exe)).unwrap();
    let main_pid = b.running_pid(&id).expect("main process tracked");

    let log_path = b.game_log(&id);
    rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if std::fs::read_to_string(&log_path).is_ok_and(|t| t.contains("main running")) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });

    rt.block_on(b.open_windows_file(&id, &helper_exe)).unwrap();
    let saw_helper = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Ok(text) = std::fs::read_to_string(&log_path)
                && text.contains("helper ran")
            {
                return text;
            }
            if tokio::time::Instant::now() >= deadline {
                return std::fs::read_to_string(&log_path).unwrap_or_default();
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });

    assert!(saw_helper.contains("main running"), "{saw_helper}");
    assert!(saw_helper.contains("Running in prefix:"), "{saw_helper}");
    assert!(saw_helper.contains("helper ran"), "{saw_helper}");
    assert_eq!(b.running_pid(&id), Some(main_pid));
    assert_eq!(
        b.statuses.get(&id).map(|s| s.kind),
        Some(irori_core::StatusKind::Playing)
    );

    rt.block_on(b.stop(&id)).unwrap();
    let cleared = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if !b.is_running(&id) && b.statuses.get(&id).is_none() {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });
    assert!(cleared, "stop terminates the main process cleanly");
}

/// Issue #604: `windows_file_prefixes` lists every Wine prefix Irori knows
/// about (manually added games with missing executables, third-party launcher
/// prefixes, standalone folders under the prefix root, and installed games
/// whose prefix has not been created yet), and `open_windows_file_in_prefix` /
/// `open_windows_uri_in_prefix` run with each prefix's matching Wine build.
#[cfg(unix)]
#[test]
fn windows_file_prefixes_list_and_open_across_all_prefix_sources() {
    use std::os::unix::fs::PermissionsExt as _;

    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let make_prefix = |path: &std::path::Path| {
        std::fs::create_dir_all(path.join("dosdevices")).unwrap();
        std::fs::create_dir_all(path.join("drive_c")).unwrap();
        for reg in ["system.reg", "user.reg", "userdef.reg"] {
            std::fs::write(path.join(reg), "").unwrap();
        }
    };
    let make_fake_wine = |name: &str, log_path: &std::path::Path| {
        let bin = dir.path().join(format!("fake-wine-{name}"));
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\necho \"{name}:$WINEPREFIX:$*\" >> \"{}\"\nexit 0\n",
                log_path.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin
    };

    let prefix_root = dir.path().join("Prefixes");
    let standalone_pfx = prefix_root.join("Standalone");
    make_prefix(&standalone_pfx);

    // Manually added game whose executable is missing/unmounted (`is_installed: false`)
    // with a custom Wine prefix outside `prefix_root`.
    let missing_sideload_pfx = dir.path().join("CustomPrefixes/SilentHill2");
    make_prefix(&missing_sideload_pfx);

    // Third-party launcher prefix recorded in `launchers.json`.
    let launcher_pfx = dir.path().join("Launchers/Battle.net");
    make_prefix(&launcher_pfx);

    // Installed Windows game whose prefix does not exist on disk yet.
    let uninit_pfx = dir.path().join("CustomPrefixes/NeverLaunched");

    let run_log = dir.path().join("runs.log");
    let fake_wineserver = dir.path().join("fake-wineserver");
    std::fs::write(&fake_wineserver, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake_wineserver, std::fs::Permissions::from_mode(0o755)).unwrap();
    let wine_sideload = make_fake_wine("sideload", &run_log);
    let wine_launcher = make_fake_wine("launcher", &run_log);
    let wine_default = make_fake_wine("default", &run_log);

    let missing_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "issue604-missing".into(),
            title: "Silent Hill 2".into(),
            is_installed: false,
            ..Default::default()
        }
        .finalize(),
    );
    let missing_id = missing_game.id();

    let uninit_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "issue604-uninit".into(),
            title: "Never Launched".into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: dir.path().display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let uninit_id = uninit_game.id();

    let sideload_store: irori_core::DynStore = Arc::new(ListStore {
        runner: Runner::Sideload,
        games: vec![missing_game, uninit_game],
    });
    let b = Backend::start_headless(move |_, _| vec![sideload_store]).unwrap();

    // Configure global prefix root and default Wine build.
    b.settings.update_app(|app| {
        app.default_wine_prefix_dir = prefix_root.display().to_string();
        app.game.disable_umu = true;
        app.game.wine_version = irori_core::WineInstallation {
            bin: wine_default.display().to_string(),
            wineserver: Some(fake_wineserver.display().to_string()),
            name: "Default Fake Wine".into(),
            kind: irori_core::WineKind::Wine,
            ..Default::default()
        };
    });

    // Configure the missing-exe sideloaded game's custom prefix & Wine build.
    b.settings
        .set_game_value(&missing_id, "disableUMU", Some(serde_json::json!(true)));
    b.settings.set_game_value(
        &missing_id,
        "winePrefix",
        Some(serde_json::json!(
            missing_sideload_pfx.display().to_string()
        )),
    );
    b.settings.set_game_value(
        &missing_id,
        "wineVersion",
        Some(serde_json::json!({
            "bin": wine_sideload.display().to_string(),
            "wineserver": fake_wineserver.display().to_string(),
            "name": "Sideload Fake Wine",
            "type": "wine",
        })),
    );

    // Configure the never-launched installed game's uninitialized prefix.
    b.settings.set_game_value(
        &uninit_id,
        "winePrefix",
        Some(serde_json::json!(uninit_pfx.display().to_string())),
    );

    // Write `launchers.json` for a third-party launcher prefix.
    let launchers_path = irori_core::Paths::get()
        .store_config_dir(&Runner::Launchers)
        .join("launchers.json");
    irori_core::json_store::write(
        &launchers_path,
        &serde_json::json!({
            "setups": {
                "battlenet": {
                    "prefix": launcher_pfx.display().to_string(),
                    "wine": {
                        "bin": wine_launcher.display().to_string(),
                        "wineserver": fake_wineserver.display().to_string(),
                        "name": "Launcher Fake Wine",
                        "type": "wine",
                    }
                }
            }
        }),
    )
    .unwrap();

    let rt = b.runtime();
    assert!(
        rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))),
        "stores finish startup"
    );

    // `wine_prefixes` (Wine manager) includes custom prefixes of missing-exe sideloaded games.
    let manager_list = rt.block_on(b.wine_prefixes());
    let missing_entry = manager_list
        .iter()
        .find(|e| e.name() == "SilentHill2")
        .expect("missing-exe sideloaded game's custom prefix appears in wine_prefixes");
    assert_eq!(missing_entry.former, ["Silent Hill 2"]);

    // `windows_file_prefixes` lists all four categories.
    let picker_list = rt.block_on(b.windows_file_prefixes());
    let names: Vec<String> = picker_list.iter().map(|e| e.name()).collect();
    assert!(
        names.iter().any(|n| n == "SilentHill2"),
        "missing sideload prefix listed: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "Battle.net"),
        "launcher prefix listed: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "Standalone"),
        "standalone prefix listed: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "NeverLaunched"),
        "uninitialized installed game prefix listed: {names:?}"
    );
    let bnet = picker_list
        .iter()
        .find(|e| e.name() == "Battle.net")
        .unwrap();
    assert!(bnet.is_launcher);

    // Running a `.exe` in each non-installed / launcher / standalone prefix picks the right Wine build.
    let exe = dir.path().join("Patch.exe");
    std::fs::write(&exe, b"MZ").unwrap();

    rt.block_on(b.open_windows_file_in_prefix(&missing_sideload_pfx, &exe))
        .unwrap();
    rt.block_on(b.open_windows_file_in_prefix(&launcher_pfx, &exe))
        .unwrap();
    rt.block_on(b.open_windows_file_in_prefix(&standalone_pfx, &exe))
        .unwrap();
    rt.block_on(b.open_windows_uri_in_prefix(&launcher_pfx, "ddnet:[::1]:8303"))
        .unwrap();

    let log_text = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Ok(text) = std::fs::read_to_string(&run_log)
                && text.lines().count() >= 4
            {
                return text;
            }
            if tokio::time::Instant::now() >= deadline {
                return std::fs::read_to_string(&run_log).unwrap_or_default();
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });

    assert!(
        log_text.contains("sideload:") && log_text.contains("SilentHill2"),
        "missing-exe sideload prefix uses its configured Wine build:\n{log_text}"
    );
    assert!(
        log_text.contains("launcher:") && log_text.contains("Battle.net"),
        "launcher prefix uses launchers.json Wine build:\n{log_text}"
    );
    assert!(
        log_text.contains("default:") && log_text.contains("Standalone"),
        "standalone prefix falls back to global default Wine build:\n{log_text}"
    );
    assert!(
        log_text.contains("launcher:") && log_text.contains("ddnet:[::1]:8303"),
        "URI opens in launcher prefix via launcher Wine build:\n{log_text}"
    );

    let _ = std::fs::remove_file(&launchers_path);
}

/// Opening a Windows file by prefix path when an installed game uses that
/// prefix delegates to the game's tracked run (issue #494 parity).
#[cfg(unix)]
#[test]
fn open_windows_file_in_prefix_tracks_installed_game() {
    let (dir, b, id) = setup_windows_file_backend(
        "winfile-prefix-track",
        "#!/bin/sh\necho \"tracked $*\"\nexec sleep 60\n",
    );
    let prefix = dir.path().join("prefix");
    let exe = dir.path().join("ModTool.exe");
    std::fs::write(&exe, b"MZ").unwrap();

    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));
    rt.block_on(b.open_windows_file_in_prefix(&prefix, &exe))
        .unwrap();

    assert!(b.is_running(&id), "installed game is tracked as running");
    rt.block_on(b.stop(&id)).unwrap();
    let cleared = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if !b.is_running(&id) && b.statuses.get(&id).is_none() {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });
    assert!(cleared, "stop terminates tracked prefix run");
}

#[test]
fn drain_library_burst_preserves_unrelated_events_and_coalesces_library_changes() {
    let bus = irori_core::EventBus::new();
    let mut rx = bus.subscribe();
    let game_id = irori_core::GameId::new(Runner::Gog, "42");
    bus.emit(Event::LibraryChanged(Runner::Gog));
    bus.emit(Event::SettingsChanged);
    bus.emit(Event::GameChanged(game_id.clone()));
    bus.emit(Event::WineVersionsChanged);
    bus.emit(Event::GameSettingsChanged(game_id.clone()));

    let mut pending = std::collections::VecDeque::new();
    let (should_rebuild, closed) = crate::drain_library_burst(&mut rx, &mut pending, 0);
    assert!(should_rebuild);
    assert!(!closed);
    assert_eq!(
        pending.into_iter().collect::<Vec<_>>(),
        vec![
            Event::SettingsChanged,
            Event::WineVersionsChanged,
            Event::GameSettingsChanged(game_id),
        ]
    );

    // A non-refresh LibraryUpdated (e.g. startup poke) does not suppress a rebuild.
    bus.emit(Event::LibraryChanged(Runner::Legendary));
    bus.emit(Event::LibraryUpdated(5));
    let mut pending = std::collections::VecDeque::new();
    let (should_rebuild, _) = crate::drain_library_burst(&mut rx, &mut pending, 0);
    assert!(should_rebuild);
    assert!(pending.is_empty());

    // A refresh_all LibraryUpdated arriving after LibraryChanged suppresses a redundant rebuild.
    bus.emit(Event::LibraryChanged(Runner::Legendary));
    bus.emit(Event::LibraryUpdated(7));
    let mut pending = std::collections::VecDeque::new();
    let (should_rebuild, _) = crate::drain_library_burst(&mut rx, &mut pending, 7);
    assert!(!should_rebuild);
    assert!(pending.is_empty());

    // A LibraryChanged arriving *after* LibraryUpdated still requests a rebuild.
    bus.emit(Event::LibraryUpdated(8));
    bus.emit(Event::LibraryChanged(Runner::Steam));
    let mut pending = std::collections::VecDeque::new();
    let (should_rebuild, _) = crate::drain_library_burst(&mut rx, &mut pending, 8);
    assert!(should_rebuild);
    assert!(pending.is_empty());
}

struct FakeStartupStore {
    runner: Runner,
    bus: Option<irori_core::EventBus>,
    init_started: Option<Arc<tokio::sync::Notify>>,
    init_release: Option<Arc<tokio::sync::Notify>>,
    init_error: Option<String>,
    pending_user: Option<UserInfo>,
    pending_games: Vec<Arc<GameInfo>>,
    user: parking_lot::Mutex<Option<UserInfo>>,
    games: parking_lot::Mutex<Vec<Arc<GameInfo>>>,
}

impl FakeStartupStore {
    fn new(runner: Runner) -> Self {
        Self {
            runner,
            bus: None,
            init_started: None,
            init_release: None,
            init_error: None,
            pending_user: None,
            pending_games: Vec::new(),
            user: parking_lot::Mutex::new(None),
            games: parking_lot::Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl Store for FakeStartupStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        if let Some(started) = &self.init_started {
            started.notify_one();
        }
        if let Some(release) = &self.init_release {
            release.notified().await;
        }
        if let Some(err) = &self.init_error {
            bail!("{err}");
        }
        *self.user.lock() = self.pending_user.clone();
        *self.games.lock() = self.pending_games.clone();
        if let Some(bus) = &self.bus {
            bus.emit(Event::LibraryChanged(self.runner.clone()));
        }
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        self.user.lock().clone()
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
        self.games.lock().clone()
    }
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        self.games
            .lock()
            .iter()
            .find(|g| g.app_name == app)
            .cloned()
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
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

fn fake_game(runner: Runner, app: &str, title: &str, installed: bool) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        title: title.into(),
        is_installed: installed,
        ..Default::default()
    })
}

#[test]
fn wait_until_stores_ready_waits_past_early_library_revision() {
    isolate_paths();
    let slow_started = Arc::new(tokio::sync::Notify::new());
    let slow_release = Arc::new(tokio::sync::Notify::new());
    let fast_id = irori_core::GameId::new(Runner::Sideload, "fast-game");
    let slow_id = irori_core::GameId::new(Runner::Legendary, "slow-game");

    let mut bus_rx = None;
    let b = Backend::start_headless(|bus, _| {
        bus_rx = Some(bus.subscribe());
        let mut fast = FakeStartupStore::new(Runner::Sideload);
        fast.bus = Some(bus);
        fast.pending_games = vec![fake_game(Runner::Sideload, "fast-game", "Fast Game", true)];

        let mut slow = FakeStartupStore::new(Runner::Legendary);
        slow.init_started = Some(slow_started.clone());
        slow.init_release = Some(slow_release.clone());
        slow.pending_games = vec![fake_game(
            Runner::Legendary,
            "slow-game",
            "Slow Epic Game",
            true,
        )];

        vec![Arc::new(fast), Arc::new(slow)]
    })
    .unwrap();
    let mut rx = bus_rx.unwrap();

    b.runtime().block_on(async {
        // Wait until the slow store is inside init() and the fast store has
        // emitted its mid-init LibraryChanged event.
        tokio::time::timeout(std::time::Duration::from_secs(5), slow_started.notified())
            .await
            .expect("slow store started init");
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while let Ok(ev) = rx.recv().await {
                if matches!(ev, Event::LibraryChanged(Runner::Sideload)) {
                    break;
                }
            }
        })
        .await
        .expect("fast store finished init and emitted LibraryChanged");
        // Mid-init LibraryChanged events must be suppressed rather than causing
        // a premature startup rebuild storm.
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        assert_eq!(
            b.library().revision,
            0,
            "mid-init LibraryChanged must not trigger premature rebuild"
        );

        // An explicit early rebuild (e.g. from settings or user data) before
        // all stores finish init produces revision > 0 while stores_ready stays false.
        b.rebuild_library();

        assert!(b.library().revision > 0);
        assert!(!b.stores_ready());
        assert!(b.library().get(&fast_id).is_some());
        assert!(
            b.library().get(&slow_id).is_none(),
            "slow store game is absent while its init is still pending"
        );
        assert!(
            !b.wait_until_stores_ready(std::time::Duration::from_millis(25))
                .await,
            "wait_until_stores_ready must not return early on revision > 0"
        );

        slow_release.notify_one();
        assert!(
            b.wait_until_stores_ready(std::time::Duration::from_secs(5))
                .await
        );
        assert!(b.stores_ready());
        assert!(b.library().get(&fast_id).is_some());
        assert!(b.library().get(&slow_id).is_some());
        assert!(b.store_init_errors().is_empty());
        assert!(
            b.wait_until_stores_ready(std::time::Duration::ZERO).await,
            "already-ready backend returns immediately"
        );
    });
}

#[test]
fn wait_until_stores_ready_completes_and_records_store_init_errors() {
    isolate_paths();
    let healthy_id = irori_core::GameId::new(Runner::Gog, "healthy-game");
    let b = Backend::start_headless(|_, _| {
        let mut failing = FakeStartupStore::new(Runner::Legendary);
        failing.init_error = Some("keyring locked".to_string());

        let mut healthy = FakeStartupStore::new(Runner::Gog);
        healthy.pending_games = vec![fake_game(Runner::Gog, "healthy-game", "Healthy GOG", true)];

        vec![Arc::new(failing), Arc::new(healthy)]
    })
    .unwrap();

    b.runtime().block_on(async {
        assert!(
            b.wait_until_stores_ready(std::time::Duration::from_secs(5))
                .await
        );
        assert!(b.stores_ready());
        assert!(b.library().get(&healthy_id).is_some());
        assert_eq!(
            b.store_init_errors(),
            vec![(Runner::Legendary, "keyring locked".to_string())]
        );
    });
}

#[test]
fn multi_account_store_reports_signed_in_after_wait_until_stores_ready() {
    isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let config_root = tmp.path().join("epic-config");
    let cache_root = tmp.path().join("epic-cache");
    std::fs::create_dir_all(&config_root).unwrap();
    std::fs::create_dir_all(&cache_root).unwrap();
    // Pre-populate accounts.json as an existing signed-in setup does on disk.
    std::fs::write(
        config_root.join("accounts.json"),
        r#"{"accounts":{"main":{"accountId":"epic-1","displayName":"Alice","installed":0}}}"#,
    )
    .unwrap();

    let inner_started = Arc::new(tokio::sync::Notify::new());
    let inner_release = Arc::new(tokio::sync::Notify::new());
    let epic_game_id = irori_core::GameId::new(Runner::Legendary, "epic-installed");

    let mut bus_rx = None;
    let mut multi_store = None;
    let b = Backend::start_headless(|bus, _| {
        bus_rx = Some(bus.subscribe());
        let mut fast = FakeStartupStore::new(Runner::Sideload);
        fast.bus = Some(bus.clone());
        fast.pending_games = vec![fake_game(Runner::Sideload, "local-1", "Local Game", true)];

        let mut inner = FakeStartupStore::new(Runner::Legendary);
        inner.init_started = Some(inner_started.clone());
        inner.init_release = Some(inner_release.clone());
        inner.pending_user = Some(UserInfo {
            account_id: "epic-1".into(),
            display_name: "Alice".into(),
        });
        inner.pending_games = vec![fake_game(
            Runner::Legendary,
            "epic-installed",
            "Epic Installed",
            true,
        )];

        let make_slot: crate::MakeSlot<FakeStartupStore> =
            Arc::new(|_| Arc::new(FakeStartupStore::new(Runner::Legendary)));
        let multi = crate::MultiAccountStore::with_roots(
            Arc::new(inner),
            bus,
            make_slot,
            config_root.clone(),
            cache_root.clone(),
        );
        multi_store = Some(multi.clone());
        vec![Arc::new(fast), multi]
    })
    .unwrap();
    let mut rx = bus_rx.unwrap();
    let multi = multi_store.unwrap();

    b.runtime().block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(5), inner_started.notified())
            .await
            .expect("inner multi-account store entered init");
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while let Ok(ev) = rx.recv().await {
                if matches!(ev, Event::LibraryChanged(Runner::Sideload)) {
                    break;
                }
            }
        })
        .await
        .expect("fast store finished init");
        b.rebuild_library();

        // Before wait_until_stores_ready finishes, MultiAccountStore has read
        // accounts.json while its inner store is still loading, so accounts()
        // would falsely look logged out with 0 installed.
        let early = multi.accounts();
        assert_eq!(early.len(), 1);
        assert!(!early[0].signed_in);
        assert_eq!(early[0].installed, 0);

        inner_release.notify_one();
        assert!(
            b.wait_until_stores_ready(std::time::Duration::from_secs(5))
                .await
        );
        let ready = multi.accounts();
        assert_eq!(ready.len(), 1);
        assert!(ready[0].signed_in);
        assert_eq!(ready[0].account_id, "epic-1");
        assert_eq!(ready[0].display_name, "Alice");
        assert_eq!(ready[0].games, 1);
        assert_eq!(ready[0].installed, 1);
        assert!(b.library().get(&epic_game_id).is_some());
    });
}

#[test]
fn startup_coalesces_mid_init_events_into_single_library_updated() {
    isolate_paths();
    let runners = [
        Runner::Legendary,
        Runner::Gog,
        Runner::Nile,
        Runner::Steam,
        Runner::Sideload,
    ];
    let mut bus_rx = None;
    let b = Backend::start_headless(|bus, _| {
        bus_rx = Some(bus.subscribe());
        runners
            .iter()
            .enumerate()
            .map(|(i, runner)| {
                let mut store = FakeStartupStore::new(runner.clone());
                store.bus = Some(bus.clone());
                store.pending_games = vec![fake_game(
                    runner.clone(),
                    &format!("game-{i}"),
                    &format!("Game {i}"),
                    true,
                )];
                Arc::new(store) as irori_core::DynStore
            })
            .collect()
    })
    .unwrap();
    let mut rx = bus_rx.unwrap();

    b.runtime().block_on(async {
        assert!(
            b.wait_until_stores_ready(std::time::Duration::from_secs(5))
                .await
        );
        // Wait past the event-loop 30ms coalescing window to catch any stray
        // follow-up rebuilds caused by trailing mid-init LibraryChanged events.
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;

        let mut updates = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let Event::LibraryUpdated(rev) = ev {
                updates.push(rev);
            }
        }
        assert_eq!(
            updates.len(),
            1,
            "startup must emit exactly one LibraryUpdated broadcast, got {updates:?}"
        );
        assert_eq!(b.library().games.len(), runners.len());

        // Post-startup LibraryChanged events still trigger normal rebuilds.
        b.bus.emit(Event::LibraryChanged(Runner::Sideload));
        let next_rev = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if let Ok(Event::LibraryUpdated(rev)) = rx.recv().await {
                    return rev;
                }
            }
        })
        .await
        .expect("post-startup LibraryChanged triggers LibraryUpdated");
        assert!(next_rev > updates[0]);
    });
}

#[test]
fn window_activation_rescan_runs_local_only_after_install_client_action() {
    use std::sync::atomic::AtomicUsize;

    struct ExternalClientStore {
        installed: std::sync::atomic::AtomicBool,
        rescans: Arc<AtomicUsize>,
        refreshes: Arc<AtomicUsize>,
    }

    #[irori_core::async_trait]
    impl irori_core::Store for ExternalClientStore {
        fn runner(&self) -> Runner {
            Runner::Steam
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<irori_core::UserInfo> {
            Some(irori_core::UserInfo {
                account_id: "76561197960265729".into(),
                display_name: "Player".into(),
            })
        }
        fn login_flow(&self) -> irori_core::LoginFlow {
            irori_core::LoginFlow::InApp
        }
        async fn login(&self, _: &str) -> anyhow::Result<irori_core::UserInfo> {
            anyhow::bail!("unused")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            self.refreshes.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        async fn rescan_local(&self) -> anyhow::Result<bool> {
            self.rescans.fetch_add(1, Ordering::Relaxed);
            let was = self.installed.swap(true, Ordering::Relaxed);
            Ok(!was)
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            vec![Arc::new(
                GameInfo {
                    runner: Some(Runner::Steam),
                    app_name: "400".into(),
                    title: "Portal".into(),
                    is_installed: self.installed.load(Ordering::Relaxed),
                    installable: !self.installed.load(Ordering::Relaxed),
                    ..Default::default()
                }
                .finalize(),
            )]
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            (app_name == "400").then(|| self.games().remove(0))
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
            Ok(Default::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &irori_core::InstallInfoQuery,
        ) -> anyhow::Result<irori_core::InstallInfo> {
            anyhow::bail!("unused")
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &irori_core::InstallRequest,
            _: irori_core::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("unused")
        }
        async fn update(
            &self,
            _: &str,
            _: &irori_core::UpdateRequest,
            _: irori_core::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("unused")
        }
        async fn repair(
            &self,
            _: &str,
            _: irori_core::OpContext,
        ) -> anyhow::Result<irori_core::Outcome> {
            anyhow::bail!("unused")
        }
        async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> anyhow::Result<()> {
            anyhow::bail!("unused")
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            anyhow::bail!("unused")
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            anyhow::bail!("unused")
        }
        async fn client_action(&self, _: &str, _: irori_core::ClientAction) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &irori_core::LaunchRequest,
            _: irori_core::OpContext,
        ) -> anyhow::Result<irori_core::LaunchPlan> {
            anyhow::bail!("unused")
        }
    }

    isolate_paths();
    let rescans = Arc::new(AtomicUsize::new(0));
    let refreshes = Arc::new(AtomicUsize::new(0));
    let store: irori_core::DynStore = Arc::new(ExternalClientStore {
        installed: std::sync::atomic::AtomicBool::new(false),
        rescans: rescans.clone(),
        refreshes: refreshes.clone(),
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();
    let id = irori_core::GameId::new(Runner::Steam, "400");

    // No client action yet: lock-free fast path is false and rescan is a no-op.
    assert!(!b.has_recent_client_action());
    rt.block_on(b.rescan_after_client_action());
    assert_eq!(rescans.load(Ordering::Relaxed), 0);

    // Show does not arm the install/uninstall fallback rescan.
    rt.block_on(b.client_action(&id, irori_core::ClientAction::Show))
        .unwrap();
    assert!(!b.has_recent_client_action());

    // Install arms the fallback rescan; activation triggers rescan_local (zero full refresh).
    rt.block_on(b.client_action(&id, irori_core::ClientAction::Install))
        .unwrap();
    assert!(b.has_recent_client_action());
    rt.block_on(b.rescan_after_client_action());
    assert_eq!(rescans.load(Ordering::Relaxed), 1);
    assert_eq!(refreshes.load(Ordering::Relaxed), 0);
    assert!(
        b.game(&id).expect("Portal in library").is_installed,
        "library snapshot updates to installed after local rescan"
    );

    // Entries older than the 30-minute window expire cleanly.
    b.note_client_action(Runner::Steam, 100);
    assert!(
        b.due_client_action_runners(100 + crate::CLIENT_ACTION_RESCAN_WINDOW_SECS + 1)
            .is_empty()
    );
    assert!(!b.has_recent_client_action());
}

#[test]
fn art_icon_override_sets_and_clears_custom_art_icon_flag() {
    isolate_paths();
    let id = irori_core::GameId::new(Runner::Gog, "icon-override-game");
    let game = irori_core::GameInfo {
        runner: Some(Runner::Gog),
        app_name: "icon-override-game".into(),
        title: "Icon Test".into(),
        art_icon: Some("https://store/icon.png".into()),
        ..Default::default()
    };
    let store: irori_core::DynStore = Arc::new(ListStore {
        runner: Runner::Gog,
        games: vec![Arc::new(game.finalize())],
    });
    let b = Backend::start_for_tests(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();
    // Let the startup snapshot finish before testing consecutive overrides.
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));

    let initial = b.game(&id).unwrap();
    assert_eq!(initial.art_icon.as_deref(), Some("https://store/icon.png"));
    assert!(!initial.custom_art_icon);

    rt.block_on(b.set_game_overrides(
        &id,
        irori_core::GameOverrides {
            art_icon: Some("https://cdn2.steamgriddb.com/icon/99.png".into()),
            ..Default::default()
        },
    ));
    let customized = b.game(&id).unwrap();
    assert_eq!(
        customized.art_icon.as_deref(),
        Some("https://cdn2.steamgriddb.com/icon/99.png")
    );
    assert!(customized.custom_art_icon);

    rt.block_on(b.set_game_overrides(&id, irori_core::GameOverrides::default()));
    let reset = b.game(&id).unwrap();
    assert_eq!(reset.art_icon.as_deref(), Some("https://store/icon.png"));
    assert!(!reset.custom_art_icon);
}

#[test]
fn recent_games_excludes_hidden_games_without_pin() {
    isolate_paths();
    let installed = |app: &str, title: &str| {
        Arc::new(
            irori_core::GameInfo {
                runner: Some(Runner::Gog),
                app_name: app.into(),
                title: title.into(),
                is_installed: true,
                ..Default::default()
            }
            .finalize(),
        )
    };
    let hidden_id = irori_core::GameId::new(Runner::Gog, "hidden-recent");
    let first_visible = irori_core::GameId::new(Runner::Gog, "visible-recent-1");
    let second_visible = irori_core::GameId::new(Runner::Gog, "visible-recent-2");
    let store: irori_core::DynStore = Arc::new(ListStore {
        runner: Runner::Gog,
        games: vec![
            installed("hidden-recent", "Hidden Recent"),
            installed("visible-recent-1", "Visible Recent 1"),
            installed("visible-recent-2", "Visible Recent 2"),
        ],
    });
    let b = Backend::start_for_tests(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));
    assert!(!b.hidden_locked(), "test must exercise the no-PIN path");

    b.settings.update_app(|s| s.max_recent_games = 2);
    b.userdata.update(None, |u| {
        u.recent = vec![hidden_id.key(), first_visible.key(), second_visible.key()];
        u.hidden.insert(hidden_id.key());
    });

    let all_recent: Vec<irori_core::GameId> =
        b.recent_games(false).iter().map(|g| g.id()).collect();
    let installed_recent: Vec<irori_core::GameId> =
        b.recent_games(true).iter().map(|g| g.id()).collect();
    assert_eq!(
        all_recent,
        vec![first_visible.clone(), second_visible.clone()]
    );
    assert_eq!(installed_recent, vec![first_visible, second_visible]);
}

/// An emulation catalog with one game that was never downloaded, like a
/// RomM entry, recording what it was asked to remove.
struct CatalogStore {
    game: Arc<GameInfo>,
    /// The games removed, and whether their files went too.
    removed: parking_lot::Mutex<Vec<(String, bool)>>,
}

#[async_trait]
impl Store for CatalogStore {
    fn runner(&self) -> Runner {
        Runner::Emulation
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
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
        vec![self.game.clone()]
    }
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        (*self.game.app_name == *app).then(|| self.game.clone())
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
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, app: &str, args: RemoveArgs) -> Result<()> {
        self.removed
            .lock()
            .push((app.to_string(), args.delete_files));
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

/// "Remove from library" on a RomM game that was never downloaded reaches
/// the store, which excludes it from future syncs; deleting files of a game
/// that has none is still refused.
#[test]
fn removes_an_emulation_game_that_was_never_downloaded() {
    isolate_paths();
    let catalog = Arc::new(CatalogStore {
        game: Arc::new(
            GameInfo {
                runner: Some(Runner::Emulation),
                app_name: "romm:42".into(),
                title: "Blinx".into(),
                installable: true,
                ..Default::default()
            }
            .finalize(),
        ),
        removed: parking_lot::Mutex::default(),
    });
    let store: irori_core::DynStore = catalog.clone();
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));
    let id = irori_core::GameId::new(Runner::Emulation, "romm:42");

    let delete = RemoveArgs {
        delete_files: true,
        ..Default::default()
    };
    let refused = rt.block_on(b.uninstall(&id, delete)).unwrap_err();
    assert!(
        format!("{refused:#}").contains("not installed"),
        "{refused:#}"
    );
    assert!(catalog.removed.lock().is_empty());

    let forget = RemoveArgs {
        delete_files: false,
        ..Default::default()
    };
    rt.block_on(b.uninstall(&id, forget)).unwrap();
    assert_eq!(
        *catalog.removed.lock(),
        vec![("romm:42".to_string(), false)]
    );
}

#[test]
fn backend_uninstall_keep_in_library_preserves_activity_stats_and_allows_removing_kept_recomp() {
    isolate_paths();
    struct KeepStore {
        runner: Runner,
        game: parking_lot::Mutex<Option<Arc<GameInfo>>>,
    }
    #[irori_core::async_trait]
    impl irori_core::Store for KeepStore {
        fn runner(&self) -> Runner {
            self.runner.clone()
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<irori_core::UserInfo> {
            None
        }
        fn login_flow(&self) -> irori_core::LoginFlow {
            irori_core::LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<irori_core::UserInfo> {
            anyhow::bail!("unused")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.game.lock().iter().cloned().collect()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.game
                .lock()
                .as_ref()
                .filter(|g| g.app_name == app_name)
                .cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
            Ok(Default::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &irori_core::InstallInfoQuery,
        ) -> anyhow::Result<irori_core::InstallInfo> {
            anyhow::bail!("unused")
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &irori_core::InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &irori_core::UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> anyhow::Result<()> {
            let mut slot = self.game.lock();
            if args.keep_in_library {
                if let Some(g) = slot.as_mut()
                    && g.app_name == app_name
                {
                    let mut next = (**g).clone();
                    next.is_installed = false;
                    next.install = None;
                    *g = Arc::new(next);
                }
            } else {
                *slot = None;
            }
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
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("unused")
        }
    }

    let make = |runner: Runner, app: &str, title: &str| {
        Arc::new(KeepStore {
            runner: runner.clone(),
            game: parking_lot::Mutex::new(Some(Arc::new(
                GameInfo {
                    runner: Some(runner),
                    app_name: app.into(),
                    title: title.into(),
                    is_installed: true,
                    installable: true,
                    ..Default::default()
                }
                .finalize(),
            ))),
        })
    };
    let sideload = make(Runner::Sideload, "man1", "Manual Game");
    let recomp = make(Runner::Recomp, "shipwright", "Ship of Harkinian");
    let stores: Vec<irori_core::DynStore> = vec![sideload.clone(), recomp.clone()];
    let b = Backend::start_headless(move |_, _| stores).unwrap();
    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));

    let sid = irori_core::GameId::new(Runner::Sideload, "man1");
    let rid = irori_core::GameId::new(Runner::Recomp, "shipwright");
    b.userdata.record_launch(&sid, 10);
    b.userdata.record_launch(&rid, 10);
    b.userdata.record_session(&sid, 3600);
    b.userdata.record_session(&rid, 7200);
    b.userdata.set_favourite(&sid, true);
    b.userdata.set_favourite(&rid, true);

    let keep_args = RemoveArgs {
        delete_files: true,
        keep_in_library: true,
        ..Default::default()
    };
    rt.block_on(b.uninstall(&sid, keep_args)).unwrap();
    rt.block_on(b.uninstall(&rid, keep_args)).unwrap();
    b.rebuild_library();

    // Both remain in library as uninstalled, with playtime & favourites intact,
    // while recent list forgets them.
    assert!(!b.game(&sid).unwrap().is_installed);
    assert!(!b.game(&rid).unwrap().is_installed);
    let snap = b.userdata.snapshot();
    assert_eq!(
        snap.playtime.get(&sid.key()).map(|p| p.total_minutes),
        Some(60)
    );
    assert_eq!(
        snap.playtime.get(&rid.key()).map(|p| p.total_minutes),
        Some(120)
    );
    assert!(snap.favourites.contains(&sid.key()));
    assert!(snap.favourites.contains(&rid.key()));
    assert!(!snap.recent.contains(&sid.key()));
    assert!(!snap.recent.contains(&rid.key()));

    // Removing the already-uninstalled kept Recomp entry succeeds through Backend::uninstall.
    let drop_args = RemoveArgs {
        delete_files: false,
        keep_in_library: false,
        ..Default::default()
    };
    rt.block_on(b.uninstall(&rid, drop_args)).unwrap();
    b.rebuild_library();
    assert!(b.game(&rid).is_none());
    assert_eq!(
        b.userdata
            .snapshot()
            .playtime
            .get(&rid.key())
            .map(|p| p.total_minutes),
        Some(120)
    );
}

#[cfg(unix)]
#[test]
fn default_prefix_switch_detects_initialized_unpinned_games_and_preserves_saves() {
    use std::os::unix::fs::PermissionsExt as _;

    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let prefixes_root = dir.path().join("Prefixes");
    let hades_pfx = prefixes_root.join("Hades II");
    let pinned_pfx = prefixes_root.join("PinnedCustom");
    let shared_pfx = prefixes_root.join("Default");
    std::fs::create_dir_all(hades_pfx.join("drive_c")).unwrap();
    std::fs::write(hades_pfx.join("system.reg"), "").unwrap();
    std::fs::create_dir_all(pinned_pfx.join("drive_c")).unwrap();
    std::fs::write(pinned_pfx.join("system.reg"), "").unwrap();

    let make_game = |app_name: &str, title: &str| {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Sideload),
                app_name: app_name.into(),
                title: title.into(),
                is_installed: true,
                install: Some(irori_core::InstalledInfo {
                    install_path: dir.path().join(app_name).display().to_string(),
                    platform: InstallPlatform::Windows,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let g_hades = make_game("hades-2-pfx", "Hades II");
    let g_uninit = make_game("celeste-uninit", "Celeste");
    let g_pinned = make_game("pinned-game", "Pinned Game");
    let id_hades = g_hades.id();
    let id_uninit = g_uninit.id();
    let id_pinned = g_pinned.id();

    let store: irori_core::DynStore = Arc::new(ListStore {
        runner: Runner::Sideload,
        games: vec![g_hades, g_uninit, g_pinned],
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));

    b.settings.update_app(|a| {
        a.default_wine_prefix_dir = prefixes_root.display().to_string();
        a.game.wine_prefix.clear();
        a.game.disable_umu = true;
    });
    b.settings.set_game_value(
        &id_pinned,
        "winePrefix",
        Some(serde_json::Value::String(pinned_pfx.display().to_string())),
    );

    // `all_prefix_choices` includes every initialized prefix without excluding any game.
    let choices = b.all_prefix_choices();
    assert!(choices.iter().any(|c| c.path == hades_pfx));
    assert!(choices.iter().any(|c| c.path == pinned_pfx));

    // Only `Hades II` is unpinned AND has an initialized prefix on disk.
    let shared_str = shared_pfx.display().to_string();
    let affected = rt.block_on(b.games_affected_by_default_prefix_change(Some(&shared_str)));
    assert_eq!(affected.len(), 1);
    assert_eq!(affected[0].id, id_hades);
    assert_eq!(affected[0].current_prefix, hades_pfx);

    // Switching with `keep_existing` pins Hades II to its old prefix and leaves Celeste inheriting Shared.
    b.switch_default_wine_prefix(Some(shared_str.clone()), &affected);
    assert_eq!(b.settings.app().game.wine_prefix, shared_str);
    assert!(b.settings.overrides(&id_hades).is_overridden("winePrefix"));
    assert_eq!(
        b.settings.game(&id_hades).wine_prefix,
        hades_pfx.display().to_string()
    );
    assert!(!b.settings.overrides(&id_uninit).is_overridden("winePrefix"));
    assert_eq!(b.settings.game(&id_uninit).wine_prefix, shared_str);

    // `create_wine_prefix` with `prefix: None` inherits the active shared default prefix.
    let fake_wine = dir.path().join("wine");
    std::fs::write(
        &fake_wine,
        "#!/bin/sh\nmkdir -p \"$WINEPREFIX/drive_c\" \"$WINEPREFIX/dosdevices\"\ntouch \"$WINEPREFIX/system.reg\" \"$WINEPREFIX/user.reg\" \"$WINEPREFIX/userdef.reg\"\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let fake_wineserver = dir.path().join("wineserver");
    std::fs::write(&fake_wineserver, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake_wineserver, std::fs::Permissions::from_mode(0o755)).unwrap();
    let wine = irori_core::WineInstallation {
        bin: fake_wine.display().to_string(),
        name: "Fake Wine".into(),
        wineserver: Some(fake_wineserver.display().to_string()),
        kind: irori_core::WineKind::Wine,
        ..Default::default()
    };
    assert!(irori_runtime::discovery::is_usable(&wine));
    let created = rt
        .block_on(b.create_wine_prefix(
            "Silksong",
            Some(wine),
            None,
            irori_core::process::CancellationToken::new(),
        ))
        .unwrap();
    assert_eq!(created.prefix, shared_pfx);

    // Switching back to Per-game without `keep_existing` updates unpinned Celeste directly.
    b.switch_default_wine_prefix(None, &[]);
    assert!(b.settings.app().game.wine_prefix.is_empty());
    assert!(b.settings.game(&id_uninit).wine_prefix.is_empty());
    assert_eq!(
        b.settings.game(&id_hades).wine_prefix,
        hades_pfx.display().to_string()
    );
}

#[test]
fn apply_extra_component_update_errors_when_unhandled() {
    isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let rt = b.runtime();
    let err = rt
        .block_on(b.apply_extra_component_update_hook(
            "anr-fg:unknown:game",
            Arc::new(|_| {}),
            irori_core::process::CancellationToken::new(),
        ))
        .expect_err("unhandled satellite component update must error");
    assert!(
        err.to_string().contains("anr-fg:unknown:game"),
        "unexpected error: {err}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn scenario_execution_preview_uses_selected_environment_platform_and_inactive_gamescope() {
    use irori_core::{GameId, InstalledInfo};
    use serde_json::json;
    isolate_paths();
    let folder = tempfile::tempdir().unwrap();
    let cwd = folder.path().join("working folder");
    std::fs::create_dir(&cwd).unwrap();
    let make = |name: &str| {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Sideload),
                app_name: name.into(),
                title: name.into(),
                is_installed: true,
                flatpak_app_id: (name == "preview-flatpak").then(|| "org.example.Sample".into()),
                ms_store_aumid: (name == "preview-store").then(|| "Example_000!App".into()),
                install: Some(InstalledInfo {
                    platform: if name == "preview-store" {
                        InstallPlatform::Windows
                    } else {
                        InstallPlatform::Linux
                    },
                    install_path: folder.path().display().to_string(),
                    executable: "game with spaces".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let store = ListStore {
        runner: Runner::Sideload,
        games: vec![
            make("preview-local"),
            make("preview-flatpak"),
            make("preview-store"),
        ],
    };
    let steam = ListStore::store(Runner::Steam, &[("882329", "Steam example")]);
    let b = Backend::start_for_tests(move |_, _| vec![Arc::new(store), steam]).unwrap();
    b.set_working_offline(true);
    let steam_id = GameId::new(Runner::Steam, "882329");
    let local = GameId::new(Runner::Sideload, "preview-local");
    let fp = GameId::new(Runner::Sideload, "preview-flatpak");
    let ms = GameId::new(Runner::Sideload, "preview-store");
    let rt = b.runtime();
    let preview = |id: &GameId| rt.block_on(b.how_it_starts(id));
    let timeout = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while (b.game(&ms).is_none() || b.game(&steam_id).is_none())
        && std::time::Instant::now() < timeout
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for id in [&local, &fp, &ms, &steam_id] {
        for (key, value) in [
            (
                "enviromentOptions",
                json!([{"key":"EXAMPLE_TOKEN","value":"fixture-value"},{"key":"NORMAL","value":"visible"}]),
            ),
            ("launcherArgs", json!(r#"--lang "pt BR""#)),
            ("iroriWorkingDir", json!(cwd)),
            ("nvidiaPrime", true.into()),
            ("useGameMode", true.into()),
        ] {
            b.settings.set_game_value(id, key, Some(value));
        }
    }
    let how = preview(&local).unwrap();
    assert!(
        how.env
            .iter()
            .any(|(k, v)| k == "EXAMPLE_TOKEN" && v == crate::how_it_starts::MASK)
    );
    assert!(how.env.iter().any(|(k, v)| k == "NORMAL" && v == "visible"));
    assert!(how.env.iter().any(|(k, v)| k == "DRI_PRIME" && v == "1"));
    assert!(!how.as_command().contains("fixture-value"));
    assert!(how.command.ends_with(&[
        folder.path().join("game with spaces").display().to_string(),
        "--lang".into(),
        "pt BR".into()
    ]));
    assert_eq!(
        how.command.iter().any(|s| s.ends_with("gamemoderun")),
        irori_runtime::has_gamemode_bin()
    );
    let flatpak = preview(&fp).unwrap();
    assert!(flatpak.command.ends_with(&[
        "run".into(),
        format!("--cwd={}", cwd.display()),
        "org.example.Sample".into(),
        "--lang".into(),
        "pt BR".into()
    ]));
    assert!(!flatpak.sandboxed);
    assert!(!flatpak.as_command().contains("fixture-value"));
    let steam = preview(&steam_id).unwrap();
    assert!(steam.handed_over && steam.command.is_empty() && steam.env.is_empty());
    let delegated = preview(&ms).unwrap();
    assert!(delegated.handed_over && delegated.without_wine);
    assert_eq!(
        delegated.command.last().unwrap(),
        r"shell:AppsFolder\Example_000!App"
    );
    assert!(delegated.env.is_empty());
    for key in ["nvidiaPrime", "useGameMode"] {
        b.settings.set_game_value(&local, key, Some(false.into()));
    }
    for enabled in [false, true, false] {
        b.settings.set_game_value(&local,"gamescope",Some(json!({
            "iroriEnabled":enabled,"enableUpscaling":true,"upscaleWidth":"1600","upscaleHeight":"900"
        })));
        let saved = b.settings.game(&local);
        assert_eq!(saved.gamescope.upscale_width, "1600");
        assert_eq!(saved.gamescope.upscale_height, "900");
        let expected = enabled && !irori_runtime::locations::is_gamescope_session();
        let result = preview(&local);
        if expected && which::which("gamescope").is_err() {
            assert!(result.unwrap_err().to_string().contains("gamescope"));
            continue;
        }
        let how = result.unwrap();
        assert_eq!(
            how.command.iter().any(|s| s.ends_with("gamescope")),
            expected
        );
        assert_eq!(
            how.command
                .windows(4)
                .any(|a| a == ["-W", "1600", "-H", "900"]),
            expected
        );
        assert!(!how.command.iter().any(|s| s.ends_with("gamemoderun")));
        assert!(!how.env.iter().any(|(k, v)| k == "DRI_PRIME" && v == "1"));
    }
}

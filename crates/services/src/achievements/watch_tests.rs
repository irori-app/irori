use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use irori_core::{
    Achievement, AchievementSignal, AchievementSource, Event, ExtraInfo, GameId, GameInfo,
    InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest, LaunchPlan, LoginFlow, Outcome,
    RemoveArgs, Runner, Store, UpdateRequest, UserInfo, async_trait,
};
use irori_settings_schema::{LaunchRequest, OpContext};
use parking_lot::Mutex;

use super::*;

pub(super) struct LocalFileStore {
    pub(super) install: Option<PathBuf>,
    pub(super) app: String,
    pub(super) watch_paths: Vec<PathBuf>,
    pub(super) achievements: Mutex<Vec<Achievement>>,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for LocalFileStore {
    fn runner(&self) -> Runner {
        if self.install.is_some() {
            Runner::Gog
        } else {
            Runner::Recomp
        }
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
        vec![Arc::new(GameInfo {
            runner: Some(self.runner()),
            install: self.install.as_ref().map(|root| irori_core::InstalledInfo {
                platform: InstallPlatform::Windows,
                install_path: root.display().to_string(),
                executable: "Game.exe".into(),
                ..Default::default()
            }),
            app_name: self.app.clone(),
            title: "ReXGlue Port".into(),
            is_installed: true,
            ..Default::default()
        })]
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        (app_name == self.app).then(|| self.games().remove(0))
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
    async fn achievements(&self, app_name: &str, _: &str) -> Result<Vec<Achievement>> {
        if app_name != self.app {
            return Ok(Vec::new());
        }
        Ok(self.achievements.lock().clone())
    }
    async fn achievement_signal(&self, app_name: &str) -> AchievementSignal {
        if app_name == self.app && self.install.is_none() {
            AchievementSignal::Files(self.watch_paths.clone())
        } else {
            AchievementSignal::None
        }
    }
}

pub(super) fn unlocked(id: &str, at: &str) -> Achievement {
    Achievement {
        id: id.into(),
        key: id.into(),
        visible: true,
        name: format!("Achievement #{id}"),
        unlocked_at: Some(at.into()),
        points: 15,
        source: Some(AchievementSource::LocalFile),
        ..Default::default()
    }
}

async fn wait_for_unlock_event(
    events: &mut tokio::sync::broadcast::Receiver<Event>,
    id: &GameId,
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
    tokio::time::timeout(Duration::from_secs(6), wait)
        .await
        .unwrap_or(false)
}

#[test]
fn apply_entry_preserves_counts_and_history_on_empty_read() {
    let mut index = AchievementIndex::default();
    let key = GameId::new(Runner::Recomp, "halo3").key();
    let initial = vec![
        unlocked("1", "2026-06-15T12:00:00Z"),
        unlocked("2", "2026-06-16T12:00:00Z"),
    ];
    AchievementStore::apply_entry(&mut index, key.clone(), &initial);
    let before = index.games.get(&key).unwrap().clone();
    assert_eq!(
        (before.total, before.unlocked, before.points_unlocked),
        (2, 2, 30)
    );

    // A later empty read (corrupt or missing local file) must not zero totals.
    AchievementStore::apply_entry(&mut index, key.clone(), &[]);
    let after = index.games.get(&key).unwrap();
    assert_eq!(after.total, 2);
    assert_eq!(after.unlocked, 2);
    assert_eq!(after.points_unlocked, 30);
    assert_eq!(after.history.len(), 2);
    assert_eq!(index.totals(|_| true, 5).games, 1);
}

#[test]
fn watcher_starts_before_achievements_dir_exists_and_works_offline() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("recomp-data").join("port1");
    std::fs::create_dir_all(&data_dir).unwrap();
    let future_ach_dir = data_dir.join("achievements");
    assert!(!future_ach_dir.exists());

    let app = "rexglue-live-first-unlock";
    let store = Arc::new(LocalFileStore {
        install: None,
        app: app.into(),
        watch_paths: vec![future_ach_dir.clone()],
        achievements: Mutex::new(Vec::new()),
    });
    let shared: irori_settings_schema::DynStore = store.clone();
    let backend = Backend::start_headless(move |_, _| vec![shared.clone()]).unwrap();
    backend
        .settings
        .update_app(|a| a.achievement_notices = true);
    backend
        .online
        .store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(!backend.is_online(), "test must run while offline");

    let id = GameId::new(Runner::Recomp, app);
    let mut events = backend.subscribe();
    let stop = tokio_util::sync::CancellationToken::new();
    let (watcher, game, until) = (backend.clone(), id.clone(), stop.clone());
    backend.runtime().spawn(async move {
        watcher
            .watch_achievements_with_settle(
                game,
                "ReXGlue Port".into(),
                until,
                Duration::from_millis(120),
            )
            .await;
    });

    // Give fs_watch a moment to attach to data_dir.
    std::thread::sleep(Duration::from_millis(250));

    // First unlock creates `achievements/4D5307E6.toml` from scratch while offline.
    store
        .achievements
        .lock()
        .push(unlocked("1", "2026-06-20T10:00:00Z"));
    std::fs::create_dir_all(&future_ach_dir).unwrap();
    let file = future_ach_dir.join("4D5307E6.toml");
    std::fs::write(&file, "[unlocked.1]\nfiletime = 134000000000000000\n").unwrap();

    let rt = backend.runtime();
    assert!(
        rt.block_on(wait_for_unlock_event(&mut events, &id)),
        "first unlock created during session must emit AchievementsUnlocked"
    );
    let live: Vec<String> = backend
        .take_live_unlocks(&id)
        .into_iter()
        .map(|a| a.id)
        .collect();
    assert_eq!(live, ["1"]);

    // Second unlock modifies the existing TOML file while notices are off:
    // still emits AchievementsUnlocked for live page refresh, without queuing a toast.
    backend
        .settings
        .update_app(|a| a.achievement_notices = false);
    store
        .achievements
        .lock()
        .push(unlocked("2", "2026-06-20T10:05:00Z"));
    std::fs::write(
        &file,
        "[unlocked.1]\nfiletime = 134000000000000000\n[unlocked.2]\nfiletime = 134000003000000000\n",
    )
    .unwrap();

    assert!(
        rt.block_on(wait_for_unlock_event(&mut events, &id)),
        "second unlock must emit AchievementsUnlocked even with notices off"
    );
    assert!(
        backend.take_live_unlocks(&id).is_empty(),
        "no toast/overlay queued when achievement_notices is off"
    );
    backend
        .settings
        .update_app(|a| a.achievement_notices = true);
    stop.cancel();
}

#[test]
fn non_recursive_watch_ignores_unrelated_subdirs_and_rearms_nested_user_dir() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let install_dir = tmp.path().join("games").join("halo3");
    let unrelated_dir = install_dir.join("assets").join("achievements");
    std::fs::create_dir_all(&unrelated_dir).unwrap();
    let nested_ach_dir = install_dir.join("user").join("achievements");

    let app = "rexglue-nested-nonrecursive";
    let store = Arc::new(LocalFileStore {
        install: None,
        app: app.into(),
        watch_paths: vec![nested_ach_dir.clone()],
        achievements: Mutex::new(Vec::new()),
    });
    let shared: irori_settings_schema::DynStore = store.clone();
    let backend = Backend::start_headless(move |_, _| vec![shared.clone()]).unwrap();
    backend
        .online
        .store(false, std::sync::atomic::Ordering::Relaxed);

    let id = GameId::new(Runner::Recomp, app);
    let mut events = backend.subscribe();
    let stop = tokio_util::sync::CancellationToken::new();
    let (watcher, game, until) = (backend.clone(), id.clone(), stop.clone());
    backend.runtime().spawn(async move {
        watcher
            .watch_achievements_with_settle(
                game,
                "Halo 3".into(),
                until,
                Duration::from_millis(120),
            )
            .await;
    });
    std::thread::sleep(Duration::from_millis(250));

    // Writing into an unrelated `<install>/assets/achievements` dir must NOT wake the watcher.
    store
        .achievements
        .lock()
        .push(unlocked("1", "2026-06-21T10:00:00Z"));
    std::fs::write(unrelated_dir.join("4D5307E6.toml"), "[unlocked.1]\n").unwrap();
    let rt = backend.runtime();
    let spurious = rt.block_on(async {
        tokio::time::timeout(Duration::from_millis(400), async {
            loop {
                match events.recv().await {
                    Ok(Event::AchievementsUnlocked(g)) if g == id => return true,
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return false,
                }
            }
        })
        .await
    });
    assert!(
        spurious.is_err(),
        "unrelated subdirectory named achievements must not trigger wakeup"
    );

    // Creating `user` first, then `user/achievements`, then writing the TOML
    // file re-arms non-recursive watches step by step and detects the unlock.
    std::fs::create_dir_all(install_dir.join("user")).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    std::fs::create_dir_all(&nested_ach_dir).unwrap();
    let file = nested_ach_dir.join("4D5307E6.toml");
    std::fs::write(&file, "[unlocked.1]\nfiletime = 134000000000000000\n").unwrap();
    assert!(
        rt.block_on(wait_for_unlock_event(&mut events, &id)),
        "re-armed non-recursive watch must detect unlock inside user/achievements"
    );

    // Subsequent edit inside the re-armed `user/achievements` dir also triggers.
    store
        .achievements
        .lock()
        .push(unlocked("2", "2026-06-21T10:05:00Z"));
    std::fs::write(&file, "[unlocked.1]\n[unlocked.2]\n").unwrap();
    assert!(
        rt.block_on(wait_for_unlock_event(&mut events, &id)),
        "subsequent write in re-armed user/achievements must trigger"
    );
    stop.cancel();
}

#[test]
fn after_session_emits_ui_refresh_from_empty_baseline_with_notices_off_and_on() {
    crate::tests::isolate_paths();
    let app = "rexglue-exit-flush";
    let store = Arc::new(LocalFileStore {
        install: None,
        app: app.into(),
        watch_paths: Vec::new(),
        achievements: Mutex::new(vec![unlocked("1", "2026-06-22T12:00:00Z")]),
    });
    let shared: irori_settings_schema::DynStore = store.clone();
    let backend = Backend::start_headless(move |_, _| vec![shared.clone()]).unwrap();
    backend
        .settings
        .update_app(|a| a.achievement_notices = false);
    backend
        .online
        .store(false, std::sync::atomic::Ordering::Relaxed);

    let id = GameId::new(Runner::Recomp, app);
    let mut events = backend.subscribe();
    let rt = backend.runtime();

    // First unlock flushed on exit with notices off: emits AchievementsUnlocked, no Notice.
    rt.block_on(backend.after_session_achievements(&id, "ReXGlue Port"));
    let mut saw_unlocked = false;
    let mut saw_notice = false;
    while let Ok(ev) = events.try_recv() {
        match ev {
            Event::AchievementsUnlocked(g) if g == id => saw_unlocked = true,
            Event::Notice(_) => saw_notice = true,
            _ => {}
        }
    }
    assert!(
        saw_unlocked,
        "after_session_achievements must emit AchievementsUnlocked on exit flush"
    );
    assert!(
        !saw_notice,
        "after_session_achievements must not emit Notice when achievement_notices is off"
    );

    // Second unlock flushed on exit with notices on: emits both AchievementsUnlocked and Notice.
    backend
        .settings
        .update_app(|a| a.achievement_notices = true);
    store
        .achievements
        .lock()
        .push(unlocked("2", "2026-06-22T12:05:00Z"));
    rt.block_on(backend.after_session_achievements(&id, "ReXGlue Port"));
    saw_unlocked = false;
    saw_notice = false;
    while let Ok(ev) = events.try_recv() {
        match ev {
            Event::AchievementsUnlocked(g) if g == id => saw_unlocked = true,
            Event::Notice(_) => saw_notice = true,
            _ => {}
        }
    }
    assert!(saw_unlocked);
    assert!(saw_notice);
}

#[test]
fn stopping_during_settle_joins_the_watcher_before_the_final_read() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("game.toml");
    let app = "rexglue-joined-watch";
    let store = Arc::new(LocalFileStore {
        install: None,
        app: app.into(),
        watch_paths: vec![file.clone()],
        achievements: Mutex::new(vec![unlocked("OLD", "2026-06-21T10:00:00Z")]),
    });
    let shared: irori_settings_schema::DynStore = store.clone();
    let backend = Backend::start_headless(move |_, _| vec![shared.clone()]).unwrap();
    backend
        .settings
        .update_app(|s| s.achievement_notices = true);
    backend
        .online
        .store(false, std::sync::atomic::Ordering::Relaxed);
    let id = GameId::new(Runner::Recomp, app);
    let mut events = backend.subscribe();
    backend.runtime().block_on(async {
        let watch = backend
            .spawn_live_achievements(&id, "Test", true)
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !backend
                .cached_achievement_index()
                .games
                .contains_key(&id.key())
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        store
            .achievements
            .lock()
            .push(unlocked("NEW", "2026-06-21T10:01:00Z"));
        std::fs::write(&file, "[unlocked.NEW]").unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        tokio::time::timeout(Duration::from_secs(1), watch.stop())
            .await
            .unwrap();
        assert!(backend.take_live_unlocks(&id).is_empty());
        backend.after_session_achievements(&id, "Test").await;
        backend.after_session_achievements(&id, "Test").await;
    });
    let (mut unlocks, mut notices) = (0, 0);
    while let Ok(event) = events.try_recv() {
        match event {
            Event::AchievementsUnlocked(game) if game == id => unlocks += 1,
            Event::Notice(_) => notices += 1,
            _ => {}
        }
    }
    assert_eq!((unlocks, notices), (1, 1));
}

#[test]
fn store_fallback_and_first_offline_save_share_one_answer_across_views() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path();
    std::fs::write(game.join("steam_emu.ini"), "[Settings]\nAppId=480").unwrap();
    std::fs::write(game.join("Game.exe"), "").unwrap();
    std::fs::write(game.join("steam_api64.dll"), "").unwrap();
    let save = game.join("user_stats.ini");
    let app = "offline-source-priority";
    let store = Arc::new(LocalFileStore {
        app: app.into(),
        install: Some(game.to_owned()),
        watch_paths: vec![],
        achievements: Mutex::new(vec![unlocked("store", "2026-01-02T00:00:00Z")]),
    });
    let backend = Backend::start_headless(move |_, _| vec![store.clone()]).unwrap();
    backend
        .online
        .store(false, std::sync::atomic::Ordering::Relaxed);
    backend.settings.update_app(|app| {
        app.file_achievements = true;
        app.achievement_notices = false;
    });
    let id = GameId::new(Runner::Gog, app);
    let language = backend.settings.app().ui_language.clone();
    let rt = backend.runtime();
    let query = || rt.block_on(backend.achievements(&id, &language)).unwrap();
    for text in ["", "[Stats]\nPlayTime=60"] {
        std::fs::write(&save, text).unwrap();
        assert_eq!(query()[0].id, "store");
    }
    let mut events = backend.subscribe();
    let active = backend.watch_achievement_progress(&id);
    let watcher = rt
        .block_on(backend.spawn_live_achievements(&id, "Test game", false))
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    for _ in 0..20 {
        std::fs::write(
            &save,
            "[Achievements]\nWIN={unlocked=true, time=1700000000}\nNEXT={unlocked=false}",
        )
        .unwrap();
    }
    // A user opens the page and starts a library scan while writes are settling.
    // Neither may consume the first notification before the worker sees it.
    assert_eq!(query().len(), 2);
    assert_eq!(rt.block_on(backend.scan_achievements(vec![id.clone()])), 1);
    assert!(rt.block_on(wait_for_unlock_event(&mut events, &id)));
    let desktop = query();
    let overlay = query();
    assert!(Arc::ptr_eq(&desktop, &overlay));
    assert!(Achievement::partial_list(&desktop));
    assert_eq!(desktop.len(), 2);
    assert_eq!(desktop.iter().filter(|a| a.is_unlocked()).count(), 1);
    assert!(backend.achievement_progress(&id).is_none());
    assert!(backend.take_live_unlocks(&id).is_empty());
    let index = backend.cached_achievement_index();
    assert_eq!(index.games[&id.key()].history.len(), 1);
    assert_eq!(index.archived[&id.key()][""].history[0].id, "store");
    rt.block_on(watcher.stop());
    rt.block_on(backend.after_session_achievements(&id, "Test game"));
    assert!(Arc::ptr_eq(&index, &backend.cached_achievement_index()));
    assert!(backend.published_achievements(&id, &language).is_some());
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(event, Event::AchievementsUnlocked(game) if game == id));
    }
    drop(active);
    assert!(backend.published_achievements(&id, &language).is_none());
}

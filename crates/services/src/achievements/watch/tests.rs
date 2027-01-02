use super::*;
use crate::file_achievements::{FileSession, discover};
use std::fs;
use std::path::Path;

fn files(dir: &Path) -> FileSession {
    fs::create_dir_all(dir.join(".1911")).unwrap();
    fs::write(dir.join("steam_appid.txt"), "480").unwrap();
    let game = GameFiles {
        install_dir: dir.to_owned(),
        windows: true,
        ..Default::default()
    };
    let host = discover::HostDirs {
        appdata: Some(dir.to_owned()),
        ..Default::default()
    };
    FileSession::new(discover::Session::open(&game, &host, "english").unwrap())
}

#[test]
fn idle_coverage_disarms_the_deadline_and_writes_cannot_delay_recovery() {
    let mut fallback = None;
    schedule(&mut fallback, false, LIVE_FILES);
    assert_eq!(fallback, None);
    schedule(&mut fallback, true, LIVE_FILES);
    let first = fallback.unwrap();
    for _ in 0..20 {
        schedule(&mut fallback, true, LIVE_FILES);
        assert_eq!(fallback, Some(first));
    }
    schedule(&mut fallback, false, LIVE_FILES);
    assert_eq!(fallback, None);
}

#[test]
fn confirmation_closes_the_registration_gap_and_incomplete_writes_retry_only_three_times() {
    let tmp = tempfile::tempdir().unwrap();
    let save = tmp.path().join("user_stats.ini");
    let second = tmp.path().join("SteamData/user_stats.ini");
    let local = files(tmp.path());
    assert!(local.answer().is_none());
    fs::create_dir(tmp.path().join("SteamData")).unwrap();
    fs::write(&save, "[ACHIEVEMENTS]\nA={unlocked=true}").unwrap();
    fs::write(&second, "[ACHIEVEMENTS]\nB={unlocked=true}").unwrap();
    let mut session = Session::open(Some(local), AchievementSignal::None, false);
    assert_eq!(session.read(Read::Confirm), (true, false));
    let answer = |s: &Session| s.local.as_ref().unwrap().answer().unwrap();
    assert_eq!(answer(&session).list.len(), 2);
    // If the watcher rereads unrelated B it will encounter a missing file
    // and get stuck retrying even when A becomes valid again.
    fs::remove_file(second).unwrap();
    fs::write(&save, "").unwrap();
    let changed = || {
        Read::Changes(irori_file_achievements::watch::Batch {
            paths: [save.clone()].into(),
            ..Default::default()
        })
    };
    session.read(changed());
    for _ in 0..3 {
        assert!(session.has_retry());
        session.read(Read::Retry);
    }
    assert!(!session.has_retry());
    assert_eq!(answer(&session).list.len(), 2);
    fs::write(&save, "[ACHIEVEMENTS]\nC={unlocked=true}").unwrap();
    session.read(changed());
    assert!(!session.local.as_ref().unwrap().transient_error());
    assert!(answer(&session).list.iter().any(|a| a.id == "C"));
    assert!(answer(&session).list.iter().any(|a| a.id == "B"));
}

#[test]
fn first_offline_extensionless_save_updates_the_page_and_atomic_replacement_does_not_repeat() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let local = files(tmp.path());
    assert!(local.answer().is_none());
    check_first_save(
        local,
        tmp.path().join(".1911/480/achievement"),
        "live-first-1911",
    );
}

#[test]
fn manual_app_id_allows_the_first_wine_save_to_establish_the_profile() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path().join("pfx");
    let roaming = prefix.join("drive_c/users/steamuser/AppData/Roaming/.1911");
    fs::create_dir_all(&roaming).unwrap();
    let game = GameFiles {
        install_dir: tmp.path().to_owned(),
        prefix: Some(prefix),
        chosen_app_id: Some(480),
        windows: true,
        ..Default::default()
    };
    let local = FileSession::new(
        discover::Session::open(&game, &discover::HostDirs::default(), "english").unwrap(),
    );
    assert!(local.answer().unwrap().list.is_empty());
    check_first_save(local, roaming.join("480/achievement"), "live-manual-1911");
}

fn check_first_save(local: FileSession, save: std::path::PathBuf, app: &str) {
    let backend = Backend::start_headless(|_, _| Vec::new()).unwrap();
    backend
        .settings
        .update_app(|s| s.achievement_notices = true);
    backend
        .online
        .store(false, std::sync::atomic::Ordering::Relaxed);
    let id = GameId::new(Runner::Sideload, app);
    let stop = CancellationToken::new();
    let (b, game, until) = (backend.clone(), id.clone(), stop.clone());
    let mut events = backend.subscribe();
    fs::create_dir_all(save.parent().unwrap()).unwrap();
    // The save appeared between discovery and attaching the OS guard.
    fs::write(&save, "WIN 1 1700000000\n").unwrap();
    let task = backend.spawn(async move {
        let mut live = Live {
            backend: &b,
            id: &game,
            title: "Offline",
            language: b.settings.app().ui_language.clone(),
            request: None,
            signal: AchievementSignal::None,
            store_baseline: false,
            store_fail_streak: 0,
            local_baseline: false,
            local_identity: None,
        };
        live.run(
            Some(local),
            &mut b.subscribe(),
            &until,
            Duration::from_millis(50),
        )
        .await
    });
    let rt = backend.runtime();
    let wait = |events: &mut tokio::sync::broadcast::Receiver<Event>| {
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if let Ok(Event::AchievementsUnlocked(game)) = events.recv().await
                        && game == id
                    {
                        return;
                    }
                }
            })
            .await
            .unwrap();
        });
    };
    wait(&mut events);
    assert_eq!(backend.take_live_unlocks(&id).len(), 1);
    backend
        .settings
        .update_app(|s| s.achievement_notices = false);
    let staged = save.with_extension("tmp");
    fs::write(&staged, "win 1 1700000000\nNEW 1 1700000001\n").unwrap();
    fs::rename(staged, &save).unwrap();
    wait(&mut events);
    assert!(backend.take_live_unlocks(&id).is_empty());
    assert_eq!(
        backend.cached_achievement_index().games[&id.key()].unlocked,
        2
    );
    stop.cancel();
    assert!(!rt.block_on(task).unwrap());
}

#[test]
fn progress_only_is_shared_once_without_a_notice_or_a_new_index_version() {
    crate::tests::isolate_paths();
    let backend = Backend::start_headless(|_, _| Vec::new()).unwrap();
    backend.settings.update_app(|s| {
        s.file_achievements = true;
        s.achievement_notices = true;
    });
    let id = GameId::new(Runner::Sideload, "live-local-progress");
    let answer = |progress| Answer {
        list: std::sync::Arc::new(vec![Achievement {
            id: "WIN".into(),
            progress: Some(progress),
            ..Default::default()
        }]),
        identity: Some("480:".into()),
        partial: true,
    };
    let publish = |answer: &Answer, announce| {
        backend
            .runtime()
            .block_on(backend.publish_unlocks(&id, "Offline", "en", answer, announce, false));
    };
    publish(&answer(0.1), Announce::Quietly);
    let index = backend.cached_achievement_index();
    let mut events = backend.subscribe();
    let latest = answer(0.5);
    publish(
        &latest,
        Announce::OverGame {
            native_overlay: false,
        },
    );
    publish(
        &latest,
        Announce::OverGame {
            native_overlay: false,
        },
    );
    let mut changed = 0;
    while let Ok(event) = events.try_recv() {
        match event {
            Event::AchievementProgressChanged(game) if game == id => changed += 1,
            Event::AchievementsUnlocked(game) if game == id => panic!("progress isn't an unlock"),
            _ => {}
        }
    }
    assert_eq!(changed, 1);
    assert!(backend.take_live_unlocks(&id).is_empty());
    assert!(std::sync::Arc::ptr_eq(
        &index,
        &backend.cached_achievement_index()
    ));
    let active = backend.session_answer(&id, "en").unwrap();
    assert!(std::sync::Arc::ptr_eq(&latest.list, &active.list));
    let interest = backend.watch_achievement_progress(&id);
    assert!(backend.achievement_store.has_interest(&id));
    drop(interest);
    assert!(!backend.achievement_store.has_interest(&id));
    backend.achievement_store.clear_session(&id);
    assert!(backend.session_answer(&id, "en").is_none());
}

#[test]
fn changing_the_app_id_publishes_a_silent_baseline_and_releases_a_lost_source() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let local = files(tmp.path());
    let app_id = tmp.path().join("steam_appid.txt");
    let other = tmp.path().join(".1911/481");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("achievement"), "HISTORY 1 1700000000\n").unwrap();
    let store_path = tmp.path().join("store.bin");
    let signal = AchievementSignal::Files(vec![store_path.clone()]);
    let mut session = Session::open(Some(local), signal.clone(), false);
    let backend = Backend::start_headless(|_, _| Vec::new()).unwrap();
    backend.settings.update_app(|s| {
        s.file_achievements = true;
        s.achievement_notices = true;
    });
    backend
        .online
        .store(false, std::sync::atomic::Ordering::Relaxed);
    let id = GameId::new(Runner::Sideload, "live-changing-app");
    let mut live = Live {
        backend: &backend,
        id: &id,
        title: "Offline",
        language: "en".into(),
        request: None,
        signal,
        store_baseline: false,
        store_fail_streak: 0,
        local_baseline: true,
        local_identity: None,
    };
    let mut events = backend.subscribe();
    let mut switch = |from, to: &str| {
        fs::write(&app_id, to).unwrap();
        session.read(Read::Changes(irori_file_achievements::watch::Batch {
            paths: [app_id.clone()].into(),
            ..Default::default()
        }));
        let ask = backend.runtime().block_on(live.refresh_local(
            &mut session,
            Some(from),
            &CancellationToken::new(),
        ));
        session.read(Read::Rebind);
        assert_eq!(
            session.targets_armed().iter().any(|t| t.path == store_path),
            ask
        );
        ask
    };
    assert!(!switch(480, "481"));
    let other = backend.session_answer(&id, "en").unwrap();
    assert!(other.list.iter().any(|a| a.id == "HISTORY"));
    assert!(backend.take_live_unlocks(&id).is_empty());
    assert!(switch(481, "480"));
    assert!(backend.session_answer(&id, "en").is_none());
    let mut updates = 0;
    while let Ok(event) = events.try_recv() {
        match event {
            Event::AchievementProgressChanged(game) if game == id => updates += 1,
            Event::AchievementsUnlocked(game) if game == id => panic!("history was replayed"),
            _ => {}
        }
    }
    assert_eq!(updates, 2);
}

#[test]
fn first_time_nonempty_partial_save_recovers_on_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let save = tmp.path().join("user_stats.ini");
    let local = files(tmp.path());
    let mut session = Session::open(Some(local), AchievementSignal::None, false);
    assert_eq!(session.read(Read::Confirm), (true, false));
    assert!(!session.has_retry());
    fs::write(&save, "[ACHIEVEMENTS]\nFIRST={").unwrap();
    session.read(Read::Changes(irori_file_achievements::watch::Batch {
        paths: [save.clone()].into(),
        ..Default::default()
    }));
    assert!(session.has_retry());
    assert!(session.local.as_ref().unwrap().answer().is_none());
    fs::write(&save, "[ACHIEVEMENTS]\nFIRST={unlocked=true}").unwrap();
    session.read(Read::Retry);
    assert!(!session.has_retry());
    let answer = session.local.as_ref().unwrap().answer().unwrap();
    assert!(
        answer
            .list
            .iter()
            .any(|a| a.id == "FIRST" && a.is_unlocked())
    );
}

#[test]
fn deleted_or_invalid_config_releases_stale_identity_and_falls_back_to_store() {
    crate::tests::isolate_paths();
    for (label, delete) in [("deleted", true), ("invalid", false)] {
        let tmp = tempfile::tempdir().unwrap();
        let app_id = tmp.path().join("steam_appid.txt");
        let save = tmp.path().join("user_stats.ini");
        fs::write(&save, "[ACHIEVEMENTS]\nLOCAL={unlocked=true}").unwrap();
        let local = files(tmp.path());
        assert_eq!(local.answer().unwrap().list[0].id, "LOCAL");
        let app = format!("live-lost-config-{label}");
        let store_path = tmp.path().join("store.bin");
        let store = std::sync::Arc::new(super::super::watch_tests::LocalFileStore {
            install: Some(tmp.path().to_owned()),
            app: app.clone(),
            watch_paths: vec![store_path.clone()],
            achievements: parking_lot::Mutex::new(vec![super::super::watch_tests::unlocked(
                "STORE_ACH",
                "2026-01-02T00:00:00Z",
            )]),
        });
        let signal = AchievementSignal::Files(vec![store_path.clone()]);
        let mut session = Session::open(Some(local), signal.clone(), true);
        let backend = Backend::start_headless(move |_, _| vec![store.clone()]).unwrap();
        backend.settings.update_app(|s| {
            s.file_achievements = true;
            s.achievement_notices = true;
        });
        backend
            .online
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let id = GameId::new(Runner::Gog, app.as_str());
        let mut live = Live {
            backend: &backend,
            id: &id,
            title: "Fallback",
            language: "en".into(),
            request: None,
            signal,
            store_baseline: false,
            store_fail_streak: 0,
            local_baseline: false,
            local_identity: None,
        };
        let rt = backend.runtime();
        let stop = CancellationToken::new();
        assert!(!rt.block_on(live.refresh_local(&mut session, Some(480), &stop)));
        assert!(session.claimed);
        assert_eq!(live.local_identity.as_deref(), Some("480:"));
        assert_eq!(
            backend.session_answer(&id, "en").unwrap().list[0].id,
            "LOCAL"
        );

        if delete {
            fs::remove_file(&app_id).unwrap();
        } else {
            fs::write(&app_id, "not-an-id").unwrap();
        }
        session.read(Read::Changes(irori_file_achievements::watch::Batch {
            paths: [app_id.clone()].into(),
            ..Default::default()
        }));
        for _ in 0..3 {
            assert!(session.has_retry());
            session.read(Read::Retry);
        }
        assert!(!session.has_retry());
        let local_files = session.local.as_ref().unwrap();
        assert!(local_files.answer().is_none());
        assert!(!local_files.transient_error());

        let ask_store = rt.block_on(live.refresh_local(&mut session, Some(480), &stop));
        assert!(ask_store);
        assert!(!session.claimed);
        assert!(live.local_identity.is_none());
        assert!(backend.session_answer(&id, "en").is_none());

        session.read(Read::Rebind);
        assert!(session.targets_armed().iter().any(|t| t.path == store_path));

        rt.block_on(live.read_store(&stop));
        let entry = &backend.cached_achievement_index().games[&id.key()];
        assert!(entry.identity.is_none());
        assert!(entry.history.iter().any(|u| u.id == "STORE_ACH"));

        // Recreating the config later in the same session recovers local tracking.
        fs::write(&app_id, "480").unwrap();
        session.read(Read::Changes(irori_file_achievements::watch::Batch {
            paths: [app_id].into(),
            ..Default::default()
        }));
        let recovered = session.local.as_ref().unwrap();
        assert_eq!(recovered.app_id(), 480);
        assert!(
            recovered
                .answer()
                .unwrap()
                .list
                .iter()
                .any(|a| a.id == "LOCAL")
        );
    }
}

#[test]
fn native_overlay_suppresses_live_toast_by_default_while_updating_index() {
    crate::tests::isolate_paths();
    let backend = Backend::start_headless(|_, _| Vec::new()).unwrap();
    backend.settings.update_app(|s| {
        s.achievement_notices = true;
        s.achievement_toast.over_native_overlays = false;
    });
    let id = GameId::new(Runner::Steam, "native-overlay-dedupe");
    let rt = backend.runtime();

    let baseline = Answer {
        list: std::sync::Arc::new(vec![Achievement {
            id: "A1".into(),
            name: "First".into(),
            ..Default::default()
        }]),
        identity: None,
        partial: false,
    };
    rt.block_on(backend.publish_unlocks(
        &id,
        "Portal 2",
        "en",
        &baseline,
        Announce::Quietly,
        false,
    ));

    let mut events = backend.subscribe();
    let unlocked_first = Answer {
        list: std::sync::Arc::new(vec![Achievement {
            id: "A1".into(),
            name: "First".into(),
            unlocked_at: Some("2026-07-01T12:00:00Z".into()),
            ..Default::default()
        }]),
        identity: None,
        partial: false,
    };
    rt.block_on(backend.publish_unlocks(
        &id,
        "Portal 2",
        "en",
        &unlocked_first,
        Announce::OverGame {
            native_overlay: true,
        },
        false,
    ));

    let mut saw_unlock = false;
    while let Ok(event) = events.try_recv() {
        if matches!(event, Event::AchievementsUnlocked(ref game) if *game == id) {
            saw_unlock = true;
        }
    }
    assert!(saw_unlock);
    assert!(backend.take_live_unlocks(&id).is_empty());
    assert_eq!(
        backend.cached_achievement_index().games[&id.key()].unlocked,
        1
    );

    backend
        .settings
        .update_app(|s| s.achievement_toast.over_native_overlays = true);
    let unlocked_second = Answer {
        list: std::sync::Arc::new(vec![
            Achievement {
                id: "A1".into(),
                name: "First".into(),
                unlocked_at: Some("2026-07-01T12:00:00Z".into()),
                ..Default::default()
            },
            Achievement {
                id: "A2".into(),
                name: "Second".into(),
                unlocked_at: Some("2026-07-01T12:05:00Z".into()),
                ..Default::default()
            },
        ]),
        identity: None,
        partial: false,
    };
    rt.block_on(backend.publish_unlocks(
        &id,
        "Portal 2",
        "en",
        &unlocked_second,
        Announce::OverGame {
            native_overlay: true,
        },
        false,
    ));
    let queued = backend.take_live_unlocks(&id);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].id, "A2");
}

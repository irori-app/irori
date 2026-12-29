use super::*;

fn file(dir: &Path, name: &str) -> PathBuf {
    let f = dir.join(name);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, b"fixture").unwrap();
    f
}

#[test]
fn observation_stays_idle_without_allowed_installed_candidates() {
    let dir = tempfile::tempdir().unwrap();
    let make = |runner, name: &str, installed| {
        let mut game = GameInfo {
            runner: Some(runner),
            app_name: name.into(),
            is_installed: installed,
            ..Default::default()
        };
        game.install.get_or_insert_with(Default::default).executable =
            dir.path().join(name).to_string_lossy().into_owned();
        Arc::new(game.finalize())
    };
    let build = |games: &[Arc<GameInfo>]| {
        Programs::build(
            games.iter(),
            |_| None,
            |id| !matches!(id.app_name.as_ref(), "ignored.exe" | "ignored.iso"),
            Arc::new(Notify::new()),
            || panic!("excluded games must not load emulator settings"),
        )
    };
    assert!(build(&[]).is_none());
    for name in ["steam.exe", "absent.exe", "ignored.exe", "ignored.iso"] {
        file(dir.path(), name);
    }
    let games = [
        make(Runner::Steam, "steam.exe", true),
        make(Runner::Sideload, "absent.exe", false),
        make(Runner::Sideload, "missing.exe", true),
        make(Runner::Sideload, "ignored.exe", true),
        make(Runner::Emulation, "ignored.iso", true),
    ];
    assert!(build(&games).is_none());
}

#[test]
fn external_programs_need_unique_absolute_paths_or_a_matching_store_id() {
    let dir = tempfile::tempdir().unwrap();
    let exe = file(dir.path(), "one/game.exe");
    let other = file(dir.path(), "two/game.exe");
    let mut idx = Programs::default();
    let gog = GameId::new(Runner::Gog, "1");
    let epic = GameId::new(Runner::Legendary, "abc");
    idx.add(gog.clone(), &exe, false);
    assert_eq!(idx.identify(&exe, &[]), Some(gog));
    assert_eq!(idx.identify(&other, &[]), None);
    idx.add(epic.clone(), &exe, false);
    assert_eq!(idx.identify(&exe, &[]), None);
    assert_eq!(
        idx.identify(&exe, &["game".into(), "-epicapp=abc".into()]),
        Some(epic)
    );
    assert_eq!(
        idx.identify(&exe, &["game".into(), "-epicapp=xyz".into()]),
        None
    );
    let bad = file(dir.path(), "one/UnityCrashHandler64.exe");
    idx.add(GameId::new(Runner::Sideload, "bad"), &bad, false);
    assert_eq!(idx.identify(&bad, &[]), None);
}

#[test]
fn standalone_emulator_ambiguous_content_and_lookalikes_do_not_count() {
    let dir = tempfile::tempdir().unwrap();
    let a = file(dir.path(), "one/a game.iso");
    let b = file(dir.path(), "two/a game.iso");
    let exe = dir.path().join("retroarch.exe");
    let mut idx = Programs::default();
    for (id, p) in [("a", &a), ("b", &b)] {
        idx.add(GameId::new(Runner::Emulation, id), p, true);
    }
    let args = vec![
        "retroarch".into(),
        a.to_string_lossy().into_owned(),
        b.to_string_lossy().into_owned(),
    ];
    assert!(idx.identify(&exe, &args[..1]).is_none());
    assert!(idx.identify(&exe, &args).is_none());
    assert!(idx.identify(Path::new("editor"), &args[..2]).is_none());
    assert_eq!(
        idx.identify(&exe, &args[..2]),
        Some(GameId::new(Runner::Emulation, "a"))
    );
    idx.add(GameId::new(Runner::Emulation, "alias"), &a, true);
    assert!(idx.identify(&exe, &args[..2]).is_none());
}

#[test]
fn liveness_never_discovers_new_games() {
    let mut index = Programs::default();
    let game = GameId::new(Runner::Sideload, "test");
    let path = std::env::current_exe().unwrap();
    index.add(game.clone(), &path, false);
    assert!(index.scan(false).is_empty());
    let found = index.scan(true);
    assert!(
        found
            .iter()
            .any(|(g, id)| *g == game && id.pid == std::process::id())
    );
    index.active.get_mut(&std::process::id()).unwrap().0 = 1;
    assert!(
        !index
            .scan(false)
            .iter()
            .any(|(_, id)| id.pid == std::process::id())
    );
}

#[test]
fn configured_emulator_requires_content_and_rejects_multiple_roms() {
    let dir = tempfile::tempdir().unwrap();
    let mut idx = Programs::default();
    let emulator = file(dir.path(), "my_custom_runner");
    idx.engines.insert(normalized(&emulator));
    let first = file(dir.path(), "first.rom");
    let second = file(dir.path(), "second.rom");
    let id = GameId::new(Runner::Emulation, "a");
    idx.add(id.clone(), &first, true);
    idx.add(GameId::new(Runner::Emulation, "b"), &second, true);
    let args = [
        "runner".to_owned(),
        first.display().to_string(),
        second.display().to_string(),
    ];
    assert!(idx.identify(&emulator, &args[..1]).is_none());
    assert_eq!(idx.identify(&emulator, &args[..2]), Some(id));
    assert!(idx.identify(&emulator, &args).is_none());
}

#[test]
fn targeted_signal_discovers_only_the_requested_process() {
    let mut p = Programs::default();
    let id = GameId::new(Runner::Sideload, "local");
    p.add(id.clone(), &std::env::current_exe().unwrap(), false);
    let matches = p.signal(&[std::process::id()]);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].0, id);
    assert_eq!(matches[0].1.pid, std::process::id());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn file_open_without_window_requests_discovery_but_grants_no_session() {
    let dir = tempfile::tempdir().unwrap();
    let exe = file(dir.path(), "StarShooter");
    let mut game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "stars".into(),
        is_installed: true,
        ..Default::default()
    };
    game.install.get_or_insert_with(Default::default).executable =
        exe.to_string_lossy().into_owned();
    let game = Arc::new(game.finalize());
    let wake = Arc::new(Notify::new());
    let mut source = Programs::build(
        std::iter::once(&game),
        |_| None,
        |_| true,
        wake.clone(),
        || unreachable!(),
    )
    .unwrap();
    assert!(source.scan(true).is_empty());
    let _opened = std::fs::File::open(exe).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(1), wake.notified())
        .await
        .unwrap();
    assert!(source.signal(&[]).is_empty());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn file_notifications_rearm_after_replacement_and_skip_excluded_titles() {
    let dir = tempfile::tempdir().unwrap();
    let exe = file(dir.path(), "StarShooter");
    let excluded = file(dir.path(), "OtherGame");
    let mut index = Programs::default();
    let game = |name: &str| {
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: name.into(),
            ..Default::default()
        }
        .finalize()
        .id()
    };
    let id = game("stars");
    index.add(id.clone(), &exe, false);
    index.add(game("ignored"), &excluded, false);
    let mut files = files::LaunchFiles::collect(&index, |candidate| *candidate == id);
    let wake = Arc::new(Notify::new());
    files.arm(&wake);
    assert!(!files.degraded());
    std::fs::File::open(excluded).unwrap();
    let wait = |ms| tokio::time::timeout(std::time::Duration::from_millis(ms), wake.notified());
    assert!(wait(80).await.is_err());
    std::fs::rename(&exe, dir.path().join("old")).unwrap();
    wait(1000).await.unwrap();
    assert!(files.degraded());
    file(dir.path(), "StarShooter");
    files.arm(&wake);
    assert!(!files.degraded());
    std::fs::File::open(exe).unwrap();
    wait(1000).await.unwrap();
}

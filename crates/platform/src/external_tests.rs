use super::*;

fn file(dir: &Path, name: &str) -> PathBuf {
    let f = dir.join(name);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, b"fixture").unwrap();
    f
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

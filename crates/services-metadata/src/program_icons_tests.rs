use super::*;
use irori_core::{InstalledInfo, Runner};

fn game(app: &str, folder: &Path, exe: &str) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Sideload),
        app_name: app.into(),
        install: Some(InstalledInfo {
            install_path: folder.display().to_string(),
            executable: exe.into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn icon_png(program: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(program).ok()?;
    bytes
        .starts_with(b"MZ")
        .then(|| b"png of the icon".to_vec())
}

#[test]
fn games_without_art_get_their_programs_icon() {
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("games");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::write(games.join("a.exe"), b"MZ program").unwrap();
    std::fs::write(games.join("b.exe"), b"no icon here").unwrap();
    let icons = ProgramIcons::under(dir.path().join("cache"), icon_png);
    let a = game("a", &games, "a.exe");
    let b = game("b", &games, "b.exe");
    let mut covered = game("c", &games, "a.exe");
    covered.art_cover = Some("https://x/cover.jpg".into());
    let native = game("d", &games, "start.sh");
    let list: Vec<Arc<GameInfo>> = [&a, &b, &covered, &native]
        .into_iter()
        .map(|g| Arc::new(g.clone()))
        .collect();

    assert!(icons.refresh(&list));
    let mut shown = a.clone();
    icons.complete(&mut shown);
    let url = shown.program_icon.clone().unwrap();
    let path = url.strip_prefix("file://").unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"png of the icon");
    for g in [&b, &covered, &native] {
        let mut g = g.clone();
        icons.complete(&mut g);
        assert_eq!(g.program_icon, None, "{}", g.app_name);
    }

    // Nothing changed: nothing is read again, no rebuild is asked for.
    assert!(!icons.refresh(&list));
    // The index survives a restart.
    let again = ProgramIcons::under(dir.path().join("cache"), |_| None);
    let mut shown = a.clone();
    again.complete(&mut shown);
    assert_eq!(shown.program_icon.as_deref(), Some(url.as_str()));

    // A game that starts another program no longer shows the old icon.
    let mut moved = game("a", &games, "b.exe");
    icons.complete(&mut moved);
    assert_eq!(moved.program_icon, None);
}

#[test]
fn a_changed_program_is_read_again() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.exe"), b"plain").unwrap();
    let icons = ProgramIcons::under(dir.path().join("cache"), icon_png);
    let a = game("a", dir.path(), "a.exe");
    let list = vec![Arc::new(a.clone())];
    assert!(!icons.refresh(&list), "no icon: covers stay as they are");
    std::fs::write(dir.path().join("a.exe"), b"MZ a longer program").unwrap();
    assert!(icons.refresh(&list));
    let mut shown = a;
    icons.complete(&mut shown);
    assert!(shown.program_icon.is_some());
}

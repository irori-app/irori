use super::*;

fn game() -> FoundGame {
    FoundGame {
        title: "Celeste".into(),
        executable: "/games/Celeste/Celeste.exe".into(),
        platform: SideloadPlatform::Windows,
        args: String::new(),
        install_folder: Some("/games/Celeste".into()),
        icon: None,
        kind: FoundKind::Program,
        others: vec![
            (
                "/games/Celeste/Launcher.exe".into(),
                SideloadPlatform::Windows,
            ),
            ("/games/Celeste/celeste.sh".into(), SideloadPlatform::Linux),
        ],
    }
}

#[test]
fn a_rename_keeps_the_old_title_when_left_empty() {
    let mut g = game();
    rename(&mut g, "  Celeste Classic ");
    assert_eq!(g.title, "Celeste Classic");
    rename(&mut g, "   ");
    assert_eq!(g.title, "Celeste Classic");
}

#[test]
fn choosing_another_program_swaps_it_with_the_chosen_one() {
    let mut g = game();
    assert_eq!(programs_of(&g).len(), 3);
    assert!(choose_program(
        &mut g,
        Path::new("/games/Celeste/celeste.sh")
    ));
    assert_eq!(g.executable, PathBuf::from("/games/Celeste/celeste.sh"));
    assert_eq!(g.platform, SideloadPlatform::Linux);
    assert_eq!(
        programs_of(&g),
        [
            PathBuf::from("/games/Celeste/celeste.sh"),
            PathBuf::from("/games/Celeste/Celeste.exe"),
            PathBuf::from("/games/Celeste/Launcher.exe"),
        ]
    );
    // The program it has, or one from elsewhere, changes nothing.
    assert!(choose_program(
        &mut g,
        Path::new("/games/Celeste/celeste.sh")
    ));
    assert!(!choose_program(&mut g, Path::new("/bin/sh")));
    assert_eq!(g.others.len(), 2);
    // Nothing to choose between: no menu.
    g.others.clear();
    assert!(programs_of(&g).is_empty());
}

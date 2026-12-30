use irori_core::{InstalledInfo, Runner};

use super::*;

fn installed(runner: Runner, app: &str, path: &str) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        is_installed: true,
        install: Some(InstalledInfo {
            install_path: path.into(),
            ..Default::default()
        }),
        ..Default::default()
    })
}

#[test]
fn adds_each_folder_once_and_names_unnamed_ones() {
    let list = with_folder("/games", &[], "", "/run/media/me/SD card/").unwrap();
    assert_eq!(list[0].name, "SD card");
    assert!(with_folder("/games", &list, "Again", "/run/media/me/SD card").is_none());
    assert!(with_folder("/games", &list, "Default", "/games/").is_none());
    let list = with_folder("/games", &list, " Big ", "/mnt/big").unwrap();
    assert_eq!(list[1].name, "Big");
}

#[test]
fn counts_only_installed_games_irori_moves() {
    let folders = vec![
        LibraryFolder {
            name: String::new(),
            path: "/games".into(),
        },
        LibraryFolder {
            name: "SD".into(),
            path: "/sd".into(),
        },
    ];
    let mut not_installed = (*installed(Runner::Gog, "c", "/sd/C")).clone();
    not_installed.is_installed = false;
    let games = vec![
        installed(Runner::Gog, "a", "/games/GOG/A"),
        installed(Runner::Legendary, "b", "/sd/B"),
        Arc::new(not_installed),
        installed(Runner::Steam, "d", "/sd/D"),
        installed(Runner::Gog, "e", "/elsewhere/E"),
    ];
    let by = games_by_folder(&folders, games.into_iter());
    assert_eq!(by[0].len(), 1);
    assert_eq!(by[1].len(), 1);
    assert_eq!(&*by[1][0].app_name, "b");
}

#[test]
fn shortens_home_prefix_without_touching_sibling_paths() {
    use irori_core::paths::shorten_home_with;
    use std::path::Path;
    let home = Path::new("/home/edward");
    assert_eq!(
        shorten_home_with(Path::new("/home/edward/Games/Irori"), Some(home)),
        "~/Games/Irori"
    );
    assert_eq!(shorten_home_with(home, Some(home)), "~");
    assert_eq!(
        shorten_home_with(Path::new("/home/edward2/Games"), Some(home)),
        "/home/edward2/Games"
    );
    assert_eq!(
        shorten_home_with(Path::new("/run/media/deck/SD"), Some(home)),
        "/run/media/deck/SD"
    );
}

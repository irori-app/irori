use super::*;
use irori_core::{InstallPlatform, InstalledInfo};

fn installed(runner: Runner, app: &str, path: &str) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        is_installed: true,
        install: Some(InstalledInfo {
            install_path: path.into(),
            platform: InstallPlatform::Windows,
            ..Default::default()
        }),
        ..Default::default()
    })
}

#[test]
fn games_match_by_their_folder() {
    let library = vec![
        installed(Runner::Sideload, "mine", r"C:\Games\Hades"),
        installed(
            Runner::Launchers,
            "battlenet:pro",
            r"C:\Program Files (x86)\Overwatch\",
        ),
        installed(Runner::Gog, "1", "C:\\"),
    ];
    assert_eq!(
        same_folder(&library, Path::new(r"c:/program files (x86)/overwatch")),
        Some(GameId::new(Runner::Launchers, "battlenet:pro"))
    );
    // Added games and drive roots don't count.
    assert_eq!(same_folder(&library, Path::new(r"C:\Games\Hades")), None);
    assert_eq!(same_folder(&library, Path::new("C:/")), None);
}

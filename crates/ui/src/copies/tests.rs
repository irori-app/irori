use super::*;
use irori_core::InstalledInfo;

fn game(runner: Runner, app: &str, title: &str, file: Option<&str>) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        title: title.into(),
        install: file.map(|f| InstalledInfo {
            install_path: "/roms/snes".into(),
            executable: format!("/roms/snes/{f}"),
            ..Default::default()
        }),
        ..Default::default()
    })
}

#[test]
fn copies_with_one_title_are_told_apart_by_store() {
    let steam = game(Runner::Steam, "1", "Hades", None);
    let gog = game(Runner::Gog, "2", "HADES", None);
    let group = [steam.clone(), gog.clone()];
    assert_eq!(copy_label(&steam, &group, None).text(), "Steam");
    assert_eq!(copy_label(&gog, &group, None).text(), "GOG");
}

#[test]
fn copies_with_different_titles_show_their_own() {
    let a = game(Runner::Steam, "1", "Hades", None);
    let b = game(Runner::Gog, "2", "Hades: Deluxe Edition", None);
    let group = [a.clone(), b.clone()];
    assert_eq!(copy_label(&a, &group, None).text(), "Steam · Hades");
    assert_eq!(
        copy_label(&b, &group, None).text(),
        "GOG · Hades: Deluxe Edition"
    );
}

#[test]
fn roms_name_their_emulator_and_file() {
    let usa = game(
        Runner::Emulation,
        "a",
        "Chrono Trigger",
        Some("Chrono Trigger (USA).sfc"),
    );
    let eu = game(
        Runner::Emulation,
        "b",
        "Chrono Trigger",
        Some("Chrono Trigger (Europe).sfc"),
    );
    let group = [usa.clone(), eu.clone()];
    assert_eq!(
        copy_label(&usa, &group, Some("RetroArch · Snes9x")).text(),
        "RetroArch · Snes9x · Chrono Trigger (USA).sfc"
    );
    // Without a known emulator the store's name stands in.
    assert_eq!(
        copy_label(&eu, &group, None).text(),
        "Emulated · Chrono Trigger (Europe).sfc"
    );
    // A ROM beside a store copy still names its file; the store copy
    // needs nothing more.
    let steam = game(Runner::Steam, "1", "Chrono Trigger", None);
    let group = [steam.clone(), usa.clone()];
    assert_eq!(copy_label(&steam, &group, None).text(), "Steam");
    assert_eq!(
        copy_label(&usa, &group, None).detail.as_deref(),
        Some("Chrono Trigger (USA).sfc")
    );
    // The emulator is only ever a ROM's source.
    assert_eq!(
        copy_label(&steam, &group, Some("RetroArch")).source,
        "Steam"
    );
}

#[test]
fn two_copies_on_one_store_name_their_folders() {
    let folder = |app: &str, path: &str| {
        Arc::new(GameInfo {
            runner: Some(Runner::Sideload),
            app_name: app.into(),
            title: "Doom".into(),
            install: Some(InstalledInfo {
                install_path: path.into(),
                ..Default::default()
            }),
            ..Default::default()
        })
    };
    let (a, b) = (folder("a", "/games/Doom (GOG)"), folder("b", "/games/Doom"));
    let group = [a.clone(), b.clone()];
    assert_eq!(
        copy_label(&a, &group, None).text(),
        "Added manually · Doom (GOG)"
    );
    assert_eq!(copy_label(&b, &group, None).text(), "Added manually · Doom");
}

#[test]
fn copies_offer_play_or_install_unless_busy() {
    let installed = Arc::new(GameInfo {
        runner: Some(Runner::Gog),
        is_installed: true,
        ..Default::default()
    });
    let missing = game(Runner::Legendary, "2", "Hades", None);
    let steam = game(Runner::Steam, "3", "Hades", None);
    let launcher = game(Runner::Launchers, "ea:4", "Hades", None);
    assert_eq!(copy_action(&installed, false), Some(CopyAction::Play));
    assert_eq!(copy_action(&installed, true), None);
    assert_eq!(copy_action(&missing, false), Some(CopyAction::Install));
    assert_eq!(copy_action(&steam, false), Some(CopyAction::Install));
    assert_eq!(copy_action(&launcher, false), None);
}

#[test]
fn stores_name_each_copy_once_default_first() {
    let id = GameId::new(Runner::Gog, "a");
    assert_eq!(stores_of(&id, &[]), vec![Runner::Gog]);
    let copies = [
        GameId::new(Runner::Steam, "1"),
        GameId::new(Runner::Gog, "a"),
        GameId::new(Runner::Steam, "2"),
    ];
    assert_eq!(stores_of(&id, &copies), vec![Runner::Steam, Runner::Gog]);
}

#[test]
fn launcher_games_are_badged_by_their_launcher() {
    assert_eq!(launcher_id("battlenet:wow"), "battlenet");
    assert_eq!(
        launcher_id("xbox:Microsoft.Minesweeper_8wekyb3d8bbwe"),
        "xbox"
    );
    assert_eq!(launcher_id("plain"), "");
}

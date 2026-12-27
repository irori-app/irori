use super::*;
use irori_core::InstalledInfo;

fn game(app: &str, runner: Runner, f: impl FnOnce(&mut GameInfo)) -> Arc<GameInfo> {
    let mut g = GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        title: app.into(),
        ..Default::default()
    };
    f(&mut g);
    Arc::new(g.finalize())
}

fn installed(platform: InstallPlatform, bytes: u64) -> impl FnOnce(&mut GameInfo) {
    move |g| {
        g.is_installed = true;
        g.install = Some(InstalledInfo {
            platform,
            install_size_bytes: bytes,
            ..Default::default()
        });
    }
}

fn order(games: &[Arc<GameInfo>]) -> Vec<&str> {
    games.iter().map(|g| g.app_name.as_str()).collect()
}

#[test]
fn stores_follow_the_switcher_order() {
    let mut games = vec![
        game("a", Runner::Sideload, |_| {}),
        game("b", Runner::Gog, |_| {}),
        game("c", Runner::Legendary, |_| {}),
        game("d", Runner::Gog, |_| {}),
    ];
    let groups = group_by_store(&mut games);
    assert_eq!(order(&games), ["c", "b", "d", "a"]);
    let kinds: Vec<_> = groups
        .iter()
        .map(|g| (g.kind.clone(), g.range.len()))
        .collect();
    assert_eq!(
        kinds,
        [
            (GroupKind::Store(Runner::Legendary), 1),
            (GroupKind::Store(Runner::Gog), 2),
            (GroupKind::Store(Runner::Sideload), 1),
        ]
    );
}

#[test]
fn platforms_follow_the_build_that_runs_here() {
    let host = InstallPlatform::Linux;
    let both = game("both", Runner::Gog, |g| {
        g.platforms = vec![InstallPlatform::Windows, InstallPlatform::Linux];
    });
    assert_eq!(platform_section(&both, host), InstallPlatform::Linux);
    assert_eq!(
        platform_section(&both, InstallPlatform::Mac),
        InstallPlatform::Windows
    );
    // The build installed wins over what the store offers.
    let mut proton = (*both).clone();
    installed(InstallPlatform::Windows, 0)(&mut proton);
    assert_eq!(platform_section(&proton, host), InstallPlatform::Windows);
    let unnamed = game("x", Runner::Legendary, |_| {});
    assert_eq!(platform_section(&unnamed, host), InstallPlatform::Windows);
    let web = game("w", Runner::Sideload, |g| {
        g.browser_url = Some("https://example.org".into())
    });
    assert_eq!(platform_section(&web, host), InstallPlatform::Browser);

    let mut games = vec![web, both, unnamed];
    let groups = group_by_platform(&mut games, host);
    assert_eq!(order(&games), ["x", "both", "w"]);
    assert_eq!(groups.len(), 3);
}

#[test]
fn companies_by_name_with_unknown_last() {
    let made = |app: &str, dev: Option<&str>| {
        let dev = dev.map(str::to_string);
        game(app, Runner::Steam, move |g| g.developer = dev)
    };
    let mut games = vec![
        made("1", None),
        made("2", Some("valve")),
        made("3", Some("Supergiant Games")),
        made("4", Some("Valve ")),
    ];
    let groups = group_by_company(&mut games, Company::Developer);
    assert_eq!(order(&games), ["3", "2", "4", "1"]);
    let kinds: Vec<_> = groups.iter().map(|g| g.kind.clone()).collect();
    assert_eq!(
        kinds,
        [
            GroupKind::Company(Company::Developer, Some(Arc::from("Supergiant Games"))),
            GroupKind::Company(Company::Developer, Some(Arc::from("valve"))),
            GroupKind::Company(Company::Developer, None),
        ]
    );
}

#[test]
fn years_newest_first_with_unknown_last() {
    let out = |app: &str, date: Option<&str>| {
        let date = date.map(str::to_string);
        game(app, Runner::Gog, move |g| g.release_date = date)
    };
    let mut games = vec![
        out("a", Some("2015-05-19")),
        out("b", None),
        out("c", Some("2020-09-17")),
        out("d", Some("2015")),
        out("e", Some("bad")),
    ];
    let groups = group_by_year(&mut games);
    assert_eq!(order(&games), ["c", "a", "d", "b", "e"]);
    let kinds: Vec<_> = groups
        .iter()
        .map(|g| (g.kind.clone(), g.range.len()))
        .collect();
    assert_eq!(
        kinds,
        [
            (GroupKind::Year(Some(2020)), 1),
            (GroupKind::Year(Some(2015)), 2),
            (GroupKind::Year(None), 2),
        ]
    );
}

#[test]
fn playtime_bands_most_played_first() {
    assert_eq!(PlaytimeBand::of(0), PlaytimeBand::Never);
    assert_eq!(PlaytimeBand::of(59), PlaytimeBand::UnderAnHour);
    assert_eq!(PlaytimeBand::of(60), PlaytimeBand::OverAnHour);
    assert_eq!(PlaytimeBand::of(600), PlaytimeBand::Over10Hours);
    assert_eq!(PlaytimeBand::of(3000), PlaytimeBand::Over50Hours);
    assert_eq!(PlaytimeBand::of(6000), PlaytimeBand::Over100Hours);

    let mut user = UserData::default();
    let mut play = |app: &str, minutes: u64| {
        let key = irori_core::GameId::new(Runner::Gog, app).key();
        user.playtime.entry(key).or_default().total_minutes = minutes;
    };
    play("a", 30);
    play("c", 7000);
    let mut games = vec![
        game("a", Runner::Gog, |_| {}),
        game("b", Runner::Gog, |_| {}),
        game("c", Runner::Gog, |_| {}),
    ];
    let groups = group_by_playtime(&mut games, &user);
    assert_eq!(order(&games), ["c", "a", "b"]);
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[2].kind, GroupKind::Playtime(PlaytimeBand::Never));
}

#[test]
fn sizes_largest_first_then_unknown_then_not_installed() {
    let mut games = vec![
        game("none", Runner::Gog, |_| {}),
        game(
            "small",
            Runner::Gog,
            installed(InstallPlatform::Linux, GIB / 2),
        ),
        game(
            "unknown",
            Runner::Sideload,
            installed(InstallPlatform::Linux, 0),
        ),
        game(
            "big",
            Runner::Gog,
            installed(InstallPlatform::Windows, 120 * GIB),
        ),
        game(
            "mid",
            Runner::Gog,
            installed(InstallPlatform::Windows, 20 * GIB),
        ),
    ];
    let groups = group_by_size(&mut games);
    assert_eq!(order(&games), ["big", "mid", "small", "unknown", "none"]);
    let kinds: Vec<_> = groups.iter().map(|g| g.kind.clone()).collect();
    assert_eq!(
        kinds,
        [
            GroupKind::Size(SizeBand::Over100Gib),
            GroupKind::Size(SizeBand::Over10Gib),
            GroupKind::Size(SizeBand::Under1Gib),
            GroupKind::Size(SizeBand::Unknown),
            GroupKind::Size(SizeBand::NotInstalled),
        ]
    );
}

#[test]
fn group_by_system_orders_by_catalog_preserves_sort_and_puts_non_emulated_last() {
    let with_sys = |id: &'static str| {
        move |g: &mut GameInfo| {
            g.system = Some(id.into());
        }
    };
    let mut games = vec![
        game("pc-game", Runner::Steam, |_| {}),
        game("ps2-b", Runner::Emulation, with_sys("ps2")),
        game("custom-1", Runner::Emulation, with_sys("zzz-homebrew")),
        game("snes-a", Runner::Emulation, with_sys("snes")),
        game("ps2-a", Runner::Emulation, with_sys("ps2")),
        game("snes-b", Runner::Emulation, with_sys("snes")),
    ];
    let groups = group_by_system(&mut games);

    let snes_ix = irori_engines::systems::all()
        .iter()
        .position(|s| s.id == "snes")
        .unwrap();
    let ps2_ix = irori_engines::systems::all()
        .iter()
        .position(|s| s.id == "ps2")
        .unwrap();
    let (first_sys, second_sys, expected_order) = if snes_ix < ps2_ix {
        (
            "snes",
            "ps2",
            vec!["snes-a", "snes-b", "ps2-b", "ps2-a", "custom-1", "pc-game"],
        )
    } else {
        (
            "ps2",
            "snes",
            vec!["ps2-b", "ps2-a", "snes-a", "snes-b", "custom-1", "pc-game"],
        )
    };
    // Stable within each console section (ps2-b stays before ps2-a).
    assert_eq!(order(&games), expected_order);
    let kinds: Vec<_> = groups.iter().map(|g| g.kind.clone()).collect();
    assert_eq!(
        kinds,
        [
            GroupKind::System(Some(Arc::from(first_sys))),
            GroupKind::System(Some(Arc::from(second_sys))),
            GroupKind::System(Some(Arc::from("zzz-homebrew"))),
            GroupKind::System(None),
        ]
    );
}

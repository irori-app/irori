use super::*;
use irori_core::InstalledInfo;
use serde_json::json;

fn pc_game(title: &str, release_date: Option<&str>) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Gog),
        app_name: "test-game".into(),
        title: title.into(),
        platforms: vec![InstallPlatform::Windows],
        release_date: release_date.map(str::to_owned),
        ..Default::default()
    }
}

#[test]
fn supported_titles_table_invariants() {
    let titles = &*SUPPORTED_TITLES;
    assert!(
        titles.len() >= 250,
        "expected curated 1990-2003 catalog, got {} entries",
        titles.len()
    );
    for (idx, &entry) in titles.iter().enumerate() {
        assert!(!entry.is_empty(), "blank entry at index {idx}");
        assert!(
            entry.is_ascii() && entry == entry.to_ascii_lowercase(),
            "non-ASCII or uppercase entry: {entry:?}"
        );
        assert!(
            !entry.starts_with("the "),
            "leading 'the ' should be omitted from catalog: {entry:?}"
        );
        assert!(
            entry.split(' ').all(|w| !EXCLUDED_WORDS.contains(&w)),
            "forbidden remaster/addon token in catalog entry: {entry:?}"
        );
        if idx > 0 {
            assert!(
                titles[idx - 1] < entry,
                "catalog not strictly sorted/deduplicated at {idx}: {:?} >= {:?}",
                titles[idx - 1],
                entry
            );
        }
    }
}

#[test]
fn release_year_window_enforces_1990_to_2003_boundaries() {
    let g = pc_game("Age of Empires", None);
    assert!(!is_supported_game(&g, Some(1989)));
    assert!(is_supported_game(&g, Some(1990)));
    assert!(is_supported_game(&g, Some(1997)));
    assert!(is_supported_game(&g, Some(2003)));
    assert!(!is_supported_game(&g, Some(2004)));
    assert!(!is_supported_game(&g, Some(2019)));
}

#[test]
fn matches_classic_titles_editions_roman_numerals_aliases_and_alt_titles() {
    assert!(is_supported_game_info(&pc_game(
        "Command & Conquer™: Red Alert™ 2",
        Some("2000-10-23")
    )));
    assert!(is_supported_game_info(&pc_game(
        "C&C: Tiberian Sun",
        Some("1999-08-27")
    )));
    assert!(is_supported_game_info(&pc_game(
        "Caesar III",
        Some("1998-09-30")
    )));
    assert!(is_supported_game_info(&pc_game(
        "Heroes of Might and Magic III: Complete",
        None
    )));
    assert!(is_supported_game_info(&pc_game(
        "Command & Conquer Gold",
        Some("1997-02-28")
    )));
    assert!(is_supported_game_info(&pc_game(
        "The Curse of Monkey Island",
        Some("1997-10-31")
    )));
    assert!(is_supported_game_info(&pc_game(
        "Baldur’s Gate II: Shadows of Amn",
        Some("2000-09-21")
    )));
    assert!(is_supported_game_info(&pc_game(
        "RollerCoaster Tycoon Deluxe",
        Some("1999-03-31")
    )));

    // Sideloaded classic without release date or platforms still matches.
    let sideload = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "ra2-local".into(),
        title: "Command & Conquer: Red Alert 2".into(),
        ..Default::default()
    };
    assert!(is_supported_game_info(&sideload));

    // User-renamed game still matches via alt_titles.
    let mut renamed = pc_game("My Favorite RTS", Some("1998-03-31"));
    renamed.alt_titles = vec!["StarCraft: Brood War".into()];
    assert!(is_supported_game_info(&renamed));
}

#[test]
fn rejects_modern_remasters_reboots_sequels_and_addons() {
    // Rejected both with and without release date.
    for title in [
        "Age of Empires II: Definitive Edition",
        "Command & Conquer Remastered Collection",
        "Diablo II: Resurrected",
        "StarCraft: Remastered",
        "Baldur's Gate: Enhanced Edition",
        "Baldur's Gate II: Enhanced Edition",
        "Icewind Dale: Enhanced Edition",
        "Planescape: Torment: Enhanced Edition",
        "Stronghold: Definitive Edition",
        "Stronghold HD",
        "Stronghold Crusader HD",
        "Warcraft II: Remastered",
        "Fallout Soundtrack",
        "Diablo II Demo",
    ] {
        assert!(
            !is_supported_game(&pc_game(title, None), None),
            "undated remaster/addon must be rejected: {title}"
        );
        assert!(
            !is_supported_game(&pc_game(title, Some("2020-01-01")), Some(2020)),
            "dated remaster/addon must be rejected: {title}"
        );
    }

    // Sequels and non-DirectDraw entries never false-match.
    for (title, year) in [
        ("Fallout 3", Some(2008)),
        ("Fallout: New Vegas", Some(2010)),
        ("Diablo III", Some(2012)),
        ("Warcraft III: Reign of Chaos", Some(2002)),
        ("Command & Conquer: Generals", Some(2003)),
        ("Age of Empires III", Some(2005)),
        ("DOOM", Some(2016)),
        ("Cyberpunk 2077", Some(2020)),
    ] {
        assert!(
            !is_supported_game(&pc_game(title, None), year),
            "must not false-match: {title}"
        );
    }
}

#[test]
fn rejects_emulated_browser_flatpak_dlc_and_non_windows_games() {
    let mut emu = pc_game("StarCraft", Some("2000-06-13"));
    emu.runner = Some(Runner::Emulation);
    emu.system = Some("n64".into());
    assert!(!is_supported_game_info(&emu));

    let mut browser = pc_game("Fallout", Some("1997-10-10"));
    browser.browser_url = Some("https://example.invalid".into());
    assert!(!is_supported_game_info(&browser));

    let mut flatpak = pc_game("Diablo", Some("1996-12-31"));
    flatpak.flatpak_app_id = Some("org.example.Diablo".into());
    assert!(!is_supported_game_info(&flatpak));

    let mut dlc = pc_game("Age of Empires II", Some("1999-09-30"));
    dlc.is_dlc = true;
    assert!(!is_supported_game_info(&dlc));

    let mut linux_only = pc_game("Fallout", Some("1997-10-10"));
    linux_only.platforms = vec![InstallPlatform::Linux];
    assert!(!is_supported_game_info(&linux_only));

    let mut installed_linux = pc_game("Fallout", Some("1997-10-10"));
    installed_linux.is_installed = true;
    installed_linux.install = Some(InstalledInfo {
        platform: InstallPlatform::Linux,
        ..Default::default()
    });
    assert!(!is_supported_game_info(&installed_linux));

    let sideload_native = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "native".into(),
        title: "Fallout".into(),
        is_linux_native: true,
        ..Default::default()
    };
    assert!(!is_supported_game_info(&sideload_native));
}

#[test]
fn detect_ddraw_override_respects_dll_overrides_then_env_then_default() {
    let has_ddraw = |raw: &str| {
        raw.split(';').any(|part| {
            let names = part.split('=').next().unwrap_or("");
            names.split(',').any(|n| {
                let lower = n.trim().to_ascii_lowercase();
                lower.strip_suffix(".dll").unwrap_or(&lower) == "ddraw"
            })
        })
    };

    assert_eq!(
        detect_ddraw_override_in_json(None, None, has_ddraw),
        DdrawOverrideSource::Default
    );

    let env = json!([
        {"key": "WineDllOverrides", "value": "other=n;DDRAW.DLL=b"}
    ]);
    assert_eq!(
        detect_ddraw_override_in_json(None, Some(&env), has_ddraw),
        DdrawOverrideSource::WineDllOverridesEnv
    );

    let dlls = json!([
        {"dll": "DDraw.dll", "mode": "b,n"}
    ]);
    assert_eq!(
        detect_ddraw_override_in_json(Some(&dlls), Some(&env), has_ddraw),
        DdrawOverrideSource::DllOverrides("b,n".into())
    );
}

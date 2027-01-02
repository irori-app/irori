use gpui_kit::{Bounds, point, px, size};

use super::*;

#[test]
fn menu_max_height_fits_below_trigger_when_room_is_ample() {
    let visible = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1032.)));
    let rem = px(16.);
    let h = menu_max_height(visible, Some(px(290.)), rem);
    // 1032 - 290 - 1.75 * 16 = 714
    assert_eq!(h, px(714.));
    assert!(px(290.) + h < visible.bottom());
}

#[test]
fn menu_max_height_respects_linux_csd_visible_origin() {
    let visible = Bounds::new(point(px(20.), px(20.)), size(px(1880.), px(1040.)));
    let rem = px(16.);
    let h = menu_max_height(visible, Some(px(310.)), rem);
    // visible.bottom() = 1060; 1060 - 310 - 28 = 722
    assert_eq!(h, px(722.));
    assert!(px(310.) + h < visible.bottom());
}

#[test]
fn menu_max_height_falls_back_to_viewport_when_trigger_is_near_bottom() {
    let visible = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1032.)));
    let rem = px(16.);
    let h = menu_max_height(visible, Some(px(940.)), rem);
    // Room below (64px) is under 12rem (192px), so fall back to viewport cap (992px).
    assert_eq!(h, px(992.));
}

#[test]
fn menu_max_height_caps_context_menus_to_visible_viewport() {
    let visible = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.)));
    let rem = px(16.);
    let h = menu_max_height(visible, None, rem);
    // 720 - 2.5 * 16 = 680
    assert_eq!(h, px(680.));
}

#[test]
fn menu_max_height_never_exceeds_tiny_viewport() {
    let visible = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(100.)));
    let rem = px(16.);
    let h = menu_max_height(visible, Some(px(40.)), rem);
    assert!(h <= visible.size.height);
}

#[test]
fn steam_proton_games_do_not_get_irori_wine_submenu() {
    use irori_core::HostPlatform;
    assert!(!offers_wine_submenu(
        Runner::Steam,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux
    ));
    assert!(!offers_wine_submenu(
        Runner::Launchers,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux
    ));
    assert!(offers_wine_submenu(
        Runner::Gog,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux
    ));
    assert!(!offers_wine_submenu(
        Runner::Gog,
        Some(InstallPlatform::Linux),
        HostPlatform::Linux
    ));
    assert!(!offers_wine_submenu(
        Runner::Emulation,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux
    ));
}

#[test]
fn romm_menu_actions_depend_on_prefix_viewer_and_config() {
    let romm = GameId::new(Runner::Emulation, "romm:123");
    let local_rom = GameId::new(Runner::Emulation, "snes:mario");
    let gog = GameId::new(Runner::Gog, "romm:123");

    assert!(helpers::offers_romm_sync(&romm, false, true));
    assert!(!helpers::offers_romm_sync(&romm, false, false));
    assert!(!helpers::offers_romm_sync(&romm, true, true));
    assert!(!helpers::offers_romm_sync(&local_rom, false, true));
    assert!(!helpers::offers_romm_sync(&gog, false, true));

    assert!(helpers::offers_romm_remove(&romm, false, false));
    assert!(!helpers::offers_romm_remove(&romm, false, true));
    assert!(!helpers::offers_romm_remove(&local_rom, false, false));
    assert!(!helpers::offers_romm_remove(&gog, false, false));

    // A PC game from RomM: removed like a ROM until it is installed, when
    // "Uninstall…" covers both.
    let pc = GameId::new(Runner::Sideload, "romm:123");
    let added = GameId::new(Runner::Sideload, "123");
    assert!(helpers::offers_romm_sync(&pc, false, true));
    assert!(!helpers::offers_romm_sync(&added, false, true));
    assert!(helpers::offers_romm_remove(&pc, false, false));
    assert!(!helpers::offers_romm_remove(&pc, true, false));
    assert!(helpers::offers_romm_remove(&romm, true, false));
    assert!(!helpers::offers_romm_remove(&added, false, false));
}

#[test]
fn store_games_offer_remove_from_library_only_while_not_installed() {
    let game = |runner, installed, dlc| GameInfo {
        runner: Some(runner),
        app_name: "app".into(),
        is_installed: installed,
        is_dlc: dlc,
        ..Default::default()
    };
    let steam = GameId::new(Runner::Steam, "app");
    assert!(helpers::offers_store_remove(
        &steam,
        &game(Runner::Steam, false, false),
        false
    ));
    assert!(!helpers::offers_store_remove(
        &steam,
        &game(Runner::Steam, true, false),
        false
    ));
    assert!(!helpers::offers_store_remove(
        &steam,
        &game(Runner::Steam, false, true),
        false
    ));
    assert!(!helpers::offers_store_remove(
        &steam,
        &game(Runner::Steam, false, false),
        true
    ));
    for runner in [Runner::Sideload, Runner::Emulation] {
        let id = GameId::new(runner.clone(), "app");
        assert!(!helpers::offers_store_remove(
            &id,
            &game(runner, false, false),
            false
        ));
    }
    let ext = Runner::extension("custom-store").unwrap();
    let ext_id = GameId::new(ext.clone(), "app");
    assert!(helpers::offers_store_remove(
        &ext_id,
        &game(ext.clone(), false, false),
        false
    ));
    assert!(!helpers::offers_store_remove(
        &ext_id,
        &game(ext, true, false),
        false
    ));
}

#[test]
fn prepare_predicates_gate_prefix_and_store_setup_by_host_platform() {
    use irori_core::{HostPlatform, InstalledInfo};

    let make = |runner: Runner, platform: Option<InstallPlatform>, browser: bool| {
        let id = GameId::new(runner.clone(), "demo");
        let game = GameInfo {
            runner: Some(runner),
            app_name: "demo".into(),
            title: "Demo".into(),
            is_installed: true,
            browser_url: browser.then(|| "https://example.com".into()),
            install: platform.map(|p| InstalledInfo {
                platform: p,
                ..Default::default()
            }),
            ..Default::default()
        };
        (id, game)
    };

    // Sidebar Recent "Check & prepare prefix" is never offered on Windows.
    for runner in [
        Runner::Sideload,
        Runner::Gog,
        Runner::Legendary,
        Runner::Nile,
        Runner::Itch,
    ] {
        let (id, game) = make(runner, Some(InstallPlatform::Windows), false);
        assert!(!helpers::can_prepare_prefix(
            &id,
            &game,
            HostPlatform::Windows
        ));
        assert!(helpers::can_prepare_prefix(&id, &game, HostPlatform::Linux));
        assert!(helpers::can_prepare_prefix(&id, &game, HostPlatform::Mac));
    }

    // Browser apps never get prefix or install preparation even on Linux.
    let (browser_id, browser_game) = make(Runner::Sideload, None, true);
    assert!(!helpers::can_prepare_prefix(
        &browser_id,
        &browser_game,
        HostPlatform::Linux
    ));
    assert!(!helpers::can_prepare_install(
        &browser_id,
        &browser_game,
        HostPlatform::Linux
    ));
    assert!(!helpers::can_install_bundled_prerequisites(
        &browser_id,
        &browser_game
    ));

    // On Windows, Game Page first-launch prepare is limited to stores with native prepare steps.
    for runner in [Runner::Legendary, Runner::Gog, Runner::Nile] {
        let (id, game) = make(runner, Some(InstallPlatform::Windows), false);
        assert!(helpers::can_prepare_install(
            &id,
            &game,
            HostPlatform::Windows
        ));
        assert!(!helpers::can_install_bundled_prerequisites(&id, &game));
    }
    for runner in [
        Runner::Sideload,
        Runner::Itch,
        Runner::GameJolt,
        Runner::Zoom,
    ] {
        let (id, game) = make(runner, Some(InstallPlatform::Windows), false);
        assert!(!helpers::can_prepare_install(
            &id,
            &game,
            HostPlatform::Windows
        ));
        assert!(helpers::can_prepare_install(
            &id,
            &game,
            HostPlatform::Linux
        ));
        assert!(helpers::can_install_bundled_prerequisites(&id, &game));
    }

    // Recomp Windows build needs Wine on Linux but has neither store prepare nor bundled redists on Windows.
    let (recomp_id, recomp_game) = make(Runner::Recomp, Some(InstallPlatform::Windows), false);
    assert!(!helpers::can_prepare_install(
        &recomp_id,
        &recomp_game,
        HostPlatform::Windows
    ));
    assert!(helpers::can_prepare_install(
        &recomp_id,
        &recomp_game,
        HostPlatform::Linux
    ));
    assert!(!helpers::can_install_bundled_prerequisites(
        &recomp_id,
        &recomp_game
    ));

    // Native Linux builds never offer Windows preparation or bundled Windows redists.
    let (gog_linux_id, gog_linux_game) = make(Runner::Gog, Some(InstallPlatform::Linux), false);
    assert!(!helpers::can_prepare_prefix(
        &gog_linux_id,
        &gog_linux_game,
        HostPlatform::Linux
    ));
    assert!(!helpers::can_prepare_install(
        &gog_linux_id,
        &gog_linux_game,
        HostPlatform::Linux
    ));
    let (itch_linux_id, itch_linux_game) = make(Runner::Itch, Some(InstallPlatform::Linux), false);
    assert!(!helpers::can_install_bundled_prerequisites(
        &itch_linux_id,
        &itch_linux_game
    ));
}

#[test]
fn uninstall_danger_item_offers_remove_for_kept_uninstalled_recomp_and_sideload() {
    let base_flags = helpers::MenuFlags {
        viewer: false,
        idle: true,
        playable: false,
        manages_installs: true,
        client: false,
        ubisoft_launcher: false,
        sideload: false,
        recomp_in_library: false,
        hidden: false,
    };

    let recomp_id = Arc::new(GameId::new(Runner::Recomp, "shipwright"));
    let recomp_uninstalled = GameInfo {
        runner: Some(Runner::Recomp),
        app_name: "shipwright".into(),
        title: "Ship of Harkinian".into(),
        is_installed: false,
        installable: true,
        ..Default::default()
    };
    // Catalog-only Recomp port (not in library) gets no danger item.
    assert!(helpers::uninstall_danger_item(&recomp_id, &recomp_uninstalled, base_flags).is_none());

    // Kept-uninstalled Recomp port in library gets a Remove from library danger item.
    let kept_flags = helpers::MenuFlags {
        recomp_in_library: true,
        ..base_flags
    };
    assert!(helpers::uninstall_danger_item(&recomp_id, &recomp_uninstalled, kept_flags).is_some());

    // Uninstalled sideload game also gets a Remove from library danger item.
    let side_id = Arc::new(GameId::new(Runner::Sideload, "man1"));
    let side_uninstalled = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "man1".into(),
        title: "Manual".into(),
        is_installed: false,
        ..Default::default()
    };
    let side_flags = helpers::MenuFlags {
        sideload: true,
        ..base_flags
    };
    assert!(helpers::uninstall_danger_item(&side_id, &side_uninstalled, side_flags).is_some());
}

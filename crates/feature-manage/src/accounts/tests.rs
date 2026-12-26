use super::*;
use irori_core::StoreAccount;

fn empty_card(runner: Runner) -> StoreCard {
    StoreCard {
        runner: runner.clone(),
        user: None,
        games: 0,
        installed: 0,
        disabled: false,
        steam_local: true,
        expired: None,
        local: !runner.has_account(),
        accounts: Vec::new(),
        can_add: false,
        steam_client: None,
        steam_hidden: None,
        steam_hidden_chip: None,
        steam_waiting: None,
        xbox_live_connected: false,
    }
}

#[test]
fn classifies_stores_by_state() {
    let mut connected = empty_card(Runner::Gog);
    connected.user = Some("player".into());
    assert_eq!(classify_card(&connected), AccountSection::Connected);

    let available = empty_card(Runner::Nile);
    assert_eq!(classify_card(&available), AccountSection::Available);

    // Logged-out multi-account store that still remembers an installed game
    // must sit in Available ("Add a store"), never in Connected.
    let mut logged_out_with_install = empty_card(Runner::Gog);
    logged_out_with_install.accounts = vec![StoreAccount {
        slot: irori_core::MAIN_ACCOUNT.into(),
        account_id: "1".into(),
        display_name: "Alice".into(),
        signed_in: false,
        installed: 2,
        ..Default::default()
    }];
    assert_eq!(
        classify_card(&logged_out_with_install),
        AccountSection::Available
    );

    let mut turned_off = empty_card(Runner::Itch);
    turned_off.disabled = true;
    assert_eq!(classify_card(&turned_off), AccountSection::Inactive);

    let steam_missing = empty_card(Runner::Steam);
    assert_eq!(classify_card(&steam_missing), AccountSection::Available);

    // Steam with local detection turned off stays Available even if Steam
    // was found on disk.
    let mut steam_disconnected = empty_card(Runner::Steam);
    steam_disconnected.steam_local = false;
    steam_disconnected.user = Some("On disk".into());
    assert_eq!(
        classify_card(&steam_disconnected),
        AccountSection::Available
    );

    assert!(!steam_disconnected.local_library_available());
    let mut client = empty_card(Runner::Steam);
    client.steam_local = true;
    client.steam_client = Some(irori_ui::store_ports::steam::ClientLibraryState {
        steam_found: true,
        ..Default::default()
    });
    assert!(client.local_library_available());
    assert_eq!(classify_card(&client), AccountSection::Connected);

    let mut steam_expired = empty_card(Runner::Steam);
    steam_expired.user = Some("On disk".into());
    steam_expired.expired = Some("Token expired".into());
    assert_eq!(classify_card(&steam_expired), AccountSection::Connected);

    // Accountless extension store classifies as Connected when enabled.
    let ext_runner = Runner::extension("community.indie").unwrap();
    let mut ext_local = empty_card(ext_runner.clone());
    ext_local.local = true;
    assert!(ext_local.local_library_available());
    assert_eq!(classify_card(&ext_local), AccountSection::Connected);

    // Account-based extension store stays Available until signed in.
    let mut ext_acct = empty_card(ext_runner);
    ext_acct.local = false;
    assert_eq!(classify_card(&ext_acct), AccountSection::Available);
    ext_acct.user = Some("Player".into());
    assert_eq!(classify_card(&ext_acct), AccountSection::Connected);
}

#[test]
fn summarizes_connected_stores_only() {
    crate::i18n::register();
    let mut epic = empty_card(Runner::Legendary);
    epic.user = Some("Player".into());
    epic.games = 588;

    let mut gog = empty_card(Runner::Gog);
    gog.user = Some("Player".into());
    gog.games = 439;

    let mut turned_off = empty_card(Runner::Itch);
    turned_off.user = Some("Player".into());
    turned_off.disabled = true;
    turned_off.games = 50;

    let disconnected = empty_card(Runner::Zoom);

    let summary = connected_summary_text(&[epic, gog, turned_off, disconnected]).unwrap();
    assert!(summary.contains("2 stores"), "got {summary}");
    assert!(summary.contains("1027 games"), "got {summary}");
    assert_eq!(connected_summary_text(&[empty_card(Runner::Nile)]), None);
}

#[test]
fn sorts_and_reorders_connected_stores_by_priority() {
    use super::model::{reordered_after_drop, reordered_after_shift};

    let mut cards = vec![
        empty_card(Runner::Legendary),
        empty_card(Runner::Gog),
        empty_card(Runner::Steam),
    ];
    let priority = [Runner::Steam, Runner::Gog, Runner::Legendary];
    sort_connected_by_priority(&mut cards, &priority);
    let runners: Vec<Runner> = cards.iter().map(|c| c.runner.clone()).collect();
    assert_eq!(runners, vec![Runner::Steam, Runner::Gog, Runner::Legendary]);

    let full = Runner::ALL.to_vec();
    let visible = vec![Runner::Legendary, Runner::Gog, Runner::Steam];

    // Dropping a store onto itself is a no-op.
    assert_eq!(
        reordered_after_drop(&full, &visible, Runner::Gog, Runner::Gog),
        None
    );

    // Dragging Steam onto Epic places Steam first and preserves disconnected stores below.
    let moved_up = reordered_after_drop(&full, &visible, Runner::Steam, Runner::Legendary)
        .expect("drop should reorder");
    assert_eq!(
        &moved_up[..4],
        &[Runner::Steam, Runner::Legendary, Runner::Gog, Runner::Nile]
    );
    assert_eq!(moved_up.len(), Runner::ALL.len());

    // Dragging Epic onto Steam moves Epic to the end of connected stores.
    let moved_down = reordered_after_drop(&full, &visible, Runner::Legendary, Runner::Steam)
        .expect("drop down should reorder");
    assert_eq!(
        &moved_down[..4],
        &[Runner::Gog, Runner::Steam, Runner::Legendary, Runner::Nile]
    );

    // Shift up/down respects bounds.
    assert_eq!(
        reordered_after_shift(&full, &visible, Runner::Legendary, -1),
        None
    );
    assert_eq!(
        reordered_after_shift(&full, &visible, Runner::Steam, 1),
        None
    );
    let shifted = reordered_after_shift(&full, &visible, Runner::Gog, -1)
        .expect("shift up should swap with Epic");
    assert_eq!(
        &shifted[..3],
        &[Runner::Gog, Runner::Legendary, Runner::Steam]
    );
}

#[test]
fn psn_is_opt_in_and_read_only() {
    let mut app = irori_core::AppSettings::default();
    assert!(!model::store_enabled(&app, &Runner::Psn));
    model::set_store_enabled(&mut app, &Runner::Psn, true);
    assert!(model::store_enabled(&app, &Runner::Psn));
    assert!(Runner::Psn.is_read_only());

    let mut psn_disabled = empty_card(Runner::Psn);
    psn_disabled.disabled = true;
    assert_eq!(classify_card(&psn_disabled), AccountSection::Inactive);

    let mut psn_connected = empty_card(Runner::Psn);
    psn_connected.user = Some("KratosPSN".into());
    assert_eq!(classify_card(&psn_connected), AccountSection::Connected);
}

#[test]
fn classifies_romm_by_enabled_and_connection_state() {
    let mut status = irori_ui::store_ports::emulation::RommStatusSnapshot::default();
    assert_eq!(classify_romm(false, &status), AccountSection::Inactive);
    assert_eq!(classify_romm(true, &status), AccountSection::Available);

    status.connected = true;
    // Turning RomM off hides it in Inactive even when credentials exist.
    assert_eq!(classify_romm(false, &status), AccountSection::Inactive);
    assert_eq!(classify_romm(true, &status), AccountSection::Connected);
}

#[test]
fn detects_romm_expired_token_only_when_connected_with_401() {
    let mut status = irori_ui::store_ports::emulation::RommStatusSnapshot::default();
    assert!(!model::romm_token_expired(&status));

    status.last_error = Some("RomM rejected the saved API token (HTTP 401 Unauthorized)".into());
    assert!(!model::romm_token_expired(&status));

    status.connected = true;
    assert!(model::romm_token_expired(&status));

    status.last_error = Some("RomM network error: timed out".into());
    assert!(!model::romm_token_expired(&status));
}

#[test]
fn source_selection_romm_is_distinct_and_hashable() {
    let mut set = std::collections::HashSet::new();
    set.insert(SourceSelection::Romm);
    set.insert(SourceSelection::Store(Runner::Steam));
    assert!(set.contains(&SourceSelection::Romm));
    assert_eq!(set.len(), 2);
}

#[test]
fn romm_english_catalog_has_expected_keys() {
    let en = crate::i18n::CATALOGS
        .decode("en")
        .expect("en catalog decodes");
    let romm_keys: Vec<&String> = en
        .keys()
        .filter(|k| k.starts_with("manage.romm."))
        .collect();
    assert!(
        romm_keys.len() >= 40,
        "expected manage.romm.* keys in en.json, got {}",
        romm_keys.len()
    );
    for key in [
        "manage.romm.name",
        "manage.romm.turned_off",
        "manage.romm.state.connected",
        "manage.romm.state.expired",
        "manage.romm.tls.trust_action",
        "manage.romm.insecure.action",
        "manage.romm.platforms.unmapped",
        "manage.romm.disconnect_confirm.description",
    ] {
        assert!(
            en.get(key).is_some_and(|v| !v.trim().is_empty()),
            "missing or empty en.json key: {key}"
        );
    }
}

#[gpui_kit::test]
fn accounts_view_renders_romm_in_hidden_drawer_and_detail_panel(cx: &mut gpui_kit::TestAppContext) {
    crate::ui_tests::setup(cx);
    let _settings_lock = crate::ui_tests::write_settings_lock();
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.romm = false);
    });
    let options = gpui_kit::WindowOptions {
        window_bounds: Some(gpui_kit::WindowBounds::Windowed(gpui_kit::Bounds::new(
            gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)),
            gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(800.)),
        ))),
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    // When turned off, RomM starts collapsed in the hidden footer drawer.
    assert!(
        vcx.debug_bounds("account-romm").is_none(),
        "disabled RomM should start hidden in footer drawer"
    );

    // Selecting RomM shows the turned-off detail panel with the Turn on CTA.
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.select_source(SourceSelection::Romm, cx);
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("romm-detail-panel").is_some(),
        "selecting SourceSelection::Romm renders RommDetailPanel"
    );
    assert!(
        vcx.debug_bounds("romm-turn-on").is_some(),
        "disabled RomM detail panel exposes Turn on CTA"
    );

    // Turning RomM on moves it into the main rail (Available) and reveals Connect.
    vcx.update(|_, cx| {
        irori_ui::backend(cx).settings.update_app(|s| s.romm = true);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("account-romm").is_some(),
        "enabled RomM appears in the left rail"
    );
    assert!(
        vcx.debug_bounds("romm-connect-hero").is_some(),
        "enabled disconnected RomM shows Connect CTA"
    );

    // Restore default opt-in state for subsequent tests.
    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.romm = false);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn importer_details_keep_folder_and_supported_sync_actions(cx: &mut gpui_kit::TestAppContext) {
    use crate::pass2_ui_tests::{assert_within_viewport, draw, open_root_window};
    use gpui_kit::{px, size};
    crate::ui_tests::setup(cx);
    let _settings = crate::ui_tests::write_settings_lock();
    let (mut vcx, view) = open_root_window(cx, 1920., 1080., AccountsView::new);
    // The initial asynchronous scan replaces the entire map. Seed the test
    // folders only after that scan has published every available importer.
    let scanned = |vcx: &mut gpui_kit::VisualTestContext| {
        vcx.update(|_, cx| view.read(cx).importers.len() == ExternalLauncher::platform_all().len())
    };
    for _ in 0..100 {
        vcx.run_until_parked();
        if scanned(&mut vcx) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(scanned(&mut vcx), "initial importer scan did not finish");
    for (w, h) in [(1920., 1080.), (960., 600.)] {
        vcx.simulate_resize(size(px(w), px(h)));
        macro_rules! importer {
            ($id:literal) => {
                (
                    concat!("importer-detail-", $id),
                    concat!("importer-run-", $id),
                    concat!("importer-folder-change-", $id),
                    concat!("importer-folder-reset-", $id),
                    concat!("importer-autosync-", $id),
                )
            };
        }
        for &source in ExternalLauncher::platform_all() {
            let (hero, run, change, reset, sync) = match source {
                ExternalLauncher::Heroic => importer!("heroic"),
                ExternalLauncher::Lutris => importer!("lutris"),
                ExternalLauncher::Faugus => importer!("faugus"),
                ExternalLauncher::Scummvm => importer!("scummvm"),
                ExternalLauncher::Bottles => importer!("bottles"),
                ExternalLauncher::Playnite => importer!("playnite"),
            };
            vcx.update(|_, cx| view.update(cx, |this,cx| {
                this.importers.insert(source, ImporterProbe {
                    detected: true,
                    is_custom: true,
                    path: Some("/test/launcher/a-long-path-to-the-selected-configuration-directory".into()),
                });
                this.select_source(SourceSelection::Importer(source), cx);
            }));
            draw(&mut vcx);
            for action in [hero, run, change, reset] {
                assert_within_viewport(&mut vcx, action, w, h);
            }
            assert_eq!(
                vcx.debug_bounds(sync).is_some(),
                source.supports_auto_sync()
            );
            assert!(vcx.debug_bounds("store-recent-session").is_none());
        }
    }
}

#[gpui_kit::test]
fn accounts_selecting_xbox_app_renders_xbox_detail_and_card(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
    use irori_core::{AppSettings, EventBus};
    use irori_launchers::LaunchersStore;
    use std::sync::Arc;

    crate::ui_tests::setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let app = Arc::new(AppSettings::default());
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    );
    cx.update(|cx| crate::install_launchers_store(crate::test_ports::launchers_port(store), cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1280.), px(820.)),
        ))),
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let launchers = cx.new(|cx| crate::launchers::LaunchersSection::new(window, cx));
            cx.new(|cx| AccountsView::new_embedded(launchers, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.select_xbox_app(cx);
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert!(
        vcx.debug_bounds("launcher-detail-xbox").is_some(),
        "selecting SourceSelection::XboxApp renders the Xbox app detail hero"
    );
    assert!(
        vcx.debug_bounds("launcher-xbox-card").is_some(),
        "selecting SourceSelection::XboxApp renders the Xbox app card"
    );
}

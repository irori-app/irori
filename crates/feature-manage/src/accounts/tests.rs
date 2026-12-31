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
    let mut app = irori_settings_schema::AppSettings::default();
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
fn battlenet_is_opt_in_and_classifies_signed_in_local_and_disabled() {
    let mut app = irori_settings_schema::AppSettings::default();
    assert!(
        model::store_enabled(&app, &Runner::BattleNet),
        "Battle.net defaults on so it appears in Add a store"
    );
    let mut default_card = empty_card(Runner::BattleNet);
    default_card.disabled = !model::store_enabled(&app, &Runner::BattleNet);
    assert_eq!(classify_card(&default_card), AccountSection::Available);

    model::set_store_enabled(&mut app, &Runner::BattleNet, false);
    assert!(!model::store_enabled(&app, &Runner::BattleNet));
    let mut turned_off = empty_card(Runner::BattleNet);
    turned_off.disabled = !model::store_enabled(&app, &Runner::BattleNet);
    assert_eq!(classify_card(&turned_off), AccountSection::Inactive);

    model::set_store_enabled(&mut app, &Runner::BattleNet, true);
    assert!(model::store_enabled(&app, &Runner::BattleNet));
    assert!(model::store_is_opt_in(Runner::BattleNet));
    assert!(!Runner::BattleNet.is_read_only());

    let mut disabled = empty_card(Runner::BattleNet);
    disabled.disabled = true;
    disabled.installed = 2;
    assert_eq!(classify_card(&disabled), AccountSection::Inactive);

    let available = empty_card(Runner::BattleNet);
    assert_eq!(classify_card(&available), AccountSection::Available);

    // Optional-account local/adopted installs classify as Connected even when signed out.
    let mut local_adopted = empty_card(Runner::BattleNet);
    local_adopted.installed = 1;
    local_adopted.games = 1;
    assert_eq!(classify_card(&local_adopted), AccountSection::Connected);

    let mut signed_in = empty_card(Runner::BattleNet);
    signed_in.user = Some("Thrall#1234".into());
    assert_eq!(classify_card(&signed_in), AccountSection::Connected);

    let mut expired = empty_card(Runner::BattleNet);
    expired.expired = Some("Session expired".into());
    assert_eq!(classify_card(&expired), AccountSection::Connected);

    assert_eq!(
        super::detail::extras::normalize_battlenet_region("US"),
        "us"
    );
    assert_eq!(
        super::detail::extras::normalize_battlenet_region(" eu "),
        "eu"
    );
    assert_eq!(
        super::detail::extras::normalize_battlenet_region("kr"),
        "kr"
    );
    assert_eq!(
        super::detail::extras::normalize_battlenet_region("TW"),
        "tw"
    );
    assert_eq!(
        super::detail::extras::normalize_battlenet_region("invalid"),
        "us"
    );
    assert!(
        !app.battlenet_services,
        "Battle.net login services (auto-login) must default to off"
    );
}

#[test]
fn battlenet_services_english_catalog_has_expected_keys() {
    let en = crate::i18n::CATALOGS
        .decode("en")
        .expect("en catalog decodes");
    for key in [
        "manage.accounts.badge.experimental",
        "manage.accounts.battlenet_notice",
        "manage.accounts.battlenet_services_notice",
        "manage.accounts.battlenet_services_friends_notice",
        "manage.battlenet.section_title",
        "manage.battlenet.services.authorize",
        "manage.battlenet.services.label",
        "manage.battlenet.services.tip",
        "manage.battlenet.services.warning",
        "manage.friends.battlenet.checkpoint",
        "manage.friends.battlenet.expired",
        "manage.friends.battlenet.load_failed",
        "manage.friends.other.launchers_battlenet_opt_in",
        "manage.login.battlenet.approval_loop",
        "manage.login.battlenet.approving",
    ] {
        assert!(
            en.get(key).is_some_and(|v| !v.trim().is_empty()),
            "missing or empty en.json key: {key}"
        );
    }
    assert!(
        en["manage.accounts.battlenet_notice"].contains("Experimental"),
        "battlenet notice must communicate experimental status"
    );
}

#[test]
fn battlenet_wine_launcher_rail_visibility_hides_uninstalled_unless_selected() {
    use irori_ui::store_ports::launchers::{LauncherKind, LauncherStatus};

    let status = |launcher: LauncherKind, installed: bool, games: usize| LauncherStatus {
        launcher,
        setup: None,
        installed,
        games,
        sign_in: Default::default(),
    };

    assert!(!rail::show_wine_launcher_in_rail(
        &status(LauncherKind::BattleNet, false, 0),
        None
    ));
    assert!(rail::show_wine_launcher_in_rail(
        &status(LauncherKind::BattleNet, true, 0),
        None
    ));
    assert!(rail::show_wine_launcher_in_rail(
        &status(LauncherKind::BattleNet, false, 1),
        None
    ));
    assert!(rail::show_wine_launcher_in_rail(
        &status(LauncherKind::BattleNet, false, 0),
        Some(&SourceSelection::WineLauncher(LauncherKind::BattleNet))
    ));
    assert!(rail::show_wine_launcher_in_rail(
        &status(LauncherKind::EaApp, false, 0),
        None
    ));
}

#[test]
fn preferred_battlenet_slot_respects_default_account_and_signed_in_state() {
    let mut card = empty_card(Runner::BattleNet);
    card.accounts = vec![
        irori_core::StoreAccount {
            slot: "main".into(),
            account_id: "100".into(),
            display_name: "Thrall#1234".into(),
            signed_in: true,
            games: 2,
            installed: 1,
            expired: None,
        },
        irori_core::StoreAccount {
            slot: "alt".into(),
            account_id: "200".into(),
            display_name: "Jaina#5678".into(),
            signed_in: true,
            games: 3,
            installed: 0,
            expired: None,
        },
    ];
    let mut app = irori_settings_schema::AppSettings::default();
    assert_eq!(
        super::detail::extras::preferred_battlenet_slot(&card, &app).as_deref(),
        Some("main")
    );

    app.store_default_accounts
        .insert(Runner::BattleNet.id().into(), "200".into());
    assert_eq!(
        super::detail::extras::preferred_battlenet_slot(&card, &app).as_deref(),
        Some("alt")
    );

    // If the configured default account is signed out, fall back to the signed-in slot.
    card.accounts[1].signed_in = false;
    assert_eq!(
        super::detail::extras::preferred_battlenet_slot(&card, &app).as_deref(),
        Some("main")
    );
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
                ExternalLauncher::Itch => importer!("itch"),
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
    use irori_core::EventBus;
    use irori_launchers::LaunchersStore;
    use irori_settings_schema::AppSettings;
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

struct AuthFlipBattleNetStore {
    authorized: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[irori_core::async_trait]
impl irori_core::Store<irori_settings_schema::GameSettings> for AuthFlipBattleNetStore {
    fn runner(&self) -> Runner {
        Runner::BattleNet
    }
    async fn init(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<irori_core::UserInfo> {
        Some(irori_core::UserInfo {
            account_id: "100".into(),
            display_name: "Thrall#1234".into(),
        })
    }
    fn auto_login_authorized(&self) -> bool {
        self.authorized.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn login_flow(&self) -> irori_core::LoginFlow {
        irori_core::LoginFlow::None
    }
    async fn login(&self, _: &str) -> anyhow::Result<irori_core::UserInfo> {
        anyhow::bail!("unused")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<std::sync::Arc<irori_core::GameInfo>> {
        Vec::new()
    }
    fn game(&self, _: &str) -> Option<std::sync::Arc<irori_core::GameInfo>> {
        None
    }
    async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
        Ok(irori_core::ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: irori_core::InstallPlatform,
        _: &irori_core::InstallInfoQuery,
    ) -> anyhow::Result<irori_core::InstallInfo> {
        anyhow::bail!("unused")
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn set_install_path(&self, _: &str, _: &std::path::Path) -> anyhow::Result<()> {
        Ok(())
    }
    async fn install(
        &self,
        _: &str,
        _: &irori_core::InstallRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn update(
        &self,
        _: &str,
        _: &irori_core::UpdateRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn repair(
        &self,
        _: &str,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> anyhow::Result<()> {
        Ok(())
    }
    async fn import(
        &self,
        _: &str,
        _: &std::path::Path,
        _: irori_core::InstallPlatform,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    async fn launch(
        &self,
        _: &str,
        _: &irori_settings_schema::LaunchRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::LaunchPlan> {
        anyhow::bail!("unused")
    }
}

#[gpui_kit::test]
fn accounts_battlenet_rebuilds_on_auto_login_auth_change_and_clears_friends_on_services_off(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        AppContext as _, Bounds, VisualTestContext, WindowBounds, WindowOptions, px, size,
    };
    use irori_core::Event;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let authorized = Arc::new(AtomicBool::new(false));
    let auth_ref = authorized.clone();
    crate::ui_tests::setup_with(cx, move || {
        vec![Arc::new(AuthFlipBattleNetStore {
            authorized: auth_ref.clone(),
        })]
    });
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.battlenet = true;
            s.battlenet_services = true;
            s.battlenet_friends = true;
        });
    });

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1400.), px(900.)),
        ))),
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AccountsView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let settle = |vcx: &mut VisualTestContext| {
        for _ in 0..3 {
            vcx.update(|window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();
        }
    };
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.select_store_runner(Runner::BattleNet, cx)
        })
    });
    settle(&mut vcx);

    assert!(vcx.debug_bounds("battlenet-services-authorized").is_none());
    assert!(vcx.debug_bounds("battlenet-open-friends").is_none());

    // Flip auto-login authorization on an already-signed-in account and emit AccountChanged.
    authorized.store(true, Ordering::SeqCst);
    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .bus
            .emit(Event::AccountChanged(Runner::BattleNet));
    });
    for _ in 0..20 {
        settle(&mut vcx);
        if vcx.debug_bounds("battlenet-services-authorized").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        vcx.debug_bounds("battlenet-services-authorized").is_some(),
        "AccountsView::rebuild must notify when auto_login_authorized flips true"
    );
    assert!(
        vcx.debug_bounds("battlenet-open-friends").is_some(),
        "Open friends button must appear once auto_login_authorized is true"
    );

    // Revoking st_token emits AccountChanged; rebuild must clear the pill and Open friends.
    authorized.store(false, Ordering::SeqCst);
    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .bus
            .emit(Event::AccountChanged(Runner::BattleNet));
    });
    for _ in 0..20 {
        settle(&mut vcx);
        if vcx.debug_bounds("battlenet-services-authorized").is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(vcx.debug_bounds("battlenet-services-authorized").is_none());
    assert!(vcx.debug_bounds("battlenet-open-friends").is_none());

    // Clicking Login services switch OFF must also clear persisted battlenet_friends.
    let bounds = vcx
        .debug_bounds("battlenet-services-switch")
        .expect("services switch rendered");
    vcx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
    for _ in 0..40 {
        settle(&mut vcx);
        let done = vcx.update(|_, cx| {
            let app = &irori_ui::models(cx).settings.read(cx).app;
            !app.battlenet_services && !app.battlenet_friends
        });
        if done {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let (services, friends) = vcx.update(|_, cx| {
        let app = &irori_ui::models(cx).settings.read(cx).app;
        (app.battlenet_services, app.battlenet_friends)
    });
    assert!(!services);
    assert!(
        !friends,
        "turning Login services OFF must also clear persisted battlenet_friends"
    );

    vcx.update(|_, cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.battlenet = true;
            s.battlenet_services = false;
            s.battlenet_friends = false;
        });
    });
    vcx.run_until_parked();
}

#[cfg(not(windows))]
struct SignedOutBattleNetStore;

#[cfg(not(windows))]
#[irori_core::async_trait]
impl irori_core::Store<irori_settings_schema::GameSettings> for SignedOutBattleNetStore {
    fn runner(&self) -> Runner {
        Runner::BattleNet
    }
    async fn init(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<irori_core::UserInfo> {
        None
    }
    fn login_flow(&self) -> irori_core::LoginFlow {
        irori_core::LoginFlow::None
    }
    async fn login(&self, _: &str) -> anyhow::Result<irori_core::UserInfo> {
        anyhow::bail!("unused")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<std::sync::Arc<irori_core::GameInfo>> {
        Vec::new()
    }
    fn game(&self, _: &str) -> Option<std::sync::Arc<irori_core::GameInfo>> {
        None
    }
    async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
        Ok(irori_core::ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: irori_core::InstallPlatform,
        _: &irori_core::InstallInfoQuery,
    ) -> anyhow::Result<irori_core::InstallInfo> {
        anyhow::bail!("unused")
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn set_install_path(&self, _: &str, _: &std::path::Path) -> anyhow::Result<()> {
        Ok(())
    }
    async fn install(
        &self,
        _: &str,
        _: &irori_core::InstallRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn update(
        &self,
        _: &str,
        _: &irori_core::UpdateRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn repair(
        &self,
        _: &str,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> anyhow::Result<()> {
        Ok(())
    }
    async fn import(
        &self,
        _: &str,
        _: &std::path::Path,
        _: irori_core::InstallPlatform,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    async fn launch(
        &self,
        _: &str,
        _: &irori_settings_schema::LaunchRequest,
        _: irori_settings_schema::OpContext,
    ) -> anyhow::Result<irori_core::LaunchPlan> {
        anyhow::bail!("unused")
    }
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn accounts_battlenet_defaults_available_with_experimental_badge_and_hides_uninstalled_launcher(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
    use irori_core::EventBus;
    use irori_launchers::{LauncherKind as CoreLauncher, LaunchersStore};
    use irori_settings_schema::{AppSettings, WineInstallation};
    use std::sync::Arc;

    crate::ui_tests::setup_with(cx, || vec![Arc::new(SignedOutBattleNetStore)]);
    let _settings_lock = crate::ui_tests::write_settings_lock();
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.battlenet = AppSettings::default().battlenet);
    });

    let dir = tempfile::tempdir().expect("temp dir");
    let launcher_app = Arc::new(AppSettings {
        third_party_launchers: true,
        default_install_path: dir.path().join("library").display().to_string(),
        ..Default::default()
    });
    let launchers_store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || launcher_app.clone()),
        dir.path().join("config"),
        dir.path().join("cache"),
    );
    cx.update(|cx| {
        crate::install_launchers_store(
            crate::test_ports::launchers_port(launchers_store.clone()),
            cx,
        );
    });

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1400.), px(900.)),
        ))),
        ..Default::default()
    };
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let launchers = cx.new(|cx| crate::launchers::LaunchersSection::new(window, cx));
            cx.new(|cx| AccountsView::new_embedded(launchers, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    let draw = |vcx: &mut gpui_kit::VisualTestContext| {
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    };
    draw(&mut vcx);

    // Native Battle.net defaults to Available ("Add a store") with the Experimental badge.
    assert!(
        vcx.debug_bounds("account-battlenet").is_some(),
        "default Battle.net store must appear in Add a store rail"
    );
    let rail_row = vcx.debug_bounds("account-battlenet").expect("rail row");
    let rail_badge = vcx
        .debug_bounds("account-rail-experimental-battlenet")
        .expect("Experimental badge must render in Battle.net rail row");
    assert!(
        rail_badge.right() <= rail_row.right() + px(1.),
        "Experimental badge must fit inside the 17.5rem rail row ({rail_badge:?} vs {rail_row:?})"
    );
    assert!(
        vcx.debug_bounds("store-detail-battlenet").is_some(),
        "Battle.net detail renders when selected"
    );
    assert!(
        vcx.debug_bounds("store-hero-experimental-battlenet")
            .is_some(),
        "Experimental badge must render in Battle.net detail hero"
    );
    assert!(
        vcx.debug_bounds("battlenet-account-safety-notice")
            .is_some(),
        "Battle.net experimental notice must render"
    );
    assert!(
        vcx.debug_bounds("turn-off-battlenet").is_some(),
        "Turn off must stay available for Battle.net"
    );

    // Uninstalled Battle.net Wine launcher is omitted from "Other launchers" while EA app shows.
    assert!(
        vcx.debug_bounds("wine-launcher-rail-battlenet").is_none(),
        "uninstalled Battle.net launcher must be hidden from Other launchers"
    );
    assert!(
        vcx.debug_bounds("wine-launcher-rail-ea").is_some(),
        "other Wine launchers stay visible in Other launchers"
    );

    // Adopting an installed Battle.net launcher prefix makes it appear in "Other launchers".
    let prefix = dir.path().join("BattleNetPrefix");
    let exe = prefix
        .join("drive_c")
        .join(CoreLauncher::BattleNet.exe_path());
    std::fs::create_dir_all(exe.parent().expect("parent")).expect("mkdir");
    std::fs::write(&exe, b"MZ").expect("write stub");
    let wine = WineInstallation {
        bin: "/usr/bin/wine".into(),
        name: "Wine".into(),
        ..Default::default()
    };
    let b = vcx.update(|_, cx| irori_ui::backend(cx));
    let adopted = launchers_store.clone();
    futures::executor::block_on(b.spawn(async move {
        adopted
            .adopt(CoreLauncher::BattleNet, prefix, Some(wine))
            .await
    }))
    .expect("task runs")
    .expect("adopts Battle.net prefix");
    vcx.update(|_, cx| {
        let accounts = irori_ui::models(cx).accounts.clone();
        accounts.update(cx, |_, cx| cx.notify());
    });
    draw(&mut vcx);
    assert!(
        vcx.debug_bounds("wine-launcher-rail-battlenet").is_some(),
        "installed Battle.net launcher must appear in Other launchers"
    );

    // Turning Battle.net off moves it out of the main rail into Inactive.
    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.battlenet = false);
    });
    draw(&mut vcx);
    assert!(
        vcx.debug_bounds("account-battlenet").is_none(),
        "explicitly disabled Battle.net moves to Inactive drawer"
    );
    assert!(
        vcx.debug_bounds("store-hero-experimental-battlenet")
            .is_some(),
        "Experimental badge stays visible in Battle.net detail hero when turned off"
    );

    // Restore default setting.
    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.battlenet = true);
    });
    vcx.run_until_parked();
}

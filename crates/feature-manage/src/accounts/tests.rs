use super::*;
use irori_core::StoreAccount;

fn empty_card(runner: Runner) -> StoreCard {
    StoreCard {
        runner,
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

    let mut steam_expired = empty_card(Runner::Steam);
    steam_expired.user = Some("On disk".into());
    steam_expired.expired = Some("Token expired".into());
    assert_eq!(classify_card(&steam_expired), AccountSection::Connected);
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
fn psn_is_opt_in_read_only_and_excluded_from_primary_store() {
    let mut app = irori_core::AppSettings::default();
    assert!(!model::store_enabled(&app, Runner::Psn));
    model::set_store_enabled(&mut app, Runner::Psn, true);
    assert!(model::store_enabled(&app, Runner::Psn));
    assert!(!model::supports_primary_store(Runner::Psn));

    let mut psn_disabled = empty_card(Runner::Psn);
    psn_disabled.disabled = true;
    assert_eq!(classify_card(&psn_disabled), AccountSection::Inactive);

    let mut psn_connected = empty_card(Runner::Psn);
    psn_connected.user = Some("KratosPSN".into());
    assert_eq!(classify_card(&psn_connected), AccountSection::Connected);
}

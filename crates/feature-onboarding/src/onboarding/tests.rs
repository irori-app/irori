use super::*;

#[gpui_kit::test]
fn gdrive_summary_excludes_saves_if_ludusavi_is_unavailable(cx: &mut gpui_kit::TestAppContext) {
    use irori_settings_schema::{CopyMode, SyncMode};

    crate::ui_tests::setup(cx);
    let _guard = crate::ui_tests::write_settings_lock();
    let b = cx.read(backend);
    let before = b.settings.app();
    let tmp = tempfile::tempdir().unwrap();
    b.settings.update_app(|s| {
        s.sync.mode = SyncMode::Off;
        s.sync.copies.saves = CopyMode::Off;
        s.game.ludusavi_auto_backup = false;
        s.ludusavi_path = tmp.path().join("missing").display().to_string();
    });
    let mut events = b.bus.subscribe();
    let (view, vcx) =
        cx.add_window_view(|window, cx| OnboardingView::with_launchers(Vec::new(), window, cx));
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.gdrive_account = Some("player@example.com".into());
            v.gdrive_saves = true;
            v.gdrive_screenshots = true;
            v.commit_gdrive_step(cx);
        })
    });
    let mut failed = false;
    for _ in 0..100 {
        vcx.run_until_parked();
        while let Ok(event) = events.try_recv() {
            if let irori_core::Event::Notice(n) = event
                && n.title_key == Some("shell.notice.install_failed")
            {
                failed = true;
            }
        }
        if failed {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let summary = vcx.update(|_, cx| view.update(cx, |v, cx| v.gdrive_summary_value(cx).0));
    let app = b.settings.app();
    b.settings.update_app(|s| *s = (*before).clone());
    assert!(failed);
    assert_eq!(app.sync.mode, SyncMode::GoogleDrive);
    assert_eq!(app.sync.copies.saves, CopyMode::Off);
    assert_eq!(app.sync.copies.backups, CopyMode::Automatic);
    assert_eq!(app.sync.copies.screenshots, CopyMode::Automatic);
    assert!(!app.game.ludusavi_auto_backup);
    assert!(!summary.contains(t("manage.onboarding.gdrive.item_saves").as_ref()));
}

#[test]
fn onboarding_always_has_three_fixed_steps() {
    assert_eq!(
        STEPS,
        [
            OnboardingStep::Sources,
            OnboardingStep::InstallFolder,
            OnboardingStep::Done,
        ]
    );
}

#[test]
fn import_summary_wording() {
    crate::i18n::register();
    let s = ImportSummary {
        stores: vec!["GOG".into(), "Epic Games".into()],
        games_with_settings: 3,
        favourites: 0,
        categories: 1,
    };
    assert_eq!(
        import_summary_lines(&s),
        vec![
            SharedString::from("Accounts and installed games: GOG, Epic Games"),
            SharedString::from("Settings for 3 games"),
            SharedString::from("1 category"),
        ]
    );
    assert!(import_summary_lines(&ImportSummary::default()).is_empty());
}

#[test]
fn language_index_falls_back() {
    assert_eq!(LANGUAGES[language_index("pt_BR")].code, "pt_BR");
    assert_eq!(LANGUAGES[language_index("pt-BR")].code, "pt_BR");
    assert_eq!(LANGUAGES[language_index("de_AT")].code, "de");
    assert_eq!(language_index("xx"), 0);
}

#[test]
fn steam_local_sentinel_is_not_treated_as_signed_in() {
    use irori_core::{MAIN_ACCOUNT, Runner, StoreAccount};

    let make_card = |runner: Runner, user: Option<&str>, accounts: Vec<StoreAccount>| StoreCard {
        runner: runner.clone(),
        user: user.map(str::to_string),
        games: 0,
        installed: 0,
        disabled: false,
        steam_local: true,
        expired: None,
        local: !runner.has_account(),
        accounts,
        can_add: false,
        steam_client: None,
        steam_hidden: None,
        steam_hidden_chip: None,
        steam_waiting: None,
        xbox_live_connected: false,
    };

    // Steam installed on disk returns UserInfo { account_id: "local", display_name: "" },
    // which `store_cards` maps into `user: Some("Signed in")` while `accounts` stays empty.
    let steam_local = make_card(Runner::Steam, Some("Signed in"), Vec::new());
    assert!(!store_is_signed_in(&steam_local));
    assert!(signed_in_display_name(&steam_local).is_none());

    // Even if a local sentinel account entry is present with signed_in: false, it never counts.
    let steam_local_entry = make_card(
        Runner::Steam,
        Some("Signed in"),
        vec![StoreAccount {
            slot: MAIN_ACCOUNT.into(),
            account_id: "local".into(),
            display_name: String::new(),
            signed_in: false,
            ..Default::default()
        }],
    );
    assert!(!store_is_signed_in(&steam_local_entry));
    assert!(signed_in_display_name(&steam_local_entry).is_none());
    assert!(signed_in_store_names(&[steam_local.clone(), steam_local_entry]).is_empty());

    // A genuinely signed-in Steam account counts in Steps 2 and 4.
    let steam_signed_in = make_card(
        Runner::Steam,
        Some("Gordon"),
        vec![StoreAccount {
            slot: MAIN_ACCOUNT.into(),
            account_id: "76561197960265729".into(),
            display_name: "Gordon".into(),
            signed_in: true,
            ..Default::default()
        }],
    );
    assert!(store_is_signed_in(&steam_signed_in));
    assert_eq!(
        signed_in_display_name(&steam_signed_in).as_deref(),
        Some("Gordon")
    );
    assert_eq!(
        signed_in_store_names(&[steam_local, steam_signed_in]),
        vec!["Steam"]
    );
}

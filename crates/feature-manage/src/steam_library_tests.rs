use super::*;

#[test]
fn says_where_reading_stands() {
    crate::i18n::register();
    let never = ClientLibraryState::default();
    assert_eq!(status_text(&never, 0), t("manage.steam_library.hint"));
    let waiting = ClientLibraryState {
        mode: ClientLibraryMode::Once,
        ..Default::default()
    };
    assert_eq!(status_text(&waiting, 0), t("manage.steam_library.waiting"));
    let read = ClientLibraryState {
        games: 12,
        read_at: Some(100),
        ..Default::default()
    };
    assert!(status_text(&read, 130).contains("12"));
    for e in [
        ClientLibraryError::NotRunning,
        ClientLibraryError::DebuggingOff { millennium: true },
        ClientLibraryError::NotSteam { port: 8080 },
        ClientLibraryError::Starting,
        ClientLibraryError::Unsupported,
        ClientLibraryError::SteamSession,
    ] {
        assert!(!error_text(&e).starts_with("manage."), "{e:?}");
    }
    assert!(error_text(&ClientLibraryError::NotSteam { port: 8080 }).contains("8080"));
}

#[test]
fn offers_the_qr_sign_in_when_the_port_is_taken() {
    assert!(offers_sign_in(&ClientLibraryError::NotSteam { port: 8080 }));
    // Restarting Steam, waiting or Millennium's settings help there.
    for e in [
        ClientLibraryError::NotRunning,
        ClientLibraryError::DebuggingOff { millennium: false },
        ClientLibraryError::DebuggingOff { millennium: true },
        ClientLibraryError::Starting,
        ClientLibraryError::SteamSession,
    ] {
        assert!(!offers_sign_in(&e), "{e:?}");
    }
}

#[test]
fn says_what_it_knows_of_the_games_hidden_in_steam() {
    crate::i18n::register();
    let state = |known, signed_in, count| SteamHiddenGames {
        known,
        count,
        signed_in,
        steam_found: true,
    };
    assert_eq!(hidden_games_text(&state(true, false, 0), false), None);
    assert_eq!(
        hidden_games_text(&state(true, true, 1), false),
        Some(t("manage.steam_hidden.count_one"))
    );
    assert!(
        hidden_games_text(&state(true, false, 3), false)
            .unwrap()
            .contains('3')
    );
    assert_eq!(
        hidden_games_text(&state(false, true, 0), false),
        Some(t("manage.steam_hidden.unknown_account"))
    );
    assert_eq!(
        hidden_games_text(&state(false, false, 0), false),
        Some(t("manage.steam_hidden.unknown_local"))
    );
    let elsewhere = SteamHiddenGames {
        steam_found: false,
        ..state(false, false, 0)
    };
    assert_eq!(
        hidden_games_text(&elsewhere, false),
        None,
        "no Steam, no word"
    );
    // Locked behind the PIN: no count, but why Irori can't see them.
    assert_eq!(hidden_games_text(&state(true, false, 3), true), None);
    assert_eq!(
        hidden_games_text(&state(false, false, 0), true),
        Some(t("manage.steam_hidden.unknown_local"))
    );
}

#[test]
fn formats_steam_collections_summary_and_import_results() {
    crate::i18n::register();
    let missing = SteamCollectionsInfo::default();
    assert_eq!(
        collections_summary_text(&missing),
        t("manage.steam_collections.no_steam")
    );
    let unknown_account = SteamCollectionsInfo {
        steam_found: true,
        signed_in: true,
        known: false,
        ..Default::default()
    };
    assert_eq!(
        collections_summary_text(&unknown_account),
        t("manage.steam_collections.unknown_account")
    );
    let empty = SteamCollectionsInfo {
        steam_found: true,
        known: true,
        ..Default::default()
    };
    assert_eq!(
        collections_summary_text(&empty),
        t("manage.steam_collections.none_found")
    );
    let found = SteamCollectionsInfo {
        steam_found: true,
        known: true,
        favourites: 5,
        collections: 2,
        signed_in: true,
        collection_items: Vec::new(),
    };
    let line = collections_summary_text(&found);
    assert!(line.contains("5") && line.contains("2"));

    let (ok, msg) = import_result_text(&SteamCollectionsImportSummary::default());
    assert!(!ok);
    assert_eq!(msg, t("manage.steam_collections.import_unavailable"));

    let (ok, msg) = import_result_text(&SteamCollectionsImportSummary {
        known: true,
        ..Default::default()
    });
    assert!(!ok);
    assert_eq!(msg, t("manage.steam_collections.import_up_to_date"));

    let (ok, msg) = import_result_text(&SteamCollectionsImportSummary {
        known: true,
        favourites_added: 3,
        collections_added: 1,
        collections_extended: 1,
        collections_skipped: 1,
        unlisted_favourites: 0,
    });
    assert!(ok);
    assert!(msg.contains("3") && msg.contains("2") && msg.contains("1"));
}

#[test]
fn collection_feedback_omits_empty_groups() {
    crate::i18n::register();
    for (favourites, collections, expected) in [
        (0, 1, t("manage.steam_collections.col_one")),
        (1, 0, t("manage.steam_collections.fav_one")),
        (
            0,
            10,
            t_args("manage.steam_collections.col_other", &[("count", "10")]),
        ),
    ] {
        let info = SteamCollectionsInfo {
            steam_found: true,
            known: true,
            favourites,
            collections,
            ..Default::default()
        };
        assert_eq!(collections_summary_text(&info), expected);
        let (ok, message) = import_result_text(&SteamCollectionsImportSummary {
            known: true,
            favourites_added: favourites,
            collections_added: collections,
            ..Default::default()
        });
        assert!(ok);
        assert_eq!(
            message,
            t_args(
                "manage.steam_collections.import_done",
                &[("items", expected.as_ref())]
            )
        );
    }
}

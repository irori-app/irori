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

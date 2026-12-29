use std::net::{Ipv4Addr, SocketAddrV4};

use super::*;

#[test]
fn error_mappers_preserve_typed_errors_across_context_chains() {
    let cases = [
        (
            irori_steam::ClientLibraryError::NotRunning,
            ClientLibraryError::NotRunning,
        ),
        (
            irori_steam::ClientLibraryError::DebuggingOff { millennium: false },
            ClientLibraryError::DebuggingOff { millennium: false },
        ),
        (
            irori_steam::ClientLibraryError::DebuggingOff { millennium: true },
            ClientLibraryError::DebuggingOff { millennium: true },
        ),
        (
            irori_steam::ClientLibraryError::NotSteam { port: 8080 },
            ClientLibraryError::NotSteam { port: 8080 },
        ),
        (
            irori_steam::ClientLibraryError::Starting,
            ClientLibraryError::Starting,
        ),
        (
            irori_steam::ClientLibraryError::Unsupported,
            ClientLibraryError::Unsupported,
        ),
        (
            irori_steam::ClientLibraryError::SteamSession,
            ClientLibraryError::SteamSession,
        ),
    ];

    for (src, expected) in cases {
        let wrapped = anyhow::Error::new(src).context("reading steam client");
        let mapped = map_client_library_error(wrapped);
        assert_eq!(mapped.downcast_ref::<ClientLibraryError>(), Some(&expected));
    }

    let other = anyhow::anyhow!("unrelated steam error");
    let passed = map_client_library_error(other);
    assert!(passed.downcast_ref::<ClientLibraryError>().is_none());
    assert!(format!("{passed:#}").contains("unrelated steam error"));

    let running = anyhow::Error::new(irori_steam::SteamRunning).context("saving launch opts");
    let mapped_running = map_steam_running_error(running);
    assert!(mapped_running.downcast_ref::<SteamRunning>().is_some());

    let non_running = map_steam_running_error(anyhow::anyhow!("io error"));
    assert!(non_running.downcast_ref::<SteamRunning>().is_none());
}

#[test]
fn enum_round_trips_preserve_all_variants() {
    for mode in [
        ClientLibraryMode::Off,
        ClientLibraryMode::Once,
        ClientLibraryMode::Keep,
    ] {
        assert_eq!(from_store_mode(to_store_mode(mode)), mode);
    }

    let links = [
        FriendLink::FriendsList,
        FriendLink::Message(76561197960265729),
        FriendLink::JoinLobby {
            app: 620,
            lobby: 99,
            friend: 76561197960265729,
        },
        FriendLink::Connect(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 27015)),
    ];
    for link in links {
        assert_eq!(from_store_link(to_store_link(link)), link);
    }

    let sessions = [
        AureliaSessionState::Unknown,
        AureliaSessionState::LoggedOut,
        AureliaSessionState::LoggedIn {
            account: Some("alice".into()),
            steam_id: Some(76561197960265729),
        },
        AureliaSessionState::Offline,
    ];
    for session in sessions {
        assert_eq!(
            from_store_session(to_store_session(session.clone())),
            session
        );
    }
}

#[tokio::test]
async fn steam_port_offline_state_and_aurelia_session_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let steam_dir = dir.path().join("steam");
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&steam_dir).unwrap();
    let store = SteamStore::with_layout(
        irori_core::EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        steam_dir.clone(),
        &data_dir,
        Default::default(),
    );
    let port = new(store);

    assert!(!port.has_account());
    assert_eq!(port.friends_identity(), None);
    assert!(!port.chat_available());
    assert!(
        port.open_chat((1, 1), 2, CancellationToken::new())
            .await
            .is_err()
    );
    assert_eq!(port.steam_dir_path(), steam_dir);
    assert_eq!(port.client_library_state().mode, ClientLibraryMode::Off);
    assert!(!port.hidden_games().known);
    assert!(!port.collections_info().known);
    assert!(!port.has_aurelia_client());

    assert_eq!(port.aurelia_session(), AureliaSessionState::Unknown);
    let logged_in = AureliaSessionState::LoggedIn {
        account: Some("player".into()),
        steam_id: Some(76561197960265729),
    };
    port.set_aurelia_session(logged_in.clone());
    assert_eq!(port.aurelia_session(), logged_in);
    port.mark_aurelia_logged_out();
    assert_eq!(port.aurelia_session(), AureliaSessionState::LoggedOut);

    let api_input = port.api_key_login_input(76561197960265729, "0123456789abcdef0123456789abcdef");
    assert!(api_input.contains("76561197960265729"));
    assert!(port.web_login_input("{}").is_err());
    assert!(port.aurelia_logout(None).await.is_err());
    assert!(
        port.aurelia_login_qr(None, Box::new(|_| {}), CancellationToken::new())
            .await
            .is_err()
    );

    // Constant and helper parity with `irori_steam`.
    assert_eq!(
        irori_ui::store_ports::steam::STEAM_LOGIN_URL,
        irori_steam::signin::STEAM_LOGIN_URL
    );
    assert_eq!(
        irori_ui::store_ports::steam::STEAM_API_KEY_URL,
        irori_steam::signin::STEAM_API_KEY_URL
    );
    assert_eq!(
        irori_ui::store_ports::steam::STEAM_PRIVACY_URL,
        irori_steam::signin::STEAM_PRIVACY_URL
    );
    for raw in [
        "76561197960265729",
        "https://steamcommunity.com/profiles/76561197960265729/",
        "12345",
    ] {
        assert_eq!(
            irori_ui::store_ports::steam::parse_steamid_input(raw).ok(),
            irori_steam::signin::parse_steamid_input(raw).ok()
        );
    }
    for key in ["0123456789abcdef0123456789ABCDEF", "too-short"] {
        assert_eq!(
            irori_ui::store_ports::steam::validate_api_key(key).ok(),
            irori_steam::signin::validate_api_key(key).ok()
        );
    }
    let wine_bin = std::path::Path::new(
        "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine",
    );
    assert_eq!(
        irori_ui::store_ports::steam::runtime_display_name(wine_bin),
        irori_steam::bottle::runtime_display_name(wine_bin)
    );
}

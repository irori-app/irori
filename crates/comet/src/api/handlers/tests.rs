//! The port is open to every local program. These tests speak to it the way
//! any of them could. `offline_http()` cannot reach the network, so a broken check
//! fails its test without sending anything to GOG.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use protobuf::{Enum, Message};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, broadcast};
use tokio_util::sync::CancellationToken;

use super::error::MessageHandlingErrorKind;
use super::*;
use crate::api::structs::Token;
use crate::constants::GALAXY_CLIENT_ID;
use crate::proto::galaxy_protocols_communication_service::{
    AuthInfoRequest, CreateLeaderboardRequest, MessageType as Service, SortMethod,
    StartGameSessionRequest, UnlockUserAchievementRequest, UpdateUserStatRequest,
};
use crate::proto::galaxy_protocols_overlay_for_service::{
    AccessTokenResponse, MessageType as OverlayService,
};
use crate::proto::gog_protocols_pb::Header;

const GAME_CLIENT: &str = "53652320436400298";
const ACCESS_TOKEN: &str = "account-access-token";
const REFRESH_TOKEN: &str = "account-refresh-token";

fn offline_http() -> Client {
    Client::builder()
        .proxy(reqwest::Proxy::all("http://127.0.0.1:9").unwrap())
        .build()
        .unwrap()
}

fn tokens() -> TokenStorage {
    let mut tokens = HashMap::new();
    tokens.insert(
        GALAXY_CLIENT_ID.to_string(),
        Token::new(ACCESS_TOKEN.to_string(), REFRESH_TOKEN.to_string()),
    );
    Arc::new(Mutex::new(tokens))
}

fn allowed(ids: &[&str]) -> AllowedClients {
    let ids: HashSet<String> = ids.iter().map(|id| id.to_string()).collect();
    Arc::new(Mutex::new(ids))
}

fn user() -> Arc<UserInfo> {
    Arc::new(UserInfo {
        username: "player".to_string(),
        galaxy_user_id: "1".to_string(),
    })
}

fn message(sort: u32, type_: u32, payload: Vec<u8>) -> ProtoPayload {
    let mut header = Header::new();
    header.set_sort(sort);
    header.set_type(type_);
    header.set_size(payload.len() as u32);
    ProtoPayload { header, payload }
}

fn sign_in(client_id: &str) -> ProtoPayload {
    let mut request = AuthInfoRequest::new();
    request.set_client_id(client_id.to_string());
    request.set_client_secret("secret".to_string());
    request.set_game_pid(1);
    let payload = request.write_to_bytes().unwrap();
    message(1, Service::AUTH_INFO_REQUEST.value() as u32, payload)
}

fn access_token_request() -> ProtoPayload {
    let type_ = OverlayService::ACCESS_TOKEN_REQUEST.value() as u32;
    message(3, type_, Vec::new())
}

/// A connection the way `entry_point` serves it, with the client's end.
async fn connect(
    allowed: AllowedClients,
) -> (TcpStream, CancellationToken, broadcast::Sender<PusherEvent>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (socket, _) = listener.accept().await.unwrap();
    let (topics, topics_rx) = broadcast::channel(4);
    let (overlay, _) = broadcast::channel(4);
    let (_peer_tx, peer_rx) = tokio::sync::watch::channel(context::PeerState::Ready);
    let stop = CancellationToken::new();
    tokio::spawn(entry_point(
        socket,
        offline_http(),
        tokens(),
        allowed,
        user(),
        topics_rx,
        overlay,
        peer_rx,
        stop.clone(),
    ));
    (client, stop, topics)
}

async fn context(allowed: AllowedClients) -> (HandlerContext, TcpStream) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (socket, _) = listener.accept().await.unwrap();
    let (overlay, _) = broadcast::channel(4);
    (
        HandlerContext::new(socket, tokens(), allowed, overlay),
        client,
    )
}

async fn send(client: &mut TcpStream, message: &ProtoPayload) {
    let header = message.header.write_to_bytes().unwrap();
    let mut frame = (header.len() as u16).to_be_bytes().to_vec();
    frame.extend(header);
    frame.extend(&message.payload);
    client.write_all(&frame).await.unwrap();
}

/// Everything the service sends until it closes the connection.
async fn read_until_closed(client: &mut TcpStream) -> Vec<u8> {
    let mut received = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), client.read_to_end(&mut received))
        .await
        .expect("the service keeps the connection open")
        .unwrap();
    received
}

async fn handle(
    context: &HandlerContext,
    message: ProtoPayload,
    connection: Connection,
) -> Result<Vec<u8>, MessageHandlingError> {
    handle_message(context, user(), &offline_http(), message, connection).await
}

fn is_unauthorized(result: &Result<Vec<u8>, MessageHandlingError>) -> bool {
    matches!(
        result,
        Err(MessageHandlingError {
            kind: MessageHandlingErrorKind::Unauthorized
        })
    )
}

fn is_invalid(result: &Result<Vec<u8>, MessageHandlingError>) -> bool {
    matches!(
        result,
        Err(MessageHandlingError {
            kind: MessageHandlingErrorKind::Invalid
        })
    )
}

#[tokio::test]
async fn the_port_never_hands_out_the_account_token() {
    let (mut client, stop, _topics) = connect(allowed(&[GAME_CLIENT])).await;
    send(&mut client, &access_token_request()).await;
    let received = read_until_closed(&mut client).await;
    stop.cancel();
    assert!(received.is_empty(), "{received:?}");
}

#[tokio::test]
async fn the_port_refuses_every_overlay_call() {
    let (context, _client) = context(allowed(&[GAME_CLIENT])).await;
    for sort in [3, 7] {
        let result = handle(&context, message(sort, 1, Vec::new()), Connection::Game).await;
        assert!(is_unauthorized(&result), "sort {sort}");
    }
}

#[tokio::test]
async fn the_overlay_pipe_still_answers() {
    let (context, _client) = context(allowed(&[])).await;
    let response = handle(&context, access_token_request(), Connection::Overlay)
        .await
        .unwrap();
    let header_size = u16::from_be_bytes([response[0], response[1]]) as usize;
    let payload = &response[2 + header_size..];
    let token = AccessTokenResponse::parse_from_bytes(payload).unwrap();
    assert_eq!(token.access_token(), ACCESS_TOKEN);
}

#[tokio::test]
async fn galaxy_client_id_cannot_sign_in_even_if_allowed() {
    let (mut client, stop, _topics) = connect(allowed(&[GALAXY_CLIENT_ID])).await;
    send(&mut client, &sign_in(GALAXY_CLIENT_ID)).await;
    let received = read_until_closed(&mut client).await;
    stop.cancel();
    assert!(received.is_empty(), "{received:?}");
}

#[tokio::test]
async fn a_game_that_was_not_started_cannot_sign_in() {
    let (context, _client) = context(allowed(&[GAME_CLIENT])).await;
    let result = handle(&context, sign_in("1207658924"), Connection::Game).await;
    assert!(is_unauthorized(&result));
    assert!(!context.client_identified().await);
}

#[tokio::test]
async fn a_bogus_client_id_is_refused_rather_than_joined_into_a_path() {
    for id in [
        "",
        "../../evil",
        "..",
        "12/34",
        "12 34",
        "١٢٣",
        "1234567890123456789012345678901234",
    ] {
        // Allowed on purpose: the shape is checked whatever the host says.
        let (context, _client) = context(allowed(&[id])).await;
        let result = handle(&context, sign_in(id), Connection::Game).await;
        assert!(is_unauthorized(&result), "{id:?}");
        assert!(!context.client_identified().await, "{id:?}");
    }
}

#[tokio::test]
async fn a_gameplay_database_refuses_ids_that_are_not_numbers() {
    for (client_id, user_id) in [("../evil", "1"), ("1", "../evil"), ("", "1")] {
        assert!(
            crate::db::gameplay::setup_connection(client_id, user_id)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn calls_before_sign_in_are_refused_without_a_panic() {
    let (context, _client) = context(allowed(&[GAME_CLIENT])).await;
    for type_ in [
        Service::GET_USER_STATS_REQUEST,
        Service::GET_USER_ACHIEVEMENTS_REQUEST,
        Service::GET_USER_TIME_PLAYED_REQUEST,
        Service::UNLOCK_USER_ACHIEVEMENT_REQUEST,
        Service::GET_LEADERBOARDS_REQUEST,
    ] {
        let result = handle(
            &context,
            message(1, type_.value() as u32, Vec::new()),
            Connection::Game,
        )
        .await;
        assert!(result.is_err(), "{type_:?}");
    }
    let result = handle(&context, message(6, 1, Vec::new()), Connection::Game).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn a_game_session_starts_without_opening_the_overlay_socket() {
    let (context, _client) = context(allowed(&[])).await;
    let mut overlay_events = context.overlay_sender().subscribe();
    let mut request = StartGameSessionRequest::new();
    request.set_game_pid(42);
    let request = message(
        1,
        Service::START_GAME_SESSION_REQUEST.value() as u32,
        request.write_to_bytes().unwrap(),
    );
    assert!(handle(&context, request, Connection::Game).await.is_ok());
    assert_eq!(context.get_pid().await, 42);
    assert!(overlay_events.try_recv().is_err());
}

/// A client past sign-in, with the real schema on a real SQLite file.
async fn signed_in_context(dir: &std::path::Path) -> (HandlerContext, TcpStream) {
    let (context, client) = context(allowed(&[])).await;
    let db = crate::db::gameplay::GameplayDb::open(dir.join("gameplay.db"))
        .await
        .unwrap();
    db.run(|conn| conn.execute_batch(crate::db::gameplay::SETUP_QUERY))
        .await
        .unwrap();
    context.open_test_database(db).await;
    context.identify_client(GAME_CLIENT, "secret", 1).await;
    (context, client)
}

fn unlock(achievement_id: u64) -> ProtoPayload {
    let mut request = UnlockUserAchievementRequest::new();
    request.set_achievement_id(achievement_id);
    request.set_time(1_700_000_000);
    message(
        1,
        Service::UNLOCK_USER_ACHIEVEMENT_REQUEST.value() as u32,
        request.write_to_bytes().unwrap(),
    )
}

#[tokio::test]
async fn unlocking_an_unknown_achievement_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (context, _client) = signed_in_context(dir.path()).await;
    let result = handle(&context, unlock(5), Connection::Game).await;
    assert!(matches!(
        result,
        Err(MessageHandlingError {
            kind: MessageHandlingErrorKind::DB(_)
        })
    ));
}

#[tokio::test]
async fn unlocking_an_achievement_saves_it_for_upload() {
    let dir = tempfile::tempdir().unwrap();
    let (context, _client) = signed_in_context(dir.path()).await;
    context
        .db_connection()
        .await
        .run(|conn| {
            conn.execute(
                "INSERT INTO achievement (id, key, name, description, visible_while_locked,
                 image_url_locked, image_url_unlocked, changed) VALUES (5, 'k', 'n', 'd', 1, '', '', 0)",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let mut host = context.overlay_sender().subscribe();

    handle(&context, unlock(5), Connection::Game).await.unwrap();

    let achievement = crate::db::gameplay::get_achievement(&context, 5)
        .await
        .unwrap();
    assert!(achievement.date_unlocked().is_some());
    assert!(context.updated_achievements().await);
    // The host hears of it with the game's client id.
    let mut told = None;
    while let Ok((_, message)) = host.try_recv() {
        if let OverlayPeerMessage::Unlocked {
            client_id,
            achievement,
        } = message
        {
            told = Some((client_id, achievement.achievement_key().to_owned()));
        }
    }
    assert_eq!(told, Some((GAME_CLIENT.to_string(), "k".to_string())));
}

#[tokio::test]
async fn a_message_type_outside_i32_is_only_unknown() {
    let (context, _client) = context(allowed(&[])).await;
    for sort in [1, 2, 6] {
        context.identify_client(GAME_CLIENT, "secret", 1).await;
        let result = handle(
            &context,
            message(sort, u32::MAX, Vec::new()),
            Connection::Game,
        )
        .await;
        assert!(result.is_err(), "sort {sort}");
    }
    for sort in [3, 7] {
        let result = handle(
            &context,
            message(sort, u32::MAX, Vec::new()),
            Connection::Overlay,
        )
        .await;
        assert!(result.is_err(), "sort {sort}");
    }
}

#[tokio::test]
async fn ids_too_large_for_the_database_are_errors() {
    let (context, _client) = context(allowed(&[])).await;
    context.identify_client(GAME_CLIENT, "secret", 1).await;

    let mut stat = UpdateUserStatRequest::new();
    stat.set_stat_id(u64::MAX);
    let stat = message(
        1,
        Service::UPDATE_USER_STAT_REQUEST.value() as u32,
        stat.write_to_bytes().unwrap(),
    );
    assert!(is_invalid(&handle(&context, stat, Connection::Game).await));

    let mut achievement = UnlockUserAchievementRequest::new();
    achievement.set_achievement_id(u64::MAX);
    let achievement = message(
        1,
        Service::UNLOCK_USER_ACHIEVEMENT_REQUEST.value() as u32,
        achievement.write_to_bytes().unwrap(),
    );
    assert!(is_invalid(
        &handle(&context, achievement, Connection::Game).await
    ));
}

#[tokio::test]
async fn a_leaderboard_without_a_sort_method_is_an_error() {
    let (context, _client) = context(allowed(&[])).await;
    context.identify_client(GAME_CLIENT, "secret", 1).await;

    let mut request = CreateLeaderboardRequest::new();
    request.set_sort_method(SortMethod::SORT_METHOD_UNDEFINED);
    let request = message(
        1,
        Service::CREATE_LEADERBOARD_REQUEST.value() as u32,
        request.write_to_bytes().unwrap(),
    );
    assert!(is_invalid(
        &handle(&context, request, Connection::Game).await
    ));
}

#[tokio::test]
async fn an_oversized_message_is_refused_before_its_buffer_exists() {
    let oversized = message(1, 1, Vec::new());
    let mut header = oversized.header;
    header.set_size(u32::MAX);
    let header = header.write_to_bytes().unwrap();
    let size = header.len() as u16;
    let mut stream = header.as_slice();
    assert!(utils::parse_payload(size, &mut stream).await.is_err());
}

#[tokio::test]
async fn topics_wait_for_sign_in() {
    let (context, _client) = context(allowed(&[])).await;
    let topic = "chat".to_string();
    context.subscribe_topic(topic.clone()).await;
    assert!(!context.is_subscribed(&topic).await);
    context.identify_client(GAME_CLIENT, "secret", 1).await;
    assert!(context.is_subscribed(&topic).await);
}

#[tokio::test]
async fn library_info_reports_peer_download_readiness() {
    use crate::proto::galaxy_protocols_communication_service::{
        CompilerType, LibraryInfoRequest, LibraryInfoResponse, UpdateStatus,
    };

    let build_req = || {
        let mut req = LibraryInfoRequest::new();
        req.set_compiler_type(CompilerType::COMPILER_TYPE_MSVC);
        req.set_compiler_version("18".to_string());
        message(
            1,
            Service::LIBRARY_INFO_REQUEST.value() as u32,
            req.write_to_bytes().unwrap(),
        )
    };

    // Failed peer download reports UPDATE_FAILED instead of UPDATE_COMPLETE.
    let (ctx, _client) = context(allowed(&[])).await;
    let (_tx, rx) = tokio::sync::watch::channel(context::PeerState::Failed);
    let ctx = ctx.with_peer_state(rx);
    let raw = handle(&ctx, build_req(), Connection::Game).await.unwrap();
    let header_len = u16::from_be_bytes([raw[0], raw[1]]) as usize;
    let resp = LibraryInfoResponse::parse_from_bytes(&raw[2 + header_len..]).unwrap();
    assert_eq!(resp.update_status(), UpdateStatus::UPDATE_FAILED);

    // Pending peer download waits for readiness transition and then returns UPDATE_COMPLETE.
    let (ctx, _client) = context(allowed(&[])).await;
    let (tx, rx) = tokio::sync::watch::channel(context::PeerState::Pending);
    let ctx = ctx.with_peer_state(rx);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        let _ = tx.send(context::PeerState::Ready);
    });
    let raw = handle(&ctx, build_req(), Connection::Game).await.unwrap();
    let header_len = u16::from_be_bytes([raw[0], raw[1]]) as usize;
    let resp = LibraryInfoResponse::parse_from_bytes(&raw[2 + header_len..]).unwrap();
    assert_eq!(resp.update_status(), UpdateStatus::UPDATE_COMPLETE);
}

#[test]
fn resolve_peer_dir_falls_back_to_msvc_18_and_blocks_traversal() {
    use crate::proto::galaxy_protocols_communication_service::CompilerType;

    let tmp = tempfile::tempdir().unwrap();
    let msvc18 = tmp.path().join("peer").join("msvc-18");
    std::fs::create_dir_all(&msvc18).unwrap();

    assert_eq!(
        peer_library::resolve_peer_dir(tmp.path(), CompilerType::COMPILER_TYPE_MSVC, "19"),
        msvc18
    );
    assert_eq!(
        peer_library::resolve_peer_dir(tmp.path(), CompilerType::COMPILER_TYPE_MSVC, "../../evil"),
        msvc18
    );

    let msvc17 = tmp.path().join("peer").join("msvc-17");
    std::fs::create_dir_all(&msvc17).unwrap();
    assert_eq!(
        peer_library::resolve_peer_dir(tmp.path(), CompilerType::COMPILER_TYPE_MSVC, "17"),
        msvc17
    );
}

#[tokio::test]
async fn gameplay_db_roundtrip_stats_achievements_leaderboards_and_session_time() {
    use crate::api::gog::achievements::Achievement;
    use crate::api::gog::leaderboards::LeaderboardDefinition;
    use crate::api::gog::stats::{FieldValue, Stat};
    use crate::db::gameplay;

    let dir = tempfile::tempdir().unwrap();
    let (context, _client) = signed_in_context(dir.path()).await;
    let db = context.db_connection().await;

    assert!(!gameplay::has_statistics(&db).await);
    assert!(!gameplay::has_achievements(&db).await);

    let stats = vec![
        Stat::new(
            "1".into(),
            "kills".into(),
            None,
            true,
            FieldValue::Int {
                value: 10,
                min_value: Some(0),
                max_value: Some(1000),
                max_change: Some(50),
                default_value: Some(0),
            },
        ),
        Stat::new(
            "2".into(),
            "accuracy".into(),
            Some(1.0),
            false,
            FieldValue::Float {
                value: 0.75,
                min_value: Some(0.0),
                max_value: Some(1.0),
                max_change: None,
                default_value: Some(0.5),
            },
        ),
    ];
    gameplay::set_statistics(db.clone(), &stats).await.unwrap();
    assert!(gameplay::has_statistics(&db).await);
    assert_eq!(gameplay::get_stat_key(&context, 1).await.unwrap(), "kills");

    gameplay::set_stat_int(&context, 1, 25).await.unwrap();
    gameplay::set_stat_float(&context, 2, 0.9).await.unwrap();
    let changed = gameplay::get_statistics(&context, true)
        .await
        .unwrap()
        .into_inner();
    assert_eq!(changed.len(), 2);

    gameplay::reset_stats(&context).await.unwrap();
    let changed_after_reset = gameplay::get_statistics(&context, true)
        .await
        .unwrap()
        .into_inner();
    assert!(changed_after_reset.is_empty());

    let achievements = vec![Achievement::new(
        "7".into(),
        "first_blood".into(),
        "First Blood".into(),
        "Defeat a foe".into(),
        "https://locked".into(),
        "https://unlocked".into(),
        true,
        None,
        12.5,
        "Rare".into(),
        "rare".into(),
    )];
    gameplay::set_achievements(db.clone(), &achievements, "all")
        .await
        .unwrap();
    assert!(gameplay::has_achievements(&db).await);
    gameplay::set_achievement(&context, 7, Some("2026-12-30T00:00:00Z".into()))
        .await
        .unwrap();
    let ach = gameplay::get_achievement_by_key(&context, "first_blood".into())
        .await
        .unwrap();
    assert_eq!(ach.date_unlocked().as_deref(), Some("2026-12-30T00:00:00Z"));
    let ach_list = gameplay::get_achievements(&context, true)
        .await
        .unwrap()
        .into_inner();
    assert_eq!(ach_list.mode, "all");
    assert_eq!(ach_list.achievements.len(), 1);
    gameplay::reset_achievements(&context).await.unwrap();
    assert!(
        gameplay::get_achievements(&context, true)
            .await
            .unwrap()
            .into_inner()
            .achievements
            .is_empty()
    );

    assert!(matches!(
        gameplay::get_leaderboard_score(&context, "99").await,
        Err(rusqlite::Error::QueryReturnedNoRows)
    ));
    let defs = vec![LeaderboardDefinition::new(
        "99".into(),
        "high_score".into(),
        "High Score".into(),
        "desc".into(),
        "numeric".into(),
    )];
    gameplay::update_leaderboards(&context, &defs)
        .await
        .unwrap();
    let loaded_defs = gameplay::get_leaderboards_defs(&context, [("keys", "99")])
        .await
        .unwrap();
    assert_eq!(loaded_defs.len(), 1);
    gameplay::set_leaderboard_score(&context, "99", 500, true, "det")
        .await
        .unwrap();
    gameplay::set_leaderboad_changed(&context, "99", true)
        .await
        .unwrap();
    let changed_lb = gameplay::get_leaderboards_score_changed(&context)
        .await
        .unwrap();
    assert_eq!(changed_lb.len(), 1);
    assert_eq!(changed_lb[0].1, 500);
    assert!(changed_lb[0].4);

    gameplay::set_session_time(&context, 120).await.unwrap();
    assert_eq!(gameplay::get_session_time(&context).await.unwrap(), 120);
    gameplay::set_session_time(&context, 240).await.unwrap();
    assert_eq!(gameplay::get_session_time(&context).await.unwrap(), 240);
}

#[tokio::test]
async fn gameplay_db_pragmas_foreign_keys_conflict_preservation_and_concurrency() {
    use crate::api::gog::achievements::Achievement;
    use crate::api::gog::stats::{FieldValue, Stat};
    use crate::db::gameplay;

    let dir = tempfile::tempdir().unwrap();
    let (context, _client) = signed_in_context(dir.path()).await;
    let db = context.db_connection().await;

    // Verify SQLite pragmas match the previous sqlx defaults (WAL, NORMAL, FK ON).
    let (journal_mode, synchronous, foreign_keys): (String, i64, i64) = db
        .run(|conn| {
            let jm: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
            let sync: i64 = conn.pragma_query_value(None, "synchronous", |r| r.get(0))?;
            let fk: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
            Ok((jm, sync, fk))
        })
        .await
        .unwrap();
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
    assert_eq!(synchronous, 1); // NORMAL
    assert_eq!(foreign_keys, 1); // ON

    // Foreign key constraint must reject orphaned int_statistic rows.
    let fk_err = db
        .run(|conn| {
            conn.execute(
                "INSERT INTO int_statistic (id, value, default_value) VALUES (9999, 1, 0)",
                [],
            )?;
            Ok(())
        })
        .await;
    assert!(fk_err.is_err(), "foreign_keys=ON must reject orphan rows");

    // Seed INT and AVGRATE stats plus an achievement, mark changed locally,
    // and verify server refresh preserves local unsynced changes.
    let initial_stats = vec![
        Stat::new(
            "10".into(),
            "score".into(),
            None,
            false,
            FieldValue::Int {
                value: 1,
                min_value: Some(0),
                max_value: Some(100),
                max_change: None,
                default_value: Some(0),
            },
        ),
        Stat::new(
            "11".into(),
            "dps".into(),
            Some(5.0),
            false,
            FieldValue::Avgrate {
                value: 12.5,
                min_value: Some(0.0),
                max_value: Some(1000.0),
                max_change: None,
                default_value: Some(1.0),
            },
        ),
    ];
    gameplay::set_statistics(db.clone(), &initial_stats)
        .await
        .unwrap();
    let initial_ach = vec![Achievement::new(
        "42".into(),
        "boss_slayer".into(),
        "Boss Slayer".into(),
        "Defeat the boss".into(),
        "".into(),
        "".into(),
        true,
        None,
        5.0,
        "Ultra Rare".into(),
        "ultra_rare".into(),
    )];
    gameplay::set_achievements(db.clone(), &initial_ach, "all")
        .await
        .unwrap();

    // Concurrent writes through spawn_blocking + Mutex must serialize cleanly.
    let (r1, r2, r3) = tokio::join!(
        gameplay::set_stat_int(&context, 10, 77),
        gameplay::set_stat_float(&context, 11, 55.5),
        gameplay::set_achievement(&context, 42, Some("2026-12-30T12:00:00Z".into())),
    );
    r1.unwrap();
    r2.unwrap();
    r3.unwrap();

    // Re-applying server snapshot must keep locally changed values intact.
    gameplay::set_statistics(db.clone(), &initial_stats)
        .await
        .unwrap();
    gameplay::set_achievements(db.clone(), &initial_ach, "all")
        .await
        .unwrap();

    let stats_after = gameplay::get_statistics(&context, true)
        .await
        .unwrap()
        .into_inner();
    assert_eq!(stats_after.len(), 2);
    for s in stats_after {
        match s.values() {
            FieldValue::Int { value, .. } => assert_eq!(*value, 77),
            FieldValue::Avgrate { value, .. } => assert!((*value - 55.5).abs() < 1e-4),
            other => panic!("unexpected stat variant: {other:?}"),
        }
    }
    let ach_after = gameplay::get_achievement(&context, 42).await.unwrap();
    assert_eq!(
        ach_after.date_unlocked().as_deref(),
        Some("2026-12-30T12:00:00Z")
    );

    // Corrupt database file must return an error cleanly without panicking.
    let corrupt_path = dir.path().join("corrupt.db");
    std::fs::write(&corrupt_path, b"not a valid sqlite database header!").unwrap();
    let corrupt_res = gameplay::GameplayDb::open(corrupt_path).await;
    assert!(
        corrupt_res.is_err(),
        "opening a corrupt sqlite file must fail cleanly"
    );
}

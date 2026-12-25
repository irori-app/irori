// SPDX-License-Identifier: GPL-3.0-or-later
//! Unit and offline mock-server tests for `bgs`.

use super::*;
use mock::{MockBgsBehavior, MockBgsServer};

const SAMPLE_ST: &str = "US-0123456789abcdef0123456789abcdef-123456";
const SAMPLE_GAME_TOKEN: &str = "US-fedcba9876543210fedcba9876543210-99";

#[test]
fn builds_regional_bgs_urls() {
    assert_eq!(endpoint_url(Region::Us), "wss://us.actual.battle.net:1119/");
    assert_eq!(endpoint_url(Region::Eu), "wss://eu.actual.battle.net:1119/");
    assert_eq!(endpoint_url(Region::Kr), "wss://kr.actual.battle.net:1119/");
    assert_eq!(endpoint_url(Region::Tw), "wss://kr.actual.battle.net:1119/");

    let us_tok = GameToken::parse(SAMPLE_ST).unwrap();
    let eu_tok = GameToken::parse("EU-0123456789abcdef0123456789abcdef-123456").unwrap();
    let kr_tok = GameToken::parse("KR-0123456789abcdef0123456789abcdef-123456").unwrap();
    let raw_tok = GameToken::parse("0123456789abcdef0123456789abcdef").unwrap();
    assert_eq!(
        endpoint_url_for_token(Region::Eu, &us_tok),
        "wss://us.actual.battle.net:1119/"
    );
    assert_eq!(
        endpoint_url_for_token(Region::Us, &eu_tok),
        "wss://eu.actual.battle.net:1119/"
    );
    assert_eq!(
        endpoint_url_for_token(Region::Us, &kr_tok),
        "wss://kr.actual.battle.net:1119/"
    );
    assert_eq!(
        endpoint_url_for_token(Region::Eu, &raw_tok),
        "wss://eu.actual.battle.net:1119/"
    );
}

#[test]
fn rejects_untrusted_checkpoint_urls() {
    assert!(is_valid_checkpoint_url(
        "https://us.account.battle.net/login/challenge/verify-123"
    ));
    assert!(is_valid_checkpoint_url(
        "https://eu.account.battle.net/login/challenge/verify-123?app=app"
    ));
    for bad in [
        "http://us.account.battle.net/login/challenge/verify-123",
        "https://evil.example/login/challenge/verify-123",
        "https://battle.net.evil.example/login/challenge/verify-123",
        "https://user@us.account.battle.net/login/challenge/verify-123",
        "https://us.account.battle.net/login/en/",
    ] {
        assert!(!is_valid_checkpoint_url(bad), "{bad} must be rejected");
    }
}

#[test]
fn unusable_token_answer_error_never_leaks_secret() {
    let mut bad_answer = Vec::new();
    encode_bytes(&mut bad_answer, 1, b"secret!");
    let err = parse_token_from_answer(&bad_answer, "WTCG")
        .unwrap_err()
        .to_string();
    assert!(err.contains("7 characters"), "{err}");
    assert!(!err.contains("secret"), "{err}");
}

#[tokio::test]
async fn issues_game_token_via_v1_and_answers_echo_during_handshake() {
    let server = MockBgsServer::start_with_options(
        MockBgsBehavior::IssueV1 {
            account_id: 42_007,
            game_token: SAMPLE_GAME_TOKEN.to_owned(),
        },
        true,
    )
    .await
    .unwrap();
    let st = GameToken::parse(SAMPLE_ST).unwrap();

    let outcome = request_game_token_at(server.ws_url(), &st, "WTCG")
        .await
        .unwrap();
    let observed = server.finish().await;

    assert_eq!(
        outcome,
        GameTokenResult::Issued {
            account_id: Some(42_007),
            token: GameToken::parse(SAMPLE_GAME_TOKEN).unwrap(),
        }
    );
    assert_eq!(observed.subprotocol.as_deref(), Some(BGS_SUBPROTOCOL));
    assert_eq!(observed.logon_program.as_deref(), Some("App"));
    assert_eq!(observed.logon_version.as_deref(), Some(CLIENT_VERSION));
    assert_eq!(observed.verified_st_token.as_deref(), Some(SAMPLE_ST));
    assert_eq!(observed.requested_v1_program, Some(fourcc("WTCG").unwrap()));
    assert_eq!(observed.requested_v2_program, None);
    assert!(observed.echo_replied, "server ECHO must be answered");
}

#[tokio::test]
async fn falls_back_to_authentication_v2_when_v1_refuses() {
    let server = MockBgsServer::start(MockBgsBehavior::IssueV2Fallback {
        account_id: 9001,
        game_token: SAMPLE_GAME_TOKEN.to_owned(),
    })
    .await
    .unwrap();
    let st = GameToken::parse(SAMPLE_ST).unwrap();

    let outcome = request_game_token_at(server.ws_url(), &st, "W2R")
        .await
        .unwrap();
    let observed = server.finish().await;

    assert_eq!(
        outcome,
        GameTokenResult::Issued {
            account_id: Some(9001),
            token: GameToken::parse(SAMPLE_GAME_TOKEN).unwrap(),
        }
    );
    assert_eq!(observed.requested_v1_program, Some(fourcc("W2R").unwrap()));
    assert_eq!(observed.requested_v2_program, Some(fourcc("W2R").unwrap()));
}

#[tokio::test]
async fn returns_refused_when_server_reports_token_not_found() {
    let server = MockBgsServer::start(MockBgsBehavior::RefuseTokenNotFound)
        .await
        .unwrap();
    let st = GameToken::parse(SAMPLE_ST).unwrap();

    let outcome = request_game_token_at(server.ws_url(), &st, "WTCG")
        .await
        .unwrap();
    let observed = server.finish().await;

    assert_eq!(outcome, GameTokenResult::Refused);
    assert_eq!(observed.requested_v1_program, None);
}

#[tokio::test]
async fn returns_checkpoint_for_trusted_url_and_refuses_untrusted_challenge() {
    let challenge_url = "https://us.account.battle.net/login/challenge/verify-123".to_owned();
    let server = MockBgsServer::start(MockBgsBehavior::Checkpoint(challenge_url.clone()))
        .await
        .unwrap();
    let st = GameToken::parse(SAMPLE_ST).unwrap();

    let outcome = request_game_token_at(server.ws_url(), &st, "Fen")
        .await
        .unwrap();
    let observed = server.finish().await;

    assert_eq!(outcome, GameTokenResult::Checkpoint(challenge_url));
    assert_eq!(observed.requested_v1_program, None);

    let evil_server = MockBgsServer::start(MockBgsBehavior::Checkpoint(
        "https://evil.example/login/challenge/phish".to_owned(),
    ))
    .await
    .unwrap();
    let evil_outcome = request_game_token_at(evil_server.ws_url(), &st, "Fen")
        .await
        .unwrap();
    let _observed = evil_server.finish().await;
    assert_eq!(evil_outcome, GameTokenResult::Refused);
}

#[tokio::test]
async fn reports_error_on_force_disconnect() {
    let server = MockBgsServer::start(MockBgsBehavior::ForceDisconnect(3020))
        .await
        .unwrap();
    let st = GameToken::parse(SAMPLE_ST).unwrap();

    let err = request_game_token_at(server.ws_url(), &st, "WTCG")
        .await
        .unwrap_err();
    let _observed = server.finish().await;

    assert!(err.to_string().contains("3020"), "{err}");
}

#[tokio::test]
async fn dial_ipv4_first_skips_unreachable_first_address() {
    let live = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let live_addr = live.local_addr().unwrap();
    let dead = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = dead.local_addr().unwrap();
    drop(dead);

    let stream = dial_ipv4_first(
        &[dead_addr, live_addr],
        Instant::now() + Duration::from_secs(5),
    )
    .await
    .unwrap();
    assert_eq!(stream.peer_addr().unwrap(), live_addr);
}

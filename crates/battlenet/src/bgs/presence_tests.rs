// SPDX-License-Identifier: GPL-3.0-or-later
//! Unit and mock-server integration tests for BGS presence snapshot and teardown.

use super::*;
use crate::bgs::mock::{MockBgsBehavior, MockBgsServer, MockFriend};
use crate::bgs::{FriendsSnapshotResult, fetch_friends_snapshot_at};
use crate::game_token::GameToken;

const SAMPLE_ST: &str = "US-0123456789abcdef0123456789abcdef-123456";

fn game_entity(code: &[u8], low: u64) -> EntityId {
    EntityId {
        high: (EntityId::GAME_ACCOUNT_KIND << 56) | u64::from(fourcc_bytes(code)),
        low,
    }
}

fn encode_op(group: u32, field_id: u32, unique: u64, value: Option<&[u8]>) -> Vec<u8> {
    let mut key = Vec::new();
    encode_number(&mut key, 1, u64::from(PROGRAM_BATTLE_NET));
    encode_number(&mut key, 2, u64::from(group));
    encode_number(&mut key, 3, u64::from(field_id));
    encode_number(&mut key, 4, unique);

    let mut field = Vec::new();
    encode_bytes(&mut field, 1, &key);
    if let Some(val) = value {
        encode_bytes(&mut field, 2, val);
    }

    let mut op = Vec::new();
    encode_bytes(&mut op, 1, &field);
    encode_number(&mut op, 2, u64::from(value.is_none()));
    op
}

fn encode_state(entity: EntityId, ops: &[Vec<u8>]) -> Vec<u8> {
    let mut state = Vec::new();
    encode_bytes(&mut state, 1, &entity.encode());
    for op in ops {
        encode_bytes(&mut state, 2, op);
    }
    state
}

fn encode_notification(states: &[Vec<u8>]) -> Vec<u8> {
    let mut body = Vec::new();
    for state in states {
        encode_bytes(&mut body, 2, state);
    }
    body
}

fn val_bool(v: bool) -> Vec<u8> {
    let mut out = Vec::new();
    encode_number(&mut out, 2, u64::from(v));
    out
}

fn val_micros(secs: u64) -> Vec<u8> {
    let mut out = Vec::new();
    encode_number(&mut out, 3, secs * 1_000_000);
    out
}

fn val_entity(entity: EntityId) -> Vec<u8> {
    let mut out = Vec::new();
    encode_bytes(&mut out, 10, &entity.encode());
    out
}

fn val_fourcc(code: &str) -> Vec<u8> {
    let mut out = Vec::new();
    encode_bytes(&mut out, 8, code.as_bytes());
    out
}

fn blank_friend(id: u64) -> BgsFriend {
    BgsFriend {
        account_id: id,
        battle_tag: format!("User{id}#1000"),
        full_name: None,
        favorite: false,
        note: None,
        state: BgsOnlineState::Offline,
        playing: None,
        last_online: None,
    }
}

#[test]
fn presence_service_hashes_match_bgs_constants() {
    assert_eq!(PRESENCE_SERVICE, 0xFA07_96FF);
    assert_eq!(PRESENCE_LISTENER, 0x890A_B85F);
    assert_eq!(BATCH_UNSUBSCRIBE, 9);
}

#[test]
fn tracker_resolves_online_playing_idle_busy_offline_and_unknown_program() {
    let mut tracker = PresenceTracker::default();
    let wow = game_entity(b"WoW", 101);
    let app = game_entity(b"App", 102);
    let mobile = game_entity(b"BSAp", 201);
    let custom = game_entity(b"XYZ", 301);

    let acct_body = encode_notification(&[
        encode_state(
            EntityId::account(1),
            &[
                encode_op(
                    GROUP_ACCOUNT,
                    FIELD_ONLINE_GAME_ACCOUNT,
                    1,
                    Some(&val_entity(app)),
                ),
                encode_op(
                    GROUP_ACCOUNT,
                    FIELD_ONLINE_GAME_ACCOUNT,
                    2,
                    Some(&val_entity(wow)),
                ),
            ],
        ),
        encode_state(
            EntityId::account(2),
            &[
                encode_op(
                    GROUP_ACCOUNT,
                    FIELD_ONLINE_GAME_ACCOUNT,
                    1,
                    Some(&val_entity(mobile)),
                ),
                encode_op(GROUP_ACCOUNT, FIELD_BUSY, 0, Some(&val_bool(true))),
            ],
        ),
        encode_state(
            EntityId::account(3),
            &[encode_op(
                GROUP_ACCOUNT,
                FIELD_ONLINE_GAME_ACCOUNT,
                1,
                Some(&val_entity(custom)),
            )],
        ),
        encode_state(
            EntityId::account(4),
            &[encode_op(
                GROUP_ACCOUNT,
                FIELD_LAST_ONLINE,
                0,
                Some(&val_micros(1_700_000_123)),
            )],
        ),
    ]);
    let seen = tracker
        .apply_call(PRESENCE_LISTENER, ON_SUBSCRIBE | 0x4000_0000, &acct_body)
        .unwrap();
    assert_eq!(seen.len(), 4);
    assert_eq!(tracker.discovered_game_accounts().len(), 4);

    let game_body = encode_notification(&[
        encode_state(
            app,
            &[
                encode_op(
                    GROUP_GAME_ACCOUNT,
                    FIELD_GAME_PROGRAM,
                    0,
                    Some(&val_fourcc("App")),
                ),
                encode_op(
                    GROUP_GAME_ACCOUNT,
                    FIELD_GAME_AWAY,
                    0,
                    Some(&val_bool(true)),
                ),
            ],
        ),
        encode_state(
            wow,
            &[
                encode_op(
                    GROUP_GAME_ACCOUNT,
                    FIELD_GAME_PROGRAM,
                    0,
                    Some(&val_fourcc("WoW")),
                ),
                encode_op(
                    GROUP_GAME_ACCOUNT,
                    FIELD_GAME_AWAY,
                    0,
                    Some(&val_bool(false)),
                ),
            ],
        ),
        encode_state(
            custom,
            &[
                encode_op(
                    GROUP_GAME_ACCOUNT,
                    FIELD_GAME_PROGRAM,
                    0,
                    Some(&val_fourcc("XYZ")),
                ),
                encode_op(
                    GROUP_GAME_ACCOUNT,
                    FIELD_GAME_AWAY,
                    0,
                    Some(&val_bool(true)),
                ),
            ],
        ),
    ]);
    tracker.apply_call(PRESENCE_LISTENER, ON_STATE_CHANGED, &game_body);

    let mut f1 = blank_friend(1);
    let mut f2 = blank_friend(2);
    let mut f3 = blank_friend(3);
    let mut f4 = blank_friend(4);
    tracker.apply_to_friend(&mut f1);
    tracker.apply_to_friend(&mut f2);
    tracker.apply_to_friend(&mut f3);
    tracker.apply_to_friend(&mut f4);

    assert_eq!(f1.state, BgsOnlineState::Online);
    assert_eq!(f1.playing.as_deref(), Some("World of Warcraft"));

    assert_eq!(f2.state, BgsOnlineState::Busy);
    assert_eq!(f2.playing, None);

    assert_eq!(f3.state, BgsOnlineState::Away);
    assert_eq!(f3.playing.as_deref(), Some("XYZ"));

    assert_eq!(f4.state, BgsOnlineState::Offline);
    assert_eq!(f4.playing, None);
    assert_eq!(f4.last_online, Some(1_700_000_123));
}

#[tokio::test]
async fn snapshot_fetches_paginated_friends_interleaved_presence_and_unsubscribes() {
    let fixtures = vec![
        MockFriend {
            account_id: 101,
            battle_tag: "Sylvanas#1111".to_owned(),
            full_name: Some("Sylvanas Windrunner".to_owned()),
            favorite: true,
            note: Some("mythic+".to_owned()),
            state: BgsOnlineState::Online,
            program: Some("WoW".to_owned()),
            last_online: None,
        },
        MockFriend {
            account_id: 202,
            battle_tag: "Deckard#2222".to_owned(),
            full_name: None,
            favorite: false,
            note: None,
            state: BgsOnlineState::Away,
            program: Some("Fen".to_owned()),
            last_online: None,
        },
        MockFriend {
            account_id: 303,
            battle_tag: "Kerrigan#3333".to_owned(),
            full_name: None,
            favorite: false,
            note: None,
            state: BgsOnlineState::Busy,
            program: Some("App".to_owned()),
            last_online: None,
        },
        MockFriend {
            account_id: 404,
            battle_tag: "Raynor#4444".to_owned(),
            full_name: None,
            favorite: false,
            note: None,
            state: BgsOnlineState::Offline,
            program: None,
            last_online: Some(1_710_000_000),
        },
    ];

    let server = MockBgsServer::start(MockBgsBehavior::Friends {
        account_id: 77_001,
        friends: fixtures,
        page_size: 2,
        interleave_presence: true,
    })
    .await
    .unwrap();
    let st = GameToken::parse(SAMPLE_ST).unwrap();

    let result = fetch_friends_snapshot_at(server.ws_url(), &st)
        .await
        .unwrap();
    let observed = server.finish().await;

    assert_eq!(observed.friends_pages_requested, 2);
    assert_eq!(observed.presence_subscriptions, 2);
    // 4 friend accounts + 3 online game accounts = 7 entities cleanly unsubscribed in 1 batch.
    assert_eq!(observed.presence_unsubscriptions, 1);
    assert_eq!(observed.unsubscribed_entities, 7);
    let FriendsSnapshotResult::Loaded {
        account_id,
        friends,
    } = result
    else {
        panic!("expected Loaded snapshot, got {result:?}");
    };
    assert_eq!(account_id, Some(77_001));
    assert_eq!(friends.len(), 4);

    assert_eq!(friends[0].account_id, 101);
    assert_eq!(friends[0].battle_tag, "Sylvanas#1111");
    assert_eq!(friends[0].full_name.as_deref(), Some("Sylvanas Windrunner"));
    assert!(friends[0].favorite);
    assert_eq!(friends[0].note.as_deref(), Some("mythic+"));
    assert_eq!(friends[0].state, BgsOnlineState::Online);
    assert_eq!(friends[0].playing.as_deref(), Some("World of Warcraft"));

    assert_eq!(friends[1].state, BgsOnlineState::Away);
    assert_eq!(friends[1].playing.as_deref(), Some("Diablo IV"));

    assert_eq!(friends[2].state, BgsOnlineState::Busy);
    assert_eq!(friends[2].playing, None);

    assert_eq!(friends[3].state, BgsOnlineState::Offline);
    assert_eq!(friends[3].playing, None);
    assert_eq!(friends[3].last_online, Some(1_710_000_000));
}

#[tokio::test]
async fn snapshot_handles_empty_friends_refused_and_checkpoint() {
    let st = GameToken::parse(SAMPLE_ST).unwrap();

    let empty_server = MockBgsServer::start_with_friends(55, Vec::new())
        .await
        .unwrap();
    let empty = fetch_friends_snapshot_at(empty_server.ws_url(), &st)
        .await
        .unwrap();
    let observed = empty_server.finish().await;
    assert_eq!(
        empty,
        FriendsSnapshotResult::Loaded {
            account_id: Some(55),
            friends: Vec::new(),
        }
    );
    assert_eq!(observed.friends_pages_requested, 1);
    assert_eq!(observed.presence_subscriptions, 0);
    assert_eq!(observed.presence_unsubscriptions, 0);

    let refused_server = MockBgsServer::start(MockBgsBehavior::RefuseTokenNotFound)
        .await
        .unwrap();
    let refused = fetch_friends_snapshot_at(refused_server.ws_url(), &st)
        .await
        .unwrap();
    let _observed = refused_server.finish().await;
    assert_eq!(refused, FriendsSnapshotResult::Refused);

    let url = "https://us.account.battle.net/login/challenge/check-9".to_owned();
    let cp_server = MockBgsServer::start(MockBgsBehavior::Checkpoint(url.clone()))
        .await
        .unwrap();
    let cp = fetch_friends_snapshot_at(cp_server.ws_url(), &st)
        .await
        .unwrap();
    let _observed = cp_server.finish().await;
    assert_eq!(cp, FriendsSnapshotResult::Checkpoint(url));
}

#[tokio::test]
async fn snapshot_batches_presence_subscriptions_and_unsubscriptions_over_100_friends() {
    let fixtures: Vec<MockFriend> = (1..=105)
        .map(|id| MockFriend {
            account_id: id,
            battle_tag: format!("Friend{id}#1000"),
            full_name: None,
            favorite: false,
            note: None,
            state: if id <= 2 {
                BgsOnlineState::Online
            } else {
                BgsOnlineState::Offline
            },
            program: (id == 1).then(|| "WTCG".to_owned()),
            last_online: (id > 2).then_some(1_700_000_000 + id),
        })
        .collect();

    let server = MockBgsServer::start_with_friends(88, fixtures)
        .await
        .unwrap();
    let st = GameToken::parse(SAMPLE_ST).unwrap();

    let result = fetch_friends_snapshot_at(server.ws_url(), &st)
        .await
        .unwrap();
    let observed = server.finish().await;

    assert_eq!(observed.friends_pages_requested, 1);
    // 2 batches for 105 accounts (100 + 5) + 1 batch for 2 online game accounts.
    assert_eq!(observed.presence_subscriptions, 3);
    // 105 accounts + 2 online game accounts = 107 entities unsubscribed in 2 batches (100 + 7).
    assert_eq!(observed.presence_unsubscriptions, 2);
    assert_eq!(observed.unsubscribed_entities, 107);
    let FriendsSnapshotResult::Loaded { friends, .. } = result else {
        panic!("expected Loaded snapshot, got {result:?}");
    };
    assert_eq!(friends.len(), 105);
    assert_eq!(friends[0].state, BgsOnlineState::Online);
    assert_eq!(friends[0].playing.as_deref(), Some("Hearthstone"));
    assert_eq!(friends[1].state, BgsOnlineState::Online);
    assert_eq!(friends[1].playing, None);
    assert_eq!(friends[2].state, BgsOnlineState::Offline);
    assert_eq!(friends[2].last_online, Some(1_700_000_003));
}

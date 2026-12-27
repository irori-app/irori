// SPDX-License-Identifier: GPL-3.0-or-later
//! On-demand Battle.net `PresenceService` v1 batch subscription and snapshot
//! aggregation for friend online state, active game title, and last-online time.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::compat::title_for_bgs_program;
use crate::error::Result;

use super::BgsSession;
use super::friends::{BgsFriend, BgsOnlineState};
use super::wire::{
    BATCH_SUBSCRIBE, BATCH_UNSUBSCRIBE, EntityId, ON_STATE_CHANGED, ON_SUBSCRIBE,
    PRESENCE_LISTENER, PRESENCE_SERVICE, all_bytes_in, bytes_in, encode_bytes, encode_number,
    fourcc_bytes, number_in, program_code, string_in,
};

/// Program code for Battle.net's own presence fields (`"BN"`).
const PROGRAM_BATTLE_NET: u32 = 0x424E;
/// Field group for Battle.net account-level presence fields.
const GROUP_ACCOUNT: u32 = 1;
/// Field group for game-account-level presence fields.
const GROUP_GAME_ACCOUNT: u32 = 2;

/// Account field IDs under `PROGRAM_BATTLE_NET` / `GROUP_ACCOUNT`.
const FIELD_ONLINE_GAME_ACCOUNT: u32 = 3;
const FIELD_LAST_ONLINE: u32 = 6;
const FIELD_AWAY: u32 = 7;
const FIELD_BUSY: u32 = 11;

/// Game-account field IDs under `PROGRAM_BATTLE_NET` / `GROUP_GAME_ACCOUNT`.
const FIELD_GAME_ONLINE: u32 = 1;
const FIELD_GAME_PROGRAM: u32 = 3;
const FIELD_GAME_AWAY: u32 = 10;

/// Non-game launcher and mobile app FourCC codes excluded from `playing`.
const PROGRAM_LAUNCHER: u32 = fourcc_bytes(b"App");
const PROGRAM_MOBILE_APP: u32 = fourcc_bytes(b"BSAp");

/// Maximum entities per `PresenceService::BATCH_SUBSCRIBE` / `BATCH_UNSUBSCRIBE` RPC.
const BATCH_SIZE: usize = 100;
/// Client listener object ID for presence subscriptions.
const OBJECT_ID: u64 = 1;
/// Idle settle window after the last received presence notification.
const SETTLE_WINDOW: Duration = Duration::from_millis(400);

#[derive(Debug, Default, Clone)]
struct AccountPresence {
    online_games: BTreeMap<u64, EntityId>,
    last_online: Option<u64>,
    away: bool,
    busy: bool,
}

#[derive(Debug, Default, Clone)]
struct GameAccountPresence {
    online: Option<bool>,
    program: Option<u32>,
    away: bool,
}

#[derive(Debug, Default)]
struct PresenceTracker {
    accounts: HashMap<u64, AccountPresence>,
    game_accounts: HashMap<EntityId, GameAccountPresence>,
}

/// Subscribe to presence for every friend in `friends`, subscribe to any
/// discovered online game accounts, cleanly unsubscribe before returning, and
/// populate `state`, `playing`, and `last_online` on each friend entry.
pub(crate) async fn populate_presence(
    session: &mut BgsSession,
    friends: &mut [BgsFriend],
    session_deadline: Instant,
) -> Result<()> {
    if friends.is_empty() {
        return Ok(());
    }

    let mut tracker = PresenceTracker::default();
    let mut subscribed: Vec<EntityId> = Vec::new();

    let result = populate_presence_inner(
        session,
        friends,
        session_deadline,
        &mut tracker,
        &mut subscribed,
    )
    .await;

    if !subscribed.is_empty() {
        batch_unsubscribe(session, &subscribed).await;
    }

    result?;
    for friend in friends {
        tracker.apply_to_friend(friend);
    }
    Ok(())
}

async fn populate_presence_inner(
    session: &mut BgsSession,
    friends: &[BgsFriend],
    session_deadline: Instant,
    tracker: &mut PresenceTracker,
    subscribed: &mut Vec<EntityId>,
) -> Result<()> {
    let account_entities: Vec<EntityId> = friends
        .iter()
        .map(|friend| EntityId::account(friend.account_id))
        .collect();
    let refused_accounts: HashSet<EntityId> = batch_subscribe(session, &account_entities)
        .await?
        .into_iter()
        .collect();
    let mut expected_accounts = HashSet::new();
    for entity in account_entities {
        if !refused_accounts.contains(&entity) && expected_accounts.insert(entity) {
            subscribed.push(entity);
        }
    }
    drain_expected(session, tracker, &mut expected_accounts, session_deadline).await?;

    let game_entities = tracker.discovered_game_accounts();
    if !game_entities.is_empty() {
        let refused_games: HashSet<EntityId> = batch_subscribe(session, &game_entities)
            .await?
            .into_iter()
            .collect();
        let mut expected_games = HashSet::new();
        for entity in game_entities {
            if !refused_games.contains(&entity) && expected_games.insert(entity) {
                subscribed.push(entity);
            }
        }
        drain_expected(session, tracker, &mut expected_games, session_deadline).await?;
    }

    Ok(())
}

async fn batch_subscribe(session: &mut BgsSession, entities: &[EntityId]) -> Result<Vec<EntityId>> {
    let mut refused = Vec::new();
    for chunk in entities.chunks(BATCH_SIZE) {
        let mut request = Vec::with_capacity(chunk.len() * 20 + 4);
        for entity in chunk {
            let encoded = entity.encode();
            encode_bytes(&mut request, 2, &encoded);
        }
        encode_number(&mut request, 5, OBJECT_ID);
        let answer = session
            .call(PRESENCE_SERVICE, BATCH_SUBSCRIBE, &request)
            .await?;
        for result in all_bytes_in(&answer, 1) {
            if let Some(entity_bytes) = bytes_in(result, 1)
                && let Some(entity) = EntityId::decode(entity_bytes)
            {
                refused.push(entity);
            }
        }
    }
    Ok(refused)
}

/// Best-effort `PresenceService::BATCH_UNSUBSCRIBE` (method 9) teardown before
/// closing the WebSocket so no orphaned subscriptions stay on BGS edge nodes.
async fn batch_unsubscribe(session: &mut BgsSession, entities: &[EntityId]) {
    for chunk in entities.chunks(BATCH_SIZE) {
        if !session.is_open() {
            return;
        }
        let mut request = Vec::with_capacity(chunk.len() * 20 + 4);
        for entity in chunk {
            let encoded = entity.encode();
            encode_bytes(&mut request, 2, &encoded);
        }
        encode_number(&mut request, 3, OBJECT_ID);
        if let Err(err) = session
            .call(PRESENCE_SERVICE, BATCH_UNSUBSCRIBE, &request)
            .await
        {
            tracing::debug!("BGS presence batch_unsubscribe failed during teardown: {err}");
            return;
        }
    }
}

async fn drain_expected(
    session: &mut BgsSession,
    tracker: &mut PresenceTracker,
    expected: &mut HashSet<EntityId>,
    session_deadline: Instant,
) -> Result<()> {
    let mut idle_deadline = Instant::now() + SETTLE_WINDOW;
    while !expected.is_empty() {
        let now = Instant::now();
        let effective = session_deadline.min(idle_deadline);
        let Some(wait) = effective.checked_duration_since(now) else {
            break;
        };
        if wait.is_zero() {
            break;
        }
        let Some((service, method, body)) = session.try_next_server_call(wait).await? else {
            break;
        };
        if let Some(reported) = tracker.apply_call(service, method, &body) {
            for entity in reported {
                expected.remove(&entity);
            }
            idle_deadline = Instant::now() + SETTLE_WINDOW;
        }
    }
    Ok(())
}

impl PresenceTracker {
    /// Apply a server-initiated RPC call if it targets `PresenceListener`.
    /// Returns the entities reported in the notification, or `None` for other calls.
    fn apply_call(&mut self, service: u32, method: u32, body: &[u8]) -> Option<Vec<EntityId>> {
        let clean_method = method & 0x3FFF_FFFF;
        if service != PRESENCE_LISTENER || !matches!(clean_method, ON_SUBSCRIBE | ON_STATE_CHANGED)
        {
            return None;
        }

        let mut reported = Vec::new();
        for state in all_bytes_in(body, 2) {
            let Some(entity) = bytes_in(state, 1).and_then(EntityId::decode) else {
                continue;
            };
            reported.push(entity);
            match entity.kind() {
                EntityId::ACCOUNT_KIND => {
                    let account = self.accounts.entry(entity.low).or_default();
                    for op in all_bytes_in(state, 2) {
                        apply_account_op(account, op);
                    }
                }
                EntityId::GAME_ACCOUNT_KIND => {
                    let game = self.game_accounts.entry(entity).or_default();
                    for op in all_bytes_in(state, 2) {
                        apply_game_op(game, op);
                    }
                }
                _ => {}
            }
        }
        Some(reported)
    }

    fn discovered_game_accounts(&self) -> Vec<EntityId> {
        let unique: BTreeSet<EntityId> = self
            .accounts
            .values()
            .flat_map(|account| account.online_games.values().copied())
            .filter(|entity| !self.game_accounts.contains_key(entity))
            .collect();
        unique.into_iter().collect()
    }

    fn apply_to_friend(&self, friend: &mut BgsFriend) {
        let Some(account) = self.accounts.get(&friend.account_id) else {
            return;
        };
        friend.last_online = account.last_online;

        let online: Vec<(EntityId, Option<&GameAccountPresence>)> = account
            .online_games
            .values()
            .map(|&entity| (entity, self.game_accounts.get(&entity)))
            .filter(|(_, game)| game.and_then(|g| g.online) != Some(false))
            .collect();

        if online.is_empty() {
            friend.state = BgsOnlineState::Offline;
            friend.playing = None;
            return;
        }

        let known: Vec<&GameAccountPresence> = online.iter().filter_map(|(_, g)| *g).collect();
        let all_idle =
            !known.is_empty() && known.len() == online.len() && known.iter().all(|game| game.away);

        friend.state = if account.busy {
            BgsOnlineState::Busy
        } else if account.away || all_idle {
            BgsOnlineState::Away
        } else {
            BgsOnlineState::Online
        };

        friend.playing = online.iter().find_map(|(entity, game)| {
            let program = game.and_then(|g| g.program).unwrap_or(entity.high as u32);
            if program == 0 || program == PROGRAM_LAUNCHER || program == PROGRAM_MOBILE_APP {
                return None;
            }
            let code = program_code(program);
            if code.is_empty() {
                return None;
            }
            Some(
                title_for_bgs_program(&code)
                    .map(str::to_owned)
                    .unwrap_or(code),
            )
        });
    }
}

struct FieldOp<'a> {
    program: u32,
    group: u32,
    field: u32,
    unique_id: u64,
    value: Option<&'a [u8]>,
}

fn decode_field_op(operation: &[u8]) -> Option<FieldOp<'_>> {
    let field = bytes_in(operation, 1)?;
    let key = bytes_in(field, 1)?;
    let cleared = number_in(operation, 2) == Some(1);
    Some(FieldOp {
        program: number_in(key, 1)? as u32,
        group: number_in(key, 2)? as u32,
        field: number_in(key, 3)? as u32,
        unique_id: number_in(key, 4).unwrap_or(0),
        value: if cleared { None } else { bytes_in(field, 2) },
    })
}

fn variant_bool(value: Option<&[u8]>) -> bool {
    value.and_then(|v| number_in(v, 2)) == Some(1)
}

fn variant_seconds(value: Option<&[u8]>) -> Option<u64> {
    let micros = value.and_then(|v| number_in(v, 3))?;
    (micros > 0).then_some(micros / 1_000_000)
}

fn variant_entity(value: Option<&[u8]>) -> Option<EntityId> {
    value
        .and_then(|v| bytes_in(v, 10))
        .and_then(EntityId::decode)
}

fn variant_program(value: Option<&[u8]>) -> Option<u32> {
    let code = value.and_then(|v| string_in(v, 8))?;
    (!code.is_empty() && code.len() <= 4).then(|| fourcc_bytes(code.as_bytes()))
}

fn apply_account_op(account: &mut AccountPresence, raw_op: &[u8]) {
    let Some(op) = decode_field_op(raw_op) else {
        return;
    };
    if op.program != PROGRAM_BATTLE_NET || op.group != GROUP_ACCOUNT {
        return;
    }
    match op.field {
        FIELD_ONLINE_GAME_ACCOUNT => match variant_entity(op.value) {
            Some(game) => {
                account.online_games.insert(op.unique_id, game);
            }
            None => {
                account.online_games.remove(&op.unique_id);
            }
        },
        FIELD_LAST_ONLINE => account.last_online = variant_seconds(op.value),
        FIELD_AWAY => account.away = variant_bool(op.value),
        FIELD_BUSY => account.busy = variant_bool(op.value),
        _ => {}
    }
}

fn apply_game_op(game: &mut GameAccountPresence, raw_op: &[u8]) {
    let Some(op) = decode_field_op(raw_op) else {
        return;
    };
    if op.program != PROGRAM_BATTLE_NET || op.group != GROUP_GAME_ACCOUNT {
        return;
    }
    match op.field {
        FIELD_GAME_ONLINE => game.online = op.value.map(|_| variant_bool(op.value)),
        FIELD_GAME_PROGRAM => game.program = variant_program(op.value),
        FIELD_GAME_AWAY => game.away = variant_bool(op.value),
        _ => {}
    }
}

#[cfg(test)]
#[path = "presence_tests.rs"]
mod tests;

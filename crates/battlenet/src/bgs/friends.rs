// SPDX-License-Identifier: GPL-3.0-or-later
//! On-demand Battle.net `FriendsService` v2 pagination and friend record parser.

use std::time::{Duration, Instant};

use crate::error::Result;
use crate::game_token::GameToken;
use crate::ribbit::Region;

use super::presence;
use super::wire::{
    FRIENDS_SERVICE, GET_FRIENDS, all_bytes_in, bytes_in, encode_bytes, encode_number, number_in,
    string_in,
};
use super::{BgsSession, DEFAULT_TIMEOUT, Verdict, endpoint_url_for_token};

/// Attribute name storing a friend's user-written note.
const ATTR_NOTE: &str = "friend_note";
/// Attribute name storing a friend's group membership (`1` = Favorites).
const ATTR_GROUP: &str = "group_membership";
/// Group ID representing the Favorites group.
const GROUP_FAVORITES: u64 = 1;
/// Hard ceiling on paginated `GET_FRIENDS` rounds to prevent runaway servers.
const MAX_PAGES: usize = 100;

/// Online presence state for a Battle.net friend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BgsOnlineState {
    Online,
    Away,
    Busy,
    #[default]
    Offline,
}

/// Snapshot entry for a single Battle.net friend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BgsFriend {
    pub account_id: u64,
    pub battle_tag: String,
    pub full_name: Option<String>,
    pub favorite: bool,
    pub note: Option<String>,
    pub state: BgsOnlineState,
    pub playing: Option<String>,
    pub last_online: Option<u64>,
}

/// Outcome of an on-demand [`fetch_friends_snapshot`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FriendsSnapshotResult {
    /// Authenticated and loaded a one-shot friends + presence snapshot.
    Loaded {
        account_id: Option<u64>,
        friends: Vec<BgsFriend>,
    },
    /// The stored `ST` token was refused; caller should clear it and prompt sign-in.
    Refused,
    /// The login server requested completing a web challenge at this URL first.
    Checkpoint(String),
}

/// Connect on demand to Battle.net's regional BGS server, verify `st_token`,
/// fetch a single friends + presence snapshot, and close the socket immediately.
pub async fn fetch_friends_snapshot(
    region: Region,
    st_token: &GameToken,
) -> Result<FriendsSnapshotResult> {
    let url = endpoint_url_for_token(region, st_token);
    fetch_friends_snapshot_at(&url, st_token).await
}

/// Connect on demand to a custom `ws://` or `wss://` BGS endpoint, verify
/// `st_token`, fetch a single friends + presence snapshot, and close the socket
/// immediately. Used by offline tests with a local mock server.
pub async fn fetch_friends_snapshot_at(
    ws_url: &str,
    st_token: &GameToken,
) -> Result<FriendsSnapshotResult> {
    fetch_friends_snapshot_with_timeout(ws_url, st_token, DEFAULT_TIMEOUT).await
}

async fn fetch_friends_snapshot_with_timeout(
    ws_url: &str,
    st_token: &GameToken,
    timeout: Duration,
) -> Result<FriendsSnapshotResult> {
    let deadline = Instant::now() + timeout;
    let mut session = BgsSession::connect(ws_url, timeout).await?;
    let outcome = match session.verify_web_credentials(st_token).await {
        Ok(Verdict::SignedIn(account_id)) => {
            fetch_snapshot_on_session(&mut session, account_id, deadline).await
        }
        Ok(Verdict::Refused) => Ok(FriendsSnapshotResult::Refused),
        Ok(Verdict::Checkpoint(url)) => Ok(FriendsSnapshotResult::Checkpoint(url)),
        Err(err) => Err(err),
    };
    session.close().await;
    outcome
}

async fn fetch_snapshot_on_session(
    session: &mut BgsSession,
    account_id: Option<u64>,
    deadline: Instant,
) -> Result<FriendsSnapshotResult> {
    let mut friends = fetch_friends(session).await?;
    if !friends.is_empty() {
        presence::populate_presence(session, &mut friends, deadline).await?;
    }
    Ok(FriendsSnapshotResult::Loaded {
        account_id,
        friends,
    })
}

/// Fetch all friends via paginated `FriendsService::GET_FRIENDS` (up to 100 pages).
pub(crate) async fn fetch_friends(session: &mut BgsSession) -> Result<Vec<BgsFriend>> {
    let mut friends = Vec::new();
    let mut continuation: Option<u64> = None;

    for _ in 0..MAX_PAGES {
        let request = encode_get_friends_request(continuation);
        let answer = session.call(FRIENDS_SERVICE, GET_FRIENDS, &request).await?;
        for raw in all_bytes_in(&answer, 1) {
            if let Some(friend) = decode_friend(raw) {
                friends.push(friend);
            }
        }
        continuation = number_in(&answer, 2).filter(|&next| next != 0);
        if continuation.is_none() {
            break;
        }
    }

    Ok(friends)
}

fn encode_get_friends_request(continuation: Option<u64>) -> Vec<u8> {
    let mut options = Vec::with_capacity(4);
    encode_number(&mut options, 1, 1);

    let mut request = Vec::with_capacity(16);
    encode_bytes(&mut request, 1, &options);
    if let Some(next) = continuation {
        encode_number(&mut request, 2, next);
    }
    request
}

pub(crate) fn decode_friend(message: &[u8]) -> Option<BgsFriend> {
    let account_id = number_in(message, 1)?;
    let battle_tag = string_in(message, 3).unwrap_or_default().to_owned();
    let full_name = string_in(message, 4)
        .filter(|name| !name.is_empty())
        .map(str::to_owned);

    let mut favorite = false;
    let mut note = None;

    for attribute in all_bytes_in(message, 5) {
        let Some(name) = string_in(attribute, 1) else {
            continue;
        };
        let value = bytes_in(attribute, 2).unwrap_or_default();
        match name {
            ATTR_NOTE => {
                note = string_in(value, 4)
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned);
            }
            ATTR_GROUP => {
                let group = number_in(value, 6).or_else(|| number_in(value, 2));
                favorite = group == Some(GROUP_FAVORITES);
            }
            _ => {}
        }
    }

    Some(BgsFriend {
        account_id,
        battle_tag,
        full_name,
        favorite,
        note,
        state: BgsOnlineState::Offline,
        playing: None,
        last_online: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bgs::wire::{decode_fields, service_hash};

    fn encode_attr_text(name: &str, text: &str) -> Vec<u8> {
        let mut val = Vec::new();
        encode_bytes(&mut val, 4, text.as_bytes());
        let mut attr = Vec::new();
        encode_bytes(&mut attr, 1, name.as_bytes());
        encode_bytes(&mut attr, 2, &val);
        attr
    }

    fn encode_attr_num(name: &str, field: u32, num: u64) -> Vec<u8> {
        let mut val = Vec::new();
        encode_number(&mut val, field, num);
        let mut attr = Vec::new();
        encode_bytes(&mut attr, 1, name.as_bytes());
        encode_bytes(&mut attr, 2, &val);
        attr
    }

    #[test]
    fn friends_service_hash_is_v2_client_service() {
        assert_eq!(
            FRIENDS_SERVICE,
            service_hash("bnet.protocol.friends.v2.client.FriendsService")
        );
        assert_ne!(FRIENDS_SERVICE, 0xA3DD_B1BD);
    }

    #[test]
    fn encodes_get_friends_request_with_names_and_optional_continuation() {
        let first = encode_get_friends_request(None);
        let opts = bytes_in(&first, 1).unwrap();
        assert_eq!(number_in(opts, 1), Some(1));
        assert_eq!(number_in(&first, 2), None);

        let second = encode_get_friends_request(Some(77));
        assert_eq!(number_in(&second, 2), Some(77));
        assert!(decode_fields(&second).is_some());
    }

    #[test]
    fn decodes_friend_with_real_id_favorite_and_note() {
        let mut msg = Vec::new();
        encode_number(&mut msg, 1, 42);
        encode_number(&mut msg, 2, 2);
        encode_bytes(&mut msg, 3, b"Thrall#1234");
        encode_bytes(&mut msg, 4, b"Go'el");
        encode_bytes(&mut msg, 5, &encode_attr_num(ATTR_GROUP, 6, 1));
        encode_bytes(&mut msg, 5, &encode_attr_text(ATTR_NOTE, "raid tank"));

        let friend = decode_friend(&msg).unwrap();
        assert_eq!(friend.account_id, 42);
        assert_eq!(friend.battle_tag, "Thrall#1234");
        assert_eq!(friend.full_name.as_deref(), Some("Go'el"));
        assert!(friend.favorite);
        assert_eq!(friend.note.as_deref(), Some("raid tank"));
        assert_eq!(friend.state, BgsOnlineState::Offline);
        assert_eq!(friend.playing, None);
        assert_eq!(friend.last_online, None);
    }

    #[test]
    fn decodes_plain_friend_ignores_empty_strings_and_rejects_missing_id() {
        let mut msg = Vec::new();
        encode_number(&mut msg, 1, 9);
        encode_bytes(&mut msg, 3, b"Jaina#5678");
        encode_bytes(&mut msg, 4, b"");
        encode_bytes(&mut msg, 5, &encode_attr_num(ATTR_GROUP, 2, 2));
        encode_bytes(&mut msg, 5, &encode_attr_text(ATTR_NOTE, ""));

        let friend = decode_friend(&msg).unwrap();
        assert_eq!(friend.full_name, None);
        assert!(!friend.favorite);
        assert_eq!(friend.note, None);

        let mut no_id = Vec::new();
        encode_bytes(&mut no_id, 3, b"Ghost#0001");
        assert_eq!(decode_friend(&no_id), None);
    }
}

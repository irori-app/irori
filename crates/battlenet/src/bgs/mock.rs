// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline mock BGS WebSocket server for deterministic integration tests in
//! `irori-battlenet-api` and `irori-battlenet`.

use std::sync::Arc;

use futures::{SinkExt as _, StreamExt as _};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    Callback, ErrorResponse, Request, Response,
};
use tokio_tungstenite::tungstenite::http::HeaderValue;

use super::wire::{
    AUTHENTICATION, AUTHENTICATION_2, AUTHENTICATION_LISTENER, BATCH_SUBSCRIBE, BATCH_UNSUBSCRIBE,
    CHALLENGE_LISTENER, CONNECT, CONNECTION, ECHO, EntityId, FORCE_DISCONNECT, FRIENDS_SERVICE,
    GENERATE_AUTH_TOKEN, GENERATE_WEB_CREDENTIALS, GET_FRIENDS, Incoming, LOGON,
    ON_EXTERNAL_CHALLENGE, ON_LOGON_COMPLETE, ON_SUBSCRIBE, PRESENCE_LISTENER, PRESENCE_SERVICE,
    TOKEN_NOT_FOUND, VERIFY_WEB_CREDENTIALS, all_bytes_in, bytes_in, decode_frame,
    encode_answer_frame, encode_bytes, encode_fixed64, encode_frame, encode_number, fourcc_bytes,
    number_in,
};
use super::{BGS_SUBPROTOCOL, BgsOnlineState};

/// Friend fixture served by [`MockBgsServer::start_with_friends`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockFriend {
    pub account_id: u64,
    pub battle_tag: String,
    pub full_name: Option<String>,
    pub favorite: bool,
    pub note: Option<String>,
    pub state: BgsOnlineState,
    /// Optional BGS FourCC program code (e.g. `"WoW"`, `"Fen"`, `"App"`, `"BSAp"`).
    /// When `state != Offline` and `program` is `None`, the mock emits an online
    /// `"App"` launcher game account.
    pub program: Option<String>,
    /// Last-online timestamp in Unix seconds (encoded as microseconds on the wire).
    pub last_online: Option<u64>,
}

/// Behavior programmed into [`MockBgsServer`] for a test scenario.
#[derive(Debug, Clone)]
pub enum MockBgsBehavior {
    /// Accept `VERIFY_WEB_CREDENTIALS` with `account_id`, then issue `game_token`
    /// from `AUTHENTICATION::GENERATE_WEB_CREDENTIALS`.
    IssueV1 { account_id: u64, game_token: String },
    /// Accept `VERIFY_WEB_CREDENTIALS`, refuse `AUTHENTICATION::GENERATE_WEB_CREDENTIALS`
    /// with status `3`, and issue `game_token` from `AUTHENTICATION_2::GENERATE_AUTH_TOKEN`.
    IssueV2Fallback { account_id: u64, game_token: String },
    /// Accept `VERIFY_WEB_CREDENTIALS` with `account_id`, answer paginated
    /// `FriendsService::GET_FRIENDS`, and emit `PresenceListener::ON_SUBSCRIBE`
    /// notifications for subscribed account and game-account entities.
    Friends {
        account_id: u64,
        friends: Vec<MockFriend>,
        /// Maximum friends returned per `GET_FRIENDS` page (`0` returns all in one page).
        page_size: usize,
        /// When `true`, emit `ON_SUBSCRIBE` before the `BATCH_SUBSCRIBE` RPC answer.
        interleave_presence: bool,
    },
    /// Refuse `VERIFY_WEB_CREDENTIALS` with `ERROR_TOKEN_NOT_FOUND` (49).
    RefuseTokenNotFound,
    /// Respond to `VERIFY_WEB_CREDENTIALS` with an external challenge checkpoint URL.
    Checkpoint(String),
    /// Send a `CONNECTION::FORCE_DISCONNECT` after `CONNECT`.
    ForceDisconnect(u64),
}

/// Recorded client metadata observed by [`MockBgsServer`] during a handshake.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ObservedHandshake {
    pub subprotocol: Option<String>,
    pub logon_program: Option<String>,
    pub logon_version: Option<String>,
    pub verified_st_token: Option<String>,
    pub requested_v1_program: Option<u32>,
    pub requested_v2_program: Option<u32>,
    pub echo_replied: bool,
    pub friends_pages_requested: usize,
    pub presence_subscriptions: usize,
    pub presence_unsubscriptions: usize,
    pub unsubscribed_entities: usize,
}

struct SubprotocolCallback {
    observed: Arc<Mutex<ObservedHandshake>>,
}

impl Callback for SubprotocolCallback {
    fn on_request(
        self,
        request: &Request,
        mut response: Response,
    ) -> std::result::Result<Response, ErrorResponse> {
        if let Some(proto) = request.headers().get("Sec-WebSocket-Protocol")
            && let Ok(text) = proto.to_str()
        {
            if let Ok(mut guard) = self.observed.try_lock() {
                guard.subprotocol = Some(text.to_owned());
            }
            if text == BGS_SUBPROTOCOL {
                response.headers_mut().insert(
                    "Sec-WebSocket-Protocol",
                    HeaderValue::from_static(BGS_SUBPROTOCOL),
                );
            }
        }
        Ok(response)
    }
}

/// Local `ws://127.0.0.1:<port>/` mock BGS server running on Tokio.
pub struct MockBgsServer {
    ws_url: String,
    observed: Arc<Mutex<ObservedHandshake>>,
    task: JoinHandle<()>,
}

impl MockBgsServer {
    /// Bind an ephemeral loopback listener and serve one BGS session.
    pub async fn start(behavior: MockBgsBehavior) -> std::io::Result<Self> {
        Self::start_with_options(behavior, false).await
    }

    /// Bind an ephemeral loopback listener serving a friends + presence snapshot
    /// for `account_id` with `friends`.
    pub async fn start_with_friends(
        account_id: u64,
        friends: Vec<MockFriend>,
    ) -> std::io::Result<Self> {
        Self::start(MockBgsBehavior::Friends {
            account_id,
            friends,
            page_size: 0,
            interleave_presence: false,
        })
        .await
    }

    /// Bind an ephemeral loopback listener, optionally injecting a
    /// `CONNECTION::ECHO` frame before answering `CONNECT`.
    pub async fn start_with_options(
        behavior: MockBgsBehavior,
        inject_echo: bool,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let ws_url = format!("ws://{addr}/");
        let observed = Arc::new(Mutex::new(ObservedHandshake::default()));
        let observed_task = Arc::clone(&observed);

        let task = tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let callback = SubprotocolCallback {
                observed: Arc::clone(&observed_task),
            };
            let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(stream, callback).await else {
                return;
            };
            serve_session(&mut ws, behavior, inject_echo, &observed_task).await;
        });

        Ok(Self {
            ws_url,
            observed,
            task,
        })
    }

    /// `ws://127.0.0.1:<port>/` endpoint URL for [`super::request_game_token_at`].
    pub fn ws_url(&self) -> &str {
        &self.ws_url
    }

    /// Wait for the mock server task to finish and return the observed client frames.
    pub async fn finish(self) -> ObservedHandshake {
        if let Err(err) = self.task.await {
            tracing::debug!("mock BGS server task exited with join error: {err}");
        }
        self.observed.lock().await.clone()
    }
}

async fn send_bin<S>(ws: &mut S, bytes: Vec<u8>) -> bool
where
    S: futures::Sink<Message> + Unpin,
{
    ws.send(Message::Binary(bytes.into())).await.is_ok()
}

async fn next_binary<S>(ws: &mut S) -> Option<Vec<u8>>
where
    S: futures::Stream<Item = std::result::Result<Message, tokio_tungstenite::tungstenite::Error>>
        + Unpin,
{
    while let Some(Ok(msg)) = ws.next().await {
        match msg {
            Message::Binary(data) => return Some(data.to_vec()),
            Message::Close(_) => return None,
            _ => {}
        }
    }
    None
}

async fn serve_session<S>(
    ws: &mut S,
    behavior: MockBgsBehavior,
    inject_echo: bool,
    observed: &Arc<Mutex<ObservedHandshake>>,
) where
    S: futures::Sink<Message>
        + futures::Stream<Item = std::result::Result<Message, tokio_tungstenite::tungstenite::Error>>
        + Unpin,
{
    while let Some(data) = next_binary(ws).await {
        let Some((incoming, rpc_token, body)) = decode_frame(&data) else {
            return;
        };
        match incoming {
            Incoming::Call {
                service: CONNECTION,
                method: CONNECT,
            } => {
                if inject_echo {
                    let mut echo_req = Vec::new();
                    encode_fixed64(&mut echo_req, 1, 999);
                    encode_bytes(&mut echo_req, 3, b"ping");
                    let Ok(frame) = encode_frame(CONNECTION, ECHO, 77, &echo_req) else {
                        return;
                    };
                    if !send_bin(ws, frame).await {
                        return;
                    }
                    let Some(reply_data) = next_binary(ws).await else {
                        return;
                    };
                    if let Some((
                        Incoming::Answer {
                            token: 77,
                            status: 0,
                        },
                        _,
                        reply_body,
                    )) = decode_frame(&reply_data)
                        && number_in(reply_body, 1) == Some(999)
                        && bytes_in(reply_body, 2) == Some(b"ping".as_slice())
                    {
                        observed.lock().await.echo_replied = true;
                    }
                }
                let Ok(reply) = encode_answer_frame(rpc_token, 0, &[]) else {
                    return;
                };
                if !send_bin(ws, reply).await {
                    return;
                }
                if let MockBgsBehavior::ForceDisconnect(code) = behavior {
                    let mut bye = Vec::new();
                    encode_number(&mut bye, 1, code);
                    let Ok(frame) = encode_frame(CONNECTION, FORCE_DISCONNECT, 1, &bye) else {
                        return;
                    };
                    let _ok = send_bin(ws, frame).await;
                    return;
                }
            }
            Incoming::Call {
                service: AUTHENTICATION,
                method: LOGON,
            } => {
                {
                    let mut guard = observed.lock().await;
                    guard.logon_program = bytes_in(body, 1)
                        .and_then(|b| std::str::from_utf8(b).ok())
                        .map(str::to_owned);
                    guard.logon_version = bytes_in(body, 5)
                        .and_then(|b| std::str::from_utf8(b).ok())
                        .map(str::to_owned);
                }
                let Ok(reply) = encode_answer_frame(rpc_token, 0, &[]) else {
                    return;
                };
                let Ok(challenge) = encode_frame(CHALLENGE_LISTENER, ON_EXTERNAL_CHALLENGE, 2, &[])
                else {
                    return;
                };
                if !send_bin(ws, reply).await || !send_bin(ws, challenge).await {
                    return;
                }
            }
            Incoming::Call {
                service: AUTHENTICATION,
                method: VERIFY_WEB_CREDENTIALS,
            } => {
                if let Some(st) = bytes_in(body, 1).and_then(|b| std::str::from_utf8(b).ok()) {
                    observed.lock().await.verified_st_token = Some(st.to_owned());
                }
                let Ok(reply) = encode_answer_frame(rpc_token, 0, &[]) else {
                    return;
                };
                if !send_bin(ws, reply).await {
                    return;
                }
                let next_frame = match &behavior {
                    MockBgsBehavior::IssueV1 { account_id, .. }
                    | MockBgsBehavior::IssueV2Fallback { account_id, .. }
                    | MockBgsBehavior::Friends { account_id, .. } => {
                        let mut entity = Vec::new();
                        encode_number(&mut entity, 1, 1);
                        encode_number(&mut entity, 2, *account_id);
                        let mut complete = Vec::new();
                        encode_number(&mut complete, 1, 0);
                        encode_bytes(&mut complete, 2, &entity);
                        encode_frame(AUTHENTICATION_LISTENER, ON_LOGON_COMPLETE, 3, &complete)
                    }
                    MockBgsBehavior::RefuseTokenNotFound => {
                        let mut complete = Vec::new();
                        encode_number(&mut complete, 1, TOKEN_NOT_FOUND);
                        encode_frame(AUTHENTICATION_LISTENER, ON_LOGON_COMPLETE, 3, &complete)
                    }
                    MockBgsBehavior::Checkpoint(url) => {
                        let mut ch = Vec::new();
                        encode_bytes(&mut ch, 3, url.as_bytes());
                        encode_frame(CHALLENGE_LISTENER, ON_EXTERNAL_CHALLENGE, 3, &ch)
                    }
                    MockBgsBehavior::ForceDisconnect(_) => return,
                };
                let Ok(frame) = next_frame else {
                    return;
                };
                if !send_bin(ws, frame).await {
                    return;
                }
            }
            Incoming::Call {
                service: AUTHENTICATION,
                method: GENERATE_WEB_CREDENTIALS,
            } => {
                let ok = handle_generate_v1(ws, rpc_token, body, &behavior, observed).await;
                if !ok {
                    return;
                }
            }
            Incoming::Call {
                service: AUTHENTICATION_2,
                method: GENERATE_AUTH_TOKEN,
            } => {
                let ok = handle_generate_v2(ws, rpc_token, body, &behavior, observed).await;
                if !ok {
                    return;
                }
            }
            Incoming::Call {
                service: FRIENDS_SERVICE,
                method: GET_FRIENDS,
            } => {
                observed.lock().await.friends_pages_requested += 1;
                if !handle_get_friends(ws, rpc_token, body, &behavior).await {
                    return;
                }
            }
            Incoming::Call {
                service: PRESENCE_SERVICE,
                method: BATCH_SUBSCRIBE,
            } => {
                observed.lock().await.presence_subscriptions += 1;
                if !handle_batch_subscribe(ws, rpc_token, body, &behavior).await {
                    return;
                }
            }
            Incoming::Call {
                service: PRESENCE_SERVICE,
                method: BATCH_UNSUBSCRIBE,
            } => {
                let ok = handle_batch_unsubscribe(ws, rpc_token, body, observed).await;
                if !ok {
                    return;
                }
            }
            _ => {}
        }
    }
}

async fn handle_generate_v1<S>(
    ws: &mut S,
    rpc_token: u32,
    body: &[u8],
    behavior: &MockBgsBehavior,
    observed: &Arc<Mutex<ObservedHandshake>>,
) -> bool
where
    S: futures::Sink<Message> + Unpin,
{
    observed.lock().await.requested_v1_program =
        number_in(body, 1).and_then(|v| u32::try_from(v).ok());
    let reply = match behavior {
        MockBgsBehavior::IssueV1 { game_token, .. } => {
            let mut answer = Vec::new();
            encode_bytes(&mut answer, 1, game_token.as_bytes());
            encode_answer_frame(rpc_token, 0, &answer)
        }
        _ => encode_answer_frame(rpc_token, 3, &[]),
    };
    let Ok(frame) = reply else {
        return false;
    };
    send_bin(ws, frame).await
}

async fn handle_generate_v2<S>(
    ws: &mut S,
    rpc_token: u32,
    body: &[u8],
    behavior: &MockBgsBehavior,
    observed: &Arc<Mutex<ObservedHandshake>>,
) -> bool
where
    S: futures::Sink<Message> + Unpin,
{
    observed.lock().await.requested_v2_program =
        number_in(body, 1).and_then(|v| u32::try_from(v).ok());
    let reply = match behavior {
        MockBgsBehavior::IssueV2Fallback { game_token, .. } => {
            let mut answer = Vec::new();
            encode_bytes(&mut answer, 1, game_token.as_bytes());
            encode_answer_frame(rpc_token, 0, &answer)
        }
        _ => encode_answer_frame(rpc_token, 3, &[]),
    };
    let Ok(frame) = reply else {
        return false;
    };
    send_bin(ws, frame).await
}

async fn handle_batch_unsubscribe<S>(
    ws: &mut S,
    rpc_token: u32,
    body: &[u8],
    observed: &Arc<Mutex<ObservedHandshake>>,
) -> bool
where
    S: futures::Sink<Message> + Unpin,
{
    let entity_count = all_bytes_in(body, 2)
        .into_iter()
        .filter(|raw| EntityId::decode(raw).is_some())
        .count();
    {
        let mut guard = observed.lock().await;
        guard.presence_unsubscriptions += 1;
        guard.unsubscribed_entities += entity_count;
    }
    let Ok(frame) = encode_answer_frame(rpc_token, 0, &[]) else {
        return false;
    };
    send_bin(ws, frame).await
}

async fn handle_get_friends<S>(
    ws: &mut S,
    rpc_token: u32,
    body: &[u8],
    behavior: &MockBgsBehavior,
) -> bool
where
    S: futures::Sink<Message> + Unpin,
{
    let MockBgsBehavior::Friends {
        friends, page_size, ..
    } = behavior
    else {
        let Ok(frame) = encode_answer_frame(rpc_token, 3, &[]) else {
            return false;
        };
        return send_bin(ws, frame).await;
    };

    let start = number_in(body, 2)
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(0)
        .min(friends.len());
    let chunk_size = if *page_size == 0 {
        friends.len().max(1)
    } else {
        *page_size
    };
    let end = start.saturating_add(chunk_size).min(friends.len());

    let mut answer = Vec::new();
    for friend in friends.get(start..end).unwrap_or_default() {
        let encoded = encode_mock_friend(friend);
        encode_bytes(&mut answer, 1, &encoded);
    }
    if end < friends.len() {
        encode_number(&mut answer, 2, end as u64);
    }

    let Ok(frame) = encode_answer_frame(rpc_token, 0, &answer) else {
        return false;
    };
    send_bin(ws, frame).await
}

async fn handle_batch_subscribe<S>(
    ws: &mut S,
    rpc_token: u32,
    body: &[u8],
    behavior: &MockBgsBehavior,
) -> bool
where
    S: futures::Sink<Message> + Unpin,
{
    let MockBgsBehavior::Friends {
        friends,
        interleave_presence,
        ..
    } = behavior
    else {
        let Ok(frame) = encode_answer_frame(rpc_token, 3, &[]) else {
            return false;
        };
        return send_bin(ws, frame).await;
    };

    let mut notif_body = Vec::new();
    for raw_entity in all_bytes_in(body, 2) {
        let Some(entity) = EntityId::decode(raw_entity) else {
            continue;
        };
        if let Some(state) = encode_mock_presence_state(entity, friends) {
            encode_bytes(&mut notif_body, 2, &state);
        }
    }

    let Ok(answer_frame) = encode_answer_frame(rpc_token, 0, &[]) else {
        return false;
    };
    let notif_frame = if notif_body.is_empty() {
        None
    } else {
        encode_frame(
            PRESENCE_LISTENER,
            ON_SUBSCRIBE,
            100 + rpc_token,
            &notif_body,
        )
        .ok()
    };

    if *interleave_presence {
        if let Some(notif) = notif_frame
            && !send_bin(ws, notif).await
        {
            return false;
        }
        send_bin(ws, answer_frame).await
    } else {
        if !send_bin(ws, answer_frame).await {
            return false;
        }
        match notif_frame {
            Some(notif) => send_bin(ws, notif).await,
            None => true,
        }
    }
}

fn encode_mock_friend(friend: &MockFriend) -> Vec<u8> {
    let mut out = Vec::new();
    encode_number(&mut out, 1, friend.account_id);
    encode_number(&mut out, 2, if friend.full_name.is_some() { 2 } else { 1 });
    encode_bytes(&mut out, 3, friend.battle_tag.as_bytes());
    if let Some(name) = &friend.full_name {
        encode_bytes(&mut out, 4, name.as_bytes());
    }
    if friend.favorite {
        let mut val = Vec::new();
        encode_number(&mut val, 6, 1);
        let mut attr = Vec::new();
        encode_bytes(&mut attr, 1, b"group_membership");
        encode_bytes(&mut attr, 2, &val);
        encode_bytes(&mut out, 5, &attr);
    }
    if let Some(note) = &friend.note {
        let mut val = Vec::new();
        encode_bytes(&mut val, 4, note.as_bytes());
        let mut attr = Vec::new();
        encode_bytes(&mut attr, 1, b"friend_note");
        encode_bytes(&mut attr, 2, &val);
        encode_bytes(&mut out, 5, &attr);
    }
    out
}

fn mock_game_entity(friend: &MockFriend) -> EntityId {
    let code = friend.program.as_deref().unwrap_or("App");
    EntityId {
        high: (EntityId::GAME_ACCOUNT_KIND << 56) | u64::from(fourcc_bytes(code.as_bytes())),
        low: friend.account_id.saturating_mul(10).saturating_add(1),
    }
}

fn encode_presence_op(group: u32, field_id: u32, unique: u64, value: &[u8]) -> Vec<u8> {
    let mut key = Vec::new();
    encode_number(&mut key, 1, 0x424E);
    encode_number(&mut key, 2, u64::from(group));
    encode_number(&mut key, 3, u64::from(field_id));
    encode_number(&mut key, 4, unique);

    let mut field = Vec::new();
    encode_bytes(&mut field, 1, &key);
    encode_bytes(&mut field, 2, value);

    let mut op = Vec::new();
    encode_bytes(&mut op, 1, &field);
    encode_number(&mut op, 2, 0);
    op
}

fn encode_mock_presence_state(entity: EntityId, friends: &[MockFriend]) -> Option<Vec<u8>> {
    let mut state = Vec::new();
    encode_bytes(&mut state, 1, &entity.encode());

    match entity.kind() {
        EntityId::ACCOUNT_KIND => {
            let friend = friends.iter().find(|f| f.account_id == entity.low)?;
            if let Some(secs) = friend.last_online {
                let mut val = Vec::new();
                encode_number(&mut val, 3, secs.saturating_mul(1_000_000));
                encode_bytes(&mut state, 2, &encode_presence_op(1, 6, 0, &val));
            }
            if friend.state != BgsOnlineState::Offline {
                let game = mock_game_entity(friend);
                let mut game_val = Vec::new();
                encode_bytes(&mut game_val, 10, &game.encode());
                encode_bytes(&mut state, 2, &encode_presence_op(1, 3, 1, &game_val));

                if friend.state == BgsOnlineState::Away {
                    let mut val = Vec::new();
                    encode_number(&mut val, 2, 1);
                    encode_bytes(&mut state, 2, &encode_presence_op(1, 7, 0, &val));
                }
                if friend.state == BgsOnlineState::Busy {
                    let mut val = Vec::new();
                    encode_number(&mut val, 2, 1);
                    encode_bytes(&mut state, 2, &encode_presence_op(1, 11, 0, &val));
                }
            }
            Some(state)
        }
        EntityId::GAME_ACCOUNT_KIND => {
            let friend = friends
                .iter()
                .find(|f| f.state != BgsOnlineState::Offline && mock_game_entity(f) == entity)?;
            let code = friend.program.as_deref().unwrap_or("App");

            let mut online_val = Vec::new();
            encode_number(&mut online_val, 2, 1);
            encode_bytes(&mut state, 2, &encode_presence_op(2, 1, 0, &online_val));

            let mut prog_val = Vec::new();
            encode_bytes(&mut prog_val, 8, code.as_bytes());
            encode_bytes(&mut state, 2, &encode_presence_op(2, 3, 0, &prog_val));
            Some(state)
        }
        _ => None,
    }
}

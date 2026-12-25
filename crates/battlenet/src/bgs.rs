// SPDX-License-Identifier: GPL-3.0-or-later
//! On-demand async client for Battle.net's `v1.rpc.battle.net` login server.
//!
//! Connects only when explicitly invoked by opt-in Battle.net login services,
//! verifies a stored `ST` token, performs either a one-time [`GameToken`]
//! exchange or a single friends + presence snapshot read, and closes the
//! WebSocket immediately (0% idle CPU, zero background sockets, no chat or
//! Vivox functionality).

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use futures::{SinkExt as _, StreamExt as _};
use rustls::pki_types::ServerName;
use rustls_platform_verifier::ConfigVerifierExt as _;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use url::Url;

use crate::error::{Error, Result};
use crate::game_token::GameToken;
use crate::ribbit::Region;

mod friends;
#[cfg(any(test, feature = "fixtures"))]
pub mod mock;
mod presence;
mod wire;

pub use friends::{
    BgsFriend, BgsOnlineState, FriendsSnapshotResult, fetch_friends_snapshot,
    fetch_friends_snapshot_at,
};

use wire::{
    AUTHENTICATION, AUTHENTICATION_2, CHALLENGE, CONNECT, CONNECTION, ECHO, FORCE_DISCONNECT,
    GENERATE_AUTH_TOKEN, GENERATE_WEB_CREDENTIALS, Incoming, LOGON, LOGON_COMPLETE,
    TOKEN_NOT_FOUND, VERIFY_WEB_CREDENTIALS, bytes_in, decode_frame, echo_answer,
    encode_answer_frame, encode_bytes, encode_fixed32, encode_frame, encode_number, fourcc,
    number_in,
};

/// Default TCP port for Battle.net's WebSocket login server (`*.actual.battle.net`).
pub const BGS_PORT: u16 = 1119;

/// Required WebSocket subprotocol header for BGS RPC sessions.
pub const BGS_SUBPROTOCOL: &str = "v1.rpc.battle.net";

/// End-to-end timeout applied to dialing, TLS/WebSocket handshake, and RPC replies.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

/// Maximum accepted WebSocket frame/message size (1 MiB, well above any login reply).
const MAX_MESSAGE_BYTES: usize = 1 << 20;

/// Program code sent in `AUTHENTICATION::LOGON` for the desktop client session.
const CLIENT_PROGRAM: &str = "App";

/// Honest client version string sent in `AUTHENTICATION::LOGON`.
const CLIENT_VERSION: &str = concat!("irori ", env!("CARGO_PKG_VERSION"));

/// Result of verifying a stored `ST` web credential with BGS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Signed in to the Battle.net account with this numeric ID (when provided).
    SignedIn(Option<u64>),
    /// The login server refused the stored `ST` token; the user must sign in again.
    Refused,
    /// The login server requested completing a web challenge at this URL first.
    Checkpoint(String),
}

/// Outcome of an on-demand [`request_game_token`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameTokenResult {
    /// Authenticated and obtained a one-time [`GameToken`] for the requested game.
    Issued {
        account_id: Option<u64>,
        token: GameToken,
    },
    /// The stored `ST` token was refused; caller should clear it and prompt sign-in.
    Refused,
    /// The login server requested completing a web challenge at this URL first.
    Checkpoint(String),
}

/// Return the production BGS WebSocket URL for `region` (`wss://{region}.actual.battle.net:1119/`).
pub fn endpoint_url(region: Region) -> String {
    let host_region = crate::game_token::login_region_host(region);
    format!("wss://{host_region}.actual.battle.net:{BGS_PORT}/")
}

/// Return the production BGS WebSocket URL matching `st_token`'s regional
/// cluster prefix (`US-`/`EU-`/`KR-`), falling back to `region` when the token
/// carries no recognized prefix.
pub fn endpoint_url_for_token(region: Region, st_token: &GameToken) -> String {
    let host_region = st_token
        .region_host()
        .unwrap_or_else(|| crate::game_token::login_region_host(region));
    format!("wss://{host_region}.actual.battle.net:{BGS_PORT}/")
}

/// Connect on demand to Battle.net's regional BGS server, verify `st_token`,
/// request a one-time [`GameToken`] for `program` (e.g. `"WTCG"`, `"Fen"`, `"WoW"`),
/// and close the socket immediately.
pub async fn request_game_token(
    region: Region,
    st_token: &GameToken,
    program: &str,
) -> Result<GameTokenResult> {
    let url = endpoint_url_for_token(region, st_token);
    request_game_token_at(&url, st_token, program).await
}

/// Connect on demand to a custom `ws://` or `wss://` BGS endpoint, verify
/// `st_token`, request a one-time [`GameToken`] for `program`, and close the
/// socket immediately. Used by offline tests with a local mock server.
pub async fn request_game_token_at(
    ws_url: &str,
    st_token: &GameToken,
    program: &str,
) -> Result<GameTokenResult> {
    request_game_token_with_timeout(ws_url, st_token, program, DEFAULT_TIMEOUT).await
}

async fn request_game_token_with_timeout(
    ws_url: &str,
    st_token: &GameToken,
    program: &str,
    timeout: Duration,
) -> Result<GameTokenResult> {
    let mut session = BgsSession::connect(ws_url, timeout).await?;
    let outcome = match session.verify_web_credentials(st_token).await {
        Ok(Verdict::SignedIn(account_id)) => session
            .generate_game_token(program)
            .await
            .map(|token| GameTokenResult::Issued { account_id, token }),
        Ok(Verdict::Refused) => Ok(GameTokenResult::Refused),
        Ok(Verdict::Checkpoint(url)) => Ok(GameTokenResult::Checkpoint(url)),
        Err(err) => Err(err),
    };
    session.close().await;
    outcome
}

enum WsTransport {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for WsTransport {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for WsTransport {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(cx, buf),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(cx),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_shutdown(cx),
        }
    }
}

enum FrameRead {
    Message(Incoming, Vec<u8>),
    Continue,
    TimedOut,
}

pub(crate) struct BgsSession {
    socket: WebSocketStream<WsTransport>,
    next_token: u32,
    pending: VecDeque<(u32, u32, Vec<u8>)>,
    open: bool,
    timeout: Duration,
}

impl BgsSession {
    pub(crate) async fn connect(ws_url: &str, timeout: Duration) -> Result<Self> {
        let socket = open_websocket(ws_url, timeout).await?;
        let mut session = Self {
            socket,
            next_token: 0,
            pending: VecDeque::new(),
            open: true,
            timeout,
        };

        let mut connect_body = Vec::new();
        encode_number(&mut connect_body, 3, 1);
        session.call(CONNECTION, CONNECT, &connect_body).await?;

        let mut logon = Vec::new();
        encode_bytes(&mut logon, 1, CLIENT_PROGRAM.as_bytes());
        encode_bytes(&mut logon, 2, b"Wn64");
        encode_bytes(&mut logon, 3, b"enUS");
        encode_bytes(&mut logon, 5, CLIENT_VERSION.as_bytes());
        encode_number(&mut logon, 6, 1);
        encode_number(&mut logon, 7, 0);
        encode_number(&mut logon, 10, 1);
        encode_bytes(&mut logon, 14, CLIENT_VERSION.as_bytes());
        session.call(AUTHENTICATION, LOGON, &logon).await?;
        session.wait_for(&[CHALLENGE]).await?;
        Ok(session)
    }

    pub(crate) async fn verify_web_credentials(&mut self, st_token: &GameToken) -> Result<Verdict> {
        let mut verify = Vec::new();
        encode_bytes(&mut verify, 1, st_token.secret().as_bytes());
        self.call(AUTHENTICATION, VERIFY_WEB_CREDENTIALS, &verify)
            .await?;

        let (call, body) = self.wait_for(&[LOGON_COMPLETE, CHALLENGE]).await?;
        if call == CHALLENGE {
            let page = bytes_in(&body, 3).and_then(|url| std::str::from_utf8(url).ok());
            return Ok(match page {
                Some(url) if is_valid_checkpoint_url(url) => Verdict::Checkpoint(url.to_owned()),
                _ => Verdict::Refused,
            });
        }

        match number_in(&body, 1) {
            None | Some(0) => {}
            Some(TOKEN_NOT_FOUND) => return Ok(Verdict::Refused),
            Some(code) => {
                return Err(Error::login_server_refused(
                    code,
                    format!("sign-in refused with code {code}"),
                ));
            }
        }
        let account_id = bytes_in(&body, 2).and_then(|entity| number_in(entity, 2));
        Ok(Verdict::SignedIn(account_id))
    }

    async fn generate_game_token(&mut self, program: &str) -> Result<GameToken> {
        let code = fourcc(program)?;
        let mut v1_req = Vec::new();
        encode_fixed32(&mut v1_req, 1, code);
        match self
            .call(AUTHENTICATION, GENERATE_WEB_CREDENTIALS, &v1_req)
            .await
        {
            Ok(answer) => return parse_token_from_answer(&answer, program),
            Err(err) if !err.is_bgs_refusal() || !self.open => return Err(err),
            Err(_) => {}
        }

        let mut v2_req = Vec::new();
        encode_number(&mut v2_req, 1, u64::from(code));
        let answer = self
            .call(AUTHENTICATION_2, GENERATE_AUTH_TOKEN, &v2_req)
            .await
            .map_err(|err| match err {
                Error::LoginServer { message, status } => Error::LoginServer {
                    message: format!("{message}, by the newer service too"),
                    status,
                },
                other => other,
            })?;
        parse_token_from_answer(&answer, program)
    }

    pub(crate) async fn call(&mut self, service: u32, method: u32, body: &[u8]) -> Result<Vec<u8>> {
        let token = self.send(service, method, body).await?;
        let (_, reply_body) = self
            .receive(|incoming| match incoming {
                Incoming::Answer {
                    token: reply_token,
                    status,
                } if *reply_token == u64::from(token) => Some(*status),
                _ => None,
            })
            .await?;
        Ok(reply_body)
    }

    pub(crate) async fn try_next_server_call(
        &mut self,
        wait: Duration,
    ) -> Result<Option<(u32, u32, Vec<u8>)>> {
        if let Some(call) = self.pending.pop_front() {
            return Ok(Some(call));
        }
        let deadline = Instant::now() + wait;
        loop {
            let Some(remaining) = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
            else {
                return Ok(None);
            };
            match self.read_frame(remaining).await? {
                FrameRead::Continue => {}
                FrameRead::TimedOut => return Ok(None),
                FrameRead::Message(Incoming::Call { service, method }, body) => {
                    return Ok(Some((service, method, body)));
                }
                FrameRead::Message(Incoming::Answer { .. }, _) => {}
            }
        }
    }

    async fn wait_for(&mut self, wanted: &[Incoming]) -> Result<(Incoming, Vec<u8>)> {
        if let Some(pos) = self.pending.iter().position(|(service, method, _)| {
            wanted.contains(&Incoming::Call {
                service: *service,
                method: *method,
            })
        }) && let Some((service, method, body)) = self.pending.remove(pos)
        {
            return Ok((Incoming::Call { service, method }, body));
        }
        self.receive(|incoming| wanted.contains(incoming).then_some(0))
            .await
    }

    async fn send(&mut self, service: u32, method: u32, body: &[u8]) -> Result<u32> {
        if !self.open {
            return Err(Error::login_server("the BGS connection is closed"));
        }
        let token = self.next_token;
        self.next_token = self.next_token.wrapping_add(1);
        let frame = encode_frame(service, method, token, body)?;
        self.write_binary(frame).await?;
        Ok(token)
    }

    async fn write_binary(&mut self, data: Vec<u8>) -> Result<()> {
        match tokio::time::timeout(self.timeout, self.socket.send(Message::Binary(data.into())))
            .await
        {
            Ok(Ok(())) => Ok(()),
            Ok(Err(err)) => Err(self.drop_with(err.to_string())),
            Err(_) => Err(self.drop_with("timed out writing to the login server")),
        }
    }

    async fn receive(
        &mut self,
        wanted: impl Fn(&Incoming) -> Option<u64>,
    ) -> Result<(Incoming, Vec<u8>)> {
        let deadline = Instant::now() + self.timeout;
        loop {
            let Some(remaining) = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
            else {
                return Err(self.drop_with("timed out waiting for the login server"));
            };
            let (incoming, body) = match self.read_frame(remaining).await? {
                FrameRead::Continue => continue,
                FrameRead::TimedOut => {
                    return Err(self.drop_with("timed out waiting for the login server"));
                }
                FrameRead::Message(incoming, body) => (incoming, body),
            };
            match wanted(&incoming) {
                Some(0) => return Ok((incoming, body)),
                Some(code) => {
                    return Err(Error::login_server_refused(
                        code,
                        format!("refused with code {code}"),
                    ));
                }
                None => {}
            }
            if let Incoming::Call { service, method } = incoming {
                self.pending.push_back((service, method, body));
            }
        }
    }

    async fn read_frame(&mut self, remaining: Duration) -> Result<FrameRead> {
        if !self.open {
            return Err(Error::login_server("the BGS connection is closed"));
        }
        let Ok(next_msg) = tokio::time::timeout(remaining, self.socket.next()).await else {
            return Ok(FrameRead::TimedOut);
        };
        let data = match next_msg {
            Some(Ok(Message::Binary(data))) if data.len() <= MAX_MESSAGE_BYTES => data,
            Some(Ok(Message::Binary(_))) => {
                return Err(self.drop_with("login server frame exceeded maximum size"));
            }
            Some(Ok(Message::Close(_))) | None => {
                return Err(self.drop_with("the login server closed the connection"));
            }
            Some(Ok(_)) => return Ok(FrameRead::Continue),
            Some(Err(err)) => return Err(self.drop_with(err.to_string())),
        };
        let Some((incoming, token, body)) = decode_frame(&data) else {
            return Err(self.drop_with("unreadable BGS RPC frame"));
        };
        match incoming {
            Incoming::Call {
                service: CONNECTION,
                method: FORCE_DISCONNECT,
            } => {
                let code = number_in(body, 1).unwrap_or(0);
                Err(self.drop_with(format!("disconnected with code {code}")))
            }
            Incoming::Call {
                service: CONNECTION,
                method: ECHO,
            } => {
                let reply = encode_answer_frame(token, 0, &echo_answer(body))?;
                self.write_binary(reply).await?;
                Ok(FrameRead::Continue)
            }
            other => Ok(FrameRead::Message(other, body.to_vec())),
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    fn drop_with(&mut self, message: impl Into<String>) -> Error {
        self.open = false;
        Error::login_server(message)
    }

    pub(crate) async fn close(mut self) {
        self.open = false;
        if let Err(err) =
            tokio::time::timeout(Duration::from_secs(1), self.socket.close(None)).await
        {
            tracing::debug!("BGS WebSocket close timed out: {err}");
        }
    }
}

fn is_valid_checkpoint_url(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    let is_bnet = host == "battle.net"
        || host
            .strip_suffix(".battle.net")
            .is_some_and(|prefix| !prefix.is_empty());
    is_bnet && parsed.path().contains("/login/challenge/")
}

fn parse_token_from_answer(answer: &[u8], program: &str) -> Result<GameToken> {
    let raw = bytes_in(answer, 1).unwrap_or_default();
    std::str::from_utf8(raw)
        .ok()
        .and_then(GameToken::parse)
        .ok_or_else(|| {
            let form = if raw.iter().all(u8::is_ascii_graphic) {
                "characters"
            } else {
                "bytes that are not text"
            };
            Error::login_server(format!(
                "no usable login token for {program} in answer: {} {form}",
                raw.len()
            ))
        })
}

async fn open_websocket(ws_url: &str, timeout: Duration) -> Result<WebSocketStream<WsTransport>> {
    let parsed =
        Url::parse(ws_url).map_err(|err| Error::login_server(format!("invalid BGS URL: {err}")))?;
    let use_tls = match parsed.scheme() {
        "wss" => true,
        "ws" => false,
        scheme => {
            return Err(Error::login_server(format!(
                "unsupported BGS URL scheme `{scheme}`"
            )));
        }
    };
    let host = parsed
        .host_str()
        .ok_or_else(|| Error::login_server("BGS URL is missing a host"))?;
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| Error::login_server("BGS URL is missing a port"))?;

    let deadline = Instant::now() + timeout;
    let remaining = || -> Result<Duration> {
        deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| Error::login_server("timed out connecting to the login server"))
    };

    let addresses: Vec<SocketAddr> =
        tokio::time::timeout(remaining()?, tokio::net::lookup_host((host, port)))
            .await
            .map_err(|_| Error::login_server("timed out resolving the login server"))?
            .map_err(|err| Error::login_server(format!("DNS lookup failed: {err}")))?
            .collect();
    if addresses.is_empty() {
        return Err(Error::login_server("login server resolved to no addresses"));
    }

    let tcp = dial_ipv4_first(&addresses, deadline).await?;
    if let Err(err) = tcp.set_nodelay(true) {
        tracing::debug!("failed to set TCP_NODELAY on BGS socket: {err}");
    }

    let transport = if use_tls {
        let tls_cfg = Arc::new(
            rustls::ClientConfig::with_platform_verifier()
                .map_err(|err| Error::login_server(format!("TLS setup failed: {err}")))?,
        );
        let server_name = ServerName::try_from(host.to_owned())
            .map_err(|_| Error::login_server("invalid TLS server name for BGS host"))?;
        let tls = tokio::time::timeout(
            remaining()?,
            TlsConnector::from(tls_cfg).connect(server_name, tcp),
        )
        .await
        .map_err(|_| Error::login_server("TLS handshake timed out"))?
        .map_err(|err| Error::login_server(format!("TLS handshake failed: {err}")))?;
        WsTransport::Tls(Box::new(tls))
    } else {
        WsTransport::Plain(tcp)
    };

    let mut request = ws_url
        .into_client_request()
        .map_err(|err| Error::login_server(err.to_string()))?;
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static(BGS_SUBPROTOCOL),
    );
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));

    let (ws, _) = tokio::time::timeout(
        remaining()?,
        tokio_tungstenite::client_async_with_config(request, transport, Some(config)),
    )
    .await
    .map_err(|_| Error::login_server("WebSocket handshake timed out"))?
    .map_err(|err| Error::login_server(format!("WebSocket handshake failed: {err}")))?;
    Ok(ws)
}

/// Connect to the first responsive address, trying IPv4 ahead of IPv6 so
/// unreachable synthesized NAT64 addresses do not stall the whole timeout.
async fn dial_ipv4_first(addresses: &[SocketAddr], deadline: Instant) -> Result<TcpStream> {
    let ordered = addresses
        .iter()
        .filter(|addr| addr.is_ipv4())
        .chain(addresses.iter().filter(|addr| !addr.is_ipv4()));
    let mut last_err: Option<String> = None;
    for addr in ordered {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if left.is_zero() {
            break;
        }
        match tokio::time::timeout(left, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(err)) => last_err = Some(err.to_string()),
            Err(_) => last_err = Some("connection timed out".to_owned()),
        }
    }
    Err(Error::login_server(last_err.unwrap_or_else(|| {
        "no reachable login server address".to_owned()
    })))
}

#[cfg(test)]
#[path = "bgs/tests.rs"]
mod tests;

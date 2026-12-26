//! Multiplexed bidirectional JSON-RPC 2.0 stdio transport with disjoint
//! host/worker IDs (`"h:<n>"` vs `"w:<n>"`), dedicated reader/writer tasks,
//! bounded writer backpressure (`cap = 64`), 8 MiB frame caps, and reverse-RPC
//! concurrency/per-invocation rate limiting.

mod limiter;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::{Notify, OwnedSemaphorePermit, mpsc, oneshot};

pub use self::limiter::{
    InvocationBudgetGuard, MAX_CONCURRENT_REVERSE_RPCS, MAX_REVERSE_RPCS_PER_INVOCATION,
    ReverseRpcLimitError, ReverseRpcLimiter,
};
use crate::content_length_rpc::{
    EXT_HOST_MAX_FRAME_BYTES, RpcError, RpcMessage, RpcRequest, RpcResponse, RpcRole,
    parse_rpc_message, read_frame, rpc_id_key, write_frame,
};

/// Bounded outgoing frame queue capacity between callers and the writer task.
pub const DEFAULT_WRITER_CHANNEL_CAP: usize = 64;

/// JSON-RPC invalid request error code.
pub const ERR_INVALID_REQUEST: i64 = -32600;
/// JSON-RPC frame size limit exceeded error code.
pub const ERR_FRAME_TOO_LARGE: i64 = -32001;
/// JSON-RPC reverse-RPC concurrency or per-invocation budget exceeded.
pub const ERR_REVERSE_RPC_LIMIT: i64 = -32029;

/// Configuration for [`RpcEndpoint::spawn`].
#[derive(Debug, Clone)]
pub struct RpcTransportConfig {
    pub role: RpcRole,
    pub max_frame_bytes: usize,
    pub writer_channel_cap: usize,
    pub max_concurrent_incoming: usize,
    pub max_incoming_per_invocation: usize,
    pub enforce_incoming_limits: bool,
    pub incoming_channel_cap: usize,
}

impl RpcTransportConfig {
    /// Default host-side configuration (`"h:<n>"` outgoing, enforces 8
    /// concurrent / 64 per-invocation limits on incoming `"w:<n>"` requests).
    pub fn host() -> Self {
        Self {
            role: RpcRole::Host,
            max_frame_bytes: EXT_HOST_MAX_FRAME_BYTES,
            writer_channel_cap: DEFAULT_WRITER_CHANNEL_CAP,
            max_concurrent_incoming: MAX_CONCURRENT_REVERSE_RPCS,
            max_incoming_per_invocation: MAX_REVERSE_RPCS_PER_INVOCATION,
            enforce_incoming_limits: true,
            incoming_channel_cap: DEFAULT_WRITER_CHANNEL_CAP,
        }
    }

    /// Default worker-side configuration (`"w:<n>"` outgoing, accepts host
    /// requests without reverse-RPC throttling on incoming calls).
    pub fn worker() -> Self {
        Self {
            role: RpcRole::Worker,
            max_frame_bytes: EXT_HOST_MAX_FRAME_BYTES,
            writer_channel_cap: DEFAULT_WRITER_CHANNEL_CAP,
            max_concurrent_incoming: DEFAULT_WRITER_CHANNEL_CAP,
            max_incoming_per_invocation: usize::MAX,
            enforce_incoming_limits: false,
            incoming_channel_cap: DEFAULT_WRITER_CHANNEL_CAP,
        }
    }
}

/// Errors returned by [`RpcClient::call`] and [`RpcClient::notify`].
#[derive(Debug)]
pub enum RpcCallError {
    /// Peer returned a JSON-RPC error object; the transport remains healthy.
    Remote(RpcError),
    /// Outgoing request exceeded `max_frame_bytes` before hitting the wire.
    FrameTooLarge { bytes: usize, max_bytes: usize },
    /// Reverse-RPC rate or concurrency limit tripped.
    LimitExceeded(ReverseRpcLimitError),
    /// Outgoing request timed out waiting for a response.
    Timeout,
    /// Underlying pipe/transport failed or reached EOF.
    Transport(anyhow::Error),
}

impl RpcCallError {
    pub fn is_transport(&self) -> bool {
        matches!(self, Self::Timeout | Self::Transport(_))
    }

    pub fn into_anyhow(self) -> anyhow::Error {
        match self {
            Self::Remote(err) => anyhow!("RPC error ({}): {}", err.code, err.message),
            Self::FrameTooLarge { bytes, max_bytes } => {
                anyhow!("RPC frame ({bytes} bytes) exceeded maximum {max_bytes} byte limit")
            }
            Self::LimitExceeded(err) => anyhow!("{err}"),
            Self::Timeout => anyhow!("RPC request timed out"),
            Self::Transport(err) => err,
        }
    }
}

impl std::fmt::Display for RpcCallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Remote(err) => write!(f, "RPC error ({}): {}", err.code, err.message),
            Self::FrameTooLarge { bytes, max_bytes } => {
                write!(
                    f,
                    "RPC frame ({bytes} bytes) exceeded maximum {max_bytes} byte limit"
                )
            }
            Self::LimitExceeded(err) => write!(f, "{err}"),
            Self::Timeout => write!(f, "RPC request timed out"),
            Self::Transport(err) => write!(f, "{err:#}"),
        }
    }
}

impl std::error::Error for RpcCallError {}

type PendingMap = HashMap<String, oneshot::Sender<std::result::Result<RpcResponse, String>>>;

struct RpcCore {
    role: RpcRole,
    max_frame_bytes: usize,
    next_seq: AtomicU64,
    closed: AtomicBool,
    close_reason: Mutex<Option<String>>,
    closed_notify: Notify,
    pending: Mutex<PendingMap>,
    incoming_limiter: ReverseRpcLimiter,
}

impl RpcCore {
    fn mark_closed(&self, reason: impl Into<String>) {
        let reason = reason.into();
        if !self.closed.swap(true, Ordering::AcqRel) {
            let mut slot = lock_unpoisoned(&self.close_reason);
            *slot = Some(reason.clone());
        }
        let waiters: Vec<_> = {
            let mut map = lock_unpoisoned(&self.pending);
            map.drain().map(|(_, tx)| tx).collect()
        };
        for tx in waiters {
            if tx.send(Err(reason.clone())).is_err() {
                tracing::trace!("RPC waiter dropped before transport close notification");
            }
        }
        self.closed_notify.notify_waiters();
    }

    fn close_reason_or(&self, fallback: &str) -> String {
        lock_unpoisoned(&self.close_reason)
            .clone()
            .unwrap_or_else(|| fallback.to_owned())
    }
}

enum WriterMsg {
    Frame(Vec<u8>),
    Flush(oneshot::Sender<()>),
}

/// Handle to send outgoing JSON-RPC requests and notifications over a
/// multiplexed bidirectional transport.
///
/// Dropping all clones of [`RpcClient`] (and any pending [`RpcResponder`]s)
/// flushes remaining queued frames and closes the underlying write stream so
/// the peer observes clean EOF.
#[derive(Clone)]
pub struct RpcClient {
    core: Arc<RpcCore>,
    writer_tx: mpsc::Sender<WriterMsg>,
}

impl RpcClient {
    /// Allocate the next disjoint request ID (`"h:<n>"` or `"w:<n>"`).
    pub fn next_request_id(&self) -> String {
        let seq = self.core.next_seq.fetch_add(1, Ordering::Relaxed);
        self.core.role.format_id(seq)
    }

    /// Access the incoming reverse-RPC limiter associated with this endpoint.
    pub fn incoming_limiter(&self) -> &ReverseRpcLimiter {
        &self.core.incoming_limiter
    }

    /// Begin a scoped incoming reverse-RPC budget for a host invocation.
    pub fn begin_invocation(&self, invocation_id: impl Into<String>) -> InvocationBudgetGuard {
        self.core.incoming_limiter.begin_invocation(invocation_id)
    }

    /// Send a request and await the matching response up to `timeout`.
    /// Dropping the returned future cleans up the pending waiter automatically.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> std::result::Result<Value, RpcCallError> {
        let id_str = self.next_request_id();
        let req = RpcRequest::new_with_id(Value::String(id_str.clone()), method, params);
        let msg = RpcMessage::Request(req);
        let bytes = serde_json::to_vec(&msg)
            .context("serializing JSON-RPC request")
            .map_err(RpcCallError::Transport)?;
        if bytes.len() > self.core.max_frame_bytes {
            return Err(RpcCallError::FrameTooLarge {
                bytes: bytes.len(),
                max_bytes: self.core.max_frame_bytes,
            });
        }
        if self.is_closed() {
            return Err(RpcCallError::Transport(anyhow!(
                "{}",
                self.core.close_reason_or("RPC transport closed")
            )));
        }

        let key = format!("s:{id_str}");
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = lock_unpoisoned(&self.core.pending);
            if self.is_closed() {
                return Err(RpcCallError::Transport(anyhow!(
                    "{}",
                    self.core.close_reason_or("RPC transport closed")
                )));
            }
            pending.insert(key.clone(), tx);
        }
        let mut guard = PendingCleanupGuard {
            core: self.core.clone(),
            key: Some(key),
        };

        let res = tokio::time::timeout(timeout, async {
            self.writer_tx
                .send(WriterMsg::Frame(bytes))
                .await
                .map_err(|_| RpcCallError::Transport(anyhow!("RPC writer task closed")))?;
            let resp = rx
                .await
                .map_err(|_| {
                    RpcCallError::Transport(anyhow!(
                        "{}",
                        self.core.close_reason_or("RPC response channel closed")
                    ))
                })?
                .map_err(|reason| RpcCallError::Transport(anyhow!("{reason}")))?;
            if let Some(err) = resp.error {
                return Err(RpcCallError::Remote(err));
            }
            Ok(resp.result.unwrap_or(Value::Null))
        })
        .await;

        match res {
            Ok(inner) => {
                guard.disarm();
                inner
            }
            Err(_) => Err(RpcCallError::Timeout),
        }
    }

    /// Send a JSON-RPC notification (no `id`, no response expected).
    pub async fn notify(
        &self,
        method: &str,
        params: Value,
    ) -> std::result::Result<(), RpcCallError> {
        let req = RpcRequest::notification(method, params);
        let msg = RpcMessage::Request(req);
        let bytes = serde_json::to_vec(&msg)
            .context("serializing JSON-RPC notification")
            .map_err(RpcCallError::Transport)?;
        if bytes.len() > self.core.max_frame_bytes {
            return Err(RpcCallError::FrameTooLarge {
                bytes: bytes.len(),
                max_bytes: self.core.max_frame_bytes,
            });
        }
        self.writer_tx
            .send(WriterMsg::Frame(bytes))
            .await
            .map_err(|_| RpcCallError::Transport(anyhow!("RPC writer task closed")))
    }

    /// Enqueue a raw frame through the bounded writer channel without waiting
    /// (returns `Err` when full or closed). Useful for backpressure checks.
    pub fn try_send_notification(
        &self,
        method: &str,
        params: Value,
    ) -> std::result::Result<(), mpsc::error::TrySendError<Vec<u8>>> {
        let req = RpcRequest::notification(method, params);
        let bytes = serde_json::to_vec(&RpcMessage::Request(req)).unwrap_or_default();
        self.writer_tx
            .try_send(WriterMsg::Frame(bytes))
            .map_err(|err| match err {
                mpsc::error::TrySendError::Full(WriterMsg::Frame(b)) => {
                    mpsc::error::TrySendError::Full(b)
                }
                mpsc::error::TrySendError::Full(WriterMsg::Flush(_)) => {
                    mpsc::error::TrySendError::Full(Vec::new())
                }
                mpsc::error::TrySendError::Closed(WriterMsg::Frame(b)) => {
                    mpsc::error::TrySendError::Closed(b)
                }
                mpsc::error::TrySendError::Closed(WriterMsg::Flush(_)) => {
                    mpsc::error::TrySendError::Closed(Vec::new())
                }
            })
    }

    /// Wait until all previously queued outgoing frames have been written and
    /// flushed by the dedicated writer task.
    pub async fn flush(&self) {
        let (tx, rx) = oneshot::channel();
        if self.writer_tx.send(WriterMsg::Flush(tx)).await.is_ok() && rx.await.is_err() {
            tracing::trace!("RPC writer exited before flush acknowledgement");
        }
    }

    pub fn is_closed(&self) -> bool {
        self.core.closed.load(Ordering::Acquire)
    }

    /// Resolves immediately once the underlying transport closes (EOF or error).
    pub async fn closed(&self) {
        if self.is_closed() {
            return;
        }
        let notified = self.core.closed_notify.notified();
        if self.is_closed() {
            return;
        }
        notified.await;
    }

    pub fn close(&self) {
        self.core.mark_closed("RPC transport closed locally");
    }
}

struct PendingCleanupGuard {
    core: Arc<RpcCore>,
    key: Option<String>,
}

impl PendingCleanupGuard {
    fn disarm(&mut self) {
        self.key = None;
    }
}

impl Drop for PendingCleanupGuard {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            let mut map = lock_unpoisoned(&self.core.pending);
            map.remove(&key);
        }
    }
}

/// Incoming peer JSON-RPC request paired with a single-use [`RpcResponder`].
pub struct IncomingRequest {
    pub request: RpcRequest,
    pub responder: RpcResponder,
}

/// Sends the JSON-RPC response for an [`IncomingRequest`] and releases the
/// reverse-RPC concurrency permit on reply or drop.
pub struct RpcResponder {
    id: Option<Value>,
    writer_tx: mpsc::Sender<WriterMsg>,
    max_frame_bytes: usize,
    replied: bool,
    _permit: Option<OwnedSemaphorePermit>,
}

impl RpcResponder {
    pub fn is_notification(&self) -> bool {
        self.id.is_none()
    }

    pub async fn ok(self, result: Value) -> Result<()> {
        let Some(id) = self.id.clone() else {
            return Ok(());
        };
        self.respond(RpcResponse::ok(id, result)).await
    }

    pub async fn err(self, code: i64, message: impl Into<String>) -> Result<()> {
        let Some(id) = self.id.clone() else {
            return Ok(());
        };
        self.respond(RpcResponse::err(id, code, message)).await
    }

    pub async fn respond(mut self, response: RpcResponse) -> Result<()> {
        if self.replied || self.id.is_none() {
            return Ok(());
        }
        self.replied = true;
        let payload = serde_json::to_vec(&RpcMessage::Response(response.clone()))
            .context("encode RPC response")?;
        let final_bytes = if payload.len() > self.max_frame_bytes {
            let err_resp = RpcResponse::err(
                response.id,
                ERR_FRAME_TOO_LARGE,
                format!(
                    "response ({} bytes) exceeded maximum {} byte frame limit",
                    payload.len(),
                    self.max_frame_bytes
                ),
            );
            serde_json::to_vec(&RpcMessage::Response(err_resp))
                .context("encode oversized-frame RPC error")?
        } else {
            payload
        };
        self.writer_tx
            .send(WriterMsg::Frame(final_bytes))
            .await
            .map_err(|_| anyhow!("RPC writer task closed before response was sent"))
    }
}

/// Multiplexed bidirectional JSON-RPC 2.0 endpoint over `AsyncRead` + `AsyncWrite`.
pub struct RpcEndpoint;

impl RpcEndpoint {
    /// Spawn dedicated reader and writer tasks over `(reader, writer)`.
    /// Returns the cloneable [`RpcClient`] and the receiver of incoming peer
    /// requests (which yields `None` immediately on peer EOF).
    pub fn spawn<R, W>(
        reader: R,
        writer: W,
        config: RpcTransportConfig,
    ) -> (RpcClient, mpsc::Receiver<IncomingRequest>)
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let writer_cap = config.writer_channel_cap.max(1);
        let incoming_cap = config.incoming_channel_cap.max(1);
        let (writer_tx, mut writer_rx) = mpsc::channel::<WriterMsg>(writer_cap);
        let (incoming_tx, incoming_rx) = mpsc::channel::<IncomingRequest>(incoming_cap);

        let core = Arc::new(RpcCore {
            role: config.role,
            max_frame_bytes: config.max_frame_bytes,
            next_seq: AtomicU64::new(1),
            closed: AtomicBool::new(false),
            close_reason: Mutex::new(None),
            closed_notify: Notify::new(),
            pending: Mutex::new(HashMap::new()),
            incoming_limiter: ReverseRpcLimiter::new(
                config.max_concurrent_incoming,
                config.max_incoming_per_invocation,
            ),
        });

        let writer_core = core.clone();
        tokio::spawn(async move {
            let mut writer = writer;
            while let Some(msg) = writer_rx.recv().await {
                match msg {
                    WriterMsg::Frame(frame) => {
                        if let Err(err) = write_frame(&mut writer, &frame).await {
                            writer_core.mark_closed(format!("RPC write failed: {err:#}"));
                            break;
                        }
                    }
                    WriterMsg::Flush(done) => {
                        if done.send(()).is_err() {
                            tracing::trace!("RPC flush caller dropped before ack");
                        }
                    }
                }
            }
        });

        let reader_core = core.clone();
        let weak_writer = writer_tx.downgrade();
        let enforce_limits = config.enforce_incoming_limits;
        tokio::spawn(async move {
            run_reader_loop(
                reader,
                reader_core,
                weak_writer,
                incoming_tx,
                enforce_limits,
            )
            .await;
        });

        (RpcClient { core, writer_tx }, incoming_rx)
    }
}

async fn run_reader_loop<R>(
    reader: R,
    core: Arc<RpcCore>,
    weak_writer: mpsc::WeakSender<WriterMsg>,
    incoming_tx: mpsc::Sender<IncomingRequest>,
    enforce_limits: bool,
) where
    R: AsyncRead + Unpin,
{
    let mut buf_reader = BufReader::new(reader);
    loop {
        let frame = match read_frame(&mut buf_reader, core.max_frame_bytes).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                core.mark_closed("RPC peer closed stream (EOF)");
                break;
            }
            Err(err) => {
                core.mark_closed(format!("RPC read failed: {err:#}"));
                break;
            }
        };

        let msg = match parse_rpc_message(&frame) {
            Ok(m) => m,
            Err(err) => {
                core.mark_closed(format!("malformed RPC frame: {err:#}"));
                break;
            }
        };

        match msg {
            RpcMessage::Response(resp) => dispatch_response(&core, resp),
            RpcMessage::Request(req) => {
                let Some(writer_tx) = weak_writer.upgrade() else {
                    core.mark_closed("RPC client dropped");
                    break;
                };
                if !dispatch_request(&core, &writer_tx, &incoming_tx, enforce_limits, req) {
                    break;
                }
            }
        }
    }
}

fn dispatch_response(core: &RpcCore, resp: RpcResponse) {
    let Some(key) = rpc_id_key(&resp.id) else {
        tracing::warn!(
            "ignoring JSON-RPC response with unsupported id: {}",
            resp.id
        );
        return;
    };
    let waiter = {
        let mut pending = lock_unpoisoned(&core.pending);
        pending.remove(&key)
    };
    if let Some(tx) = waiter {
        if tx.send(Ok(resp)).is_err() {
            tracing::trace!("RPC caller dropped before response arrived");
        }
    } else {
        tracing::debug!("ignoring unmatched JSON-RPC response id {}", resp.id);
    }
}

fn dispatch_request(
    core: &RpcCore,
    writer_tx: &mpsc::Sender<WriterMsg>,
    incoming_tx: &mpsc::Sender<IncomingRequest>,
    enforce_limits: bool,
    req: RpcRequest,
) -> bool {
    if let Some(ref id) = req.id
        && let Err(err) = core.role.validate_incoming_request_id(id)
    {
        return try_send_error_response(
            core,
            writer_tx,
            id.clone(),
            ERR_INVALID_REQUEST,
            format!("{err:#}"),
        );
    }

    let permit = if enforce_limits && req.id.is_some() {
        let inv_id = req.params.get("_invocation_id").and_then(Value::as_str);
        match core.incoming_limiter.try_acquire(inv_id) {
            Ok(p) => Some(p),
            Err(err) => {
                let id = req.id.unwrap_or(Value::Null);
                return try_send_error_response(
                    core,
                    writer_tx,
                    id,
                    ERR_REVERSE_RPC_LIMIT,
                    err.to_string(),
                );
            }
        }
    } else {
        None
    };

    let responder = RpcResponder {
        id: req.id.clone(),
        writer_tx: writer_tx.clone(),
        max_frame_bytes: core.max_frame_bytes,
        replied: false,
        _permit: permit,
    };
    let incoming = IncomingRequest {
        request: req,
        responder,
    };
    match incoming_tx.try_send(incoming) {
        Ok(()) => true,
        Err(mpsc::error::TrySendError::Full(dropped)) => {
            if let Some(id) = dropped.request.id {
                try_send_error_response(
                    core,
                    writer_tx,
                    id,
                    ERR_REVERSE_RPC_LIMIT,
                    "incoming RPC queue saturated".to_owned(),
                )
            } else {
                true
            }
        }
        Err(mpsc::error::TrySendError::Closed(_)) => {
            core.mark_closed("RPC incoming request consumer dropped");
            false
        }
    }
}

fn try_send_error_response(
    core: &RpcCore,
    writer_tx: &mpsc::Sender<WriterMsg>,
    id: Value,
    code: i64,
    message: String,
) -> bool {
    let resp = RpcResponse::err(id, code, message);
    let Ok(bytes) = serde_json::to_vec(&RpcMessage::Response(resp)) else {
        return false;
    };
    match writer_tx.try_send(WriterMsg::Frame(bytes)) {
        Ok(()) => true,
        Err(mpsc::error::TrySendError::Full(_)) => {
            core.mark_closed("RPC writer channel saturated while rejecting request");
            false
        }
        Err(mpsc::error::TrySendError::Closed(_)) => {
            core.mark_closed("RPC writer channel closed");
            false
        }
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[cfg(test)]
#[path = "multiplex_tests.rs"]
mod tests;

//! Multiplexed bidirectional JSON-RPC 2.0 stdio transport (`"h:<n>"` vs `"w:<n>"`),
//! bounded writer backpressure, 8 MiB frame caps, and reverse-RPC limiting.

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

pub const DEFAULT_WRITER_CHANNEL_CAP: usize = 64;
pub const ERR_INVALID_REQUEST: i64 = -32600;
pub const ERR_FRAME_TOO_LARGE: i64 = -32001;
pub const ERR_REVERSE_RPC_LIMIT: i64 = -32029;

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

#[derive(Debug)]
pub enum RpcCallError {
    Remote(RpcError),
    FrameTooLarge { bytes: usize, max_bytes: usize },
    LimitExceeded(ReverseRpcLimitError),
    Timeout,
    Transport(anyhow::Error),
}

impl RpcCallError {
    pub fn is_transport(&self) -> bool {
        matches!(self, Self::Timeout | Self::Transport(_))
    }
    pub fn into_anyhow(self) -> anyhow::Error {
        match self {
            Self::Transport(err) => err,
            other => anyhow!("{other}"),
        }
    }
}

impl std::fmt::Display for RpcCallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Remote(e) => write!(f, "RPC error ({}): {}", e.code, e.message),
            Self::FrameTooLarge { bytes, max_bytes } => {
                write!(
                    f,
                    "RPC frame ({bytes} bytes) exceeded maximum {max_bytes} byte limit"
                )
            }
            Self::LimitExceeded(e) => write!(f, "{e}"),
            Self::Timeout => f.write_str("RPC request timed out"),
            Self::Transport(e) => write!(f, "{e:#}"),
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
            *lock_unpoisoned(&self.close_reason) = Some(reason.clone());
        }
        let waiters: Vec<_> = lock_unpoisoned(&self.pending)
            .drain()
            .map(|(_, tx)| tx)
            .collect();
        for tx in waiters {
            if tx.send(Err(reason.clone())).is_err() {
                tracing::trace!("RPC waiter dropped before close notification");
            }
        }
        self.closed_notify.notify_waiters();
    }

    fn close_reason_or(&self, fallback: &str) -> String {
        lock_unpoisoned(&self.close_reason)
            .clone()
            .unwrap_or_else(|| fallback.to_owned())
    }

    fn encode_bounded(&self, msg: &RpcMessage) -> std::result::Result<Vec<u8>, RpcCallError> {
        let bytes = serde_json::to_vec(msg)
            .context("serializing JSON-RPC message")
            .map_err(RpcCallError::Transport)?;
        if bytes.len() > self.max_frame_bytes {
            return Err(RpcCallError::FrameTooLarge {
                bytes: bytes.len(),
                max_bytes: self.max_frame_bytes,
            });
        }
        Ok(bytes)
    }
}

enum WriterMsg {
    Frame(Vec<u8>),
    Flush(oneshot::Sender<()>),
}

#[derive(Clone)]
pub struct RpcClient {
    core: Arc<RpcCore>,
    writer_tx: mpsc::Sender<WriterMsg>,
}

impl RpcClient {
    pub fn next_request_id(&self) -> String {
        self.core
            .role
            .format_id(self.core.next_seq.fetch_add(1, Ordering::Relaxed))
    }
    pub fn incoming_limiter(&self) -> &ReverseRpcLimiter {
        &self.core.incoming_limiter
    }
    pub fn begin_invocation(&self, invocation_id: impl Into<String>) -> InvocationBudgetGuard {
        self.core.incoming_limiter.begin_invocation(invocation_id)
    }
    pub fn is_closed(&self) -> bool {
        self.core.closed.load(Ordering::Acquire)
    }
    pub fn close(&self) {
        self.core.mark_closed("RPC transport closed locally");
    }

    pub async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> std::result::Result<Value, RpcCallError> {
        let id_str = self.next_request_id();
        let req = RpcRequest::new_with_id(Value::String(id_str.clone()), method, params);
        let bytes = self.core.encode_bounded(&RpcMessage::Request(req))?;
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
        let mut guard = PendingCleanupGuard(self.core.clone(), Some(key));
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
                guard.1 = None;
                inner
            }
            Err(_) => Err(RpcCallError::Timeout),
        }
    }

    pub async fn notify(
        &self,
        method: &str,
        params: Value,
    ) -> std::result::Result<(), RpcCallError> {
        let bytes = self
            .core
            .encode_bounded(&RpcMessage::Request(RpcRequest::notification(
                method, params,
            )))?;
        self.writer_tx
            .send(WriterMsg::Frame(bytes))
            .await
            .map_err(|_| RpcCallError::Transport(anyhow!("RPC writer task closed")))
    }

    pub fn try_send_notification(
        &self,
        method: &str,
        params: Value,
    ) -> std::result::Result<(), mpsc::error::TrySendError<Vec<u8>>> {
        let bytes = serde_json::to_vec(&RpcMessage::Request(RpcRequest::notification(
            method, params,
        )))
        .unwrap_or_default();
        let unwrap = |m| match m {
            WriterMsg::Frame(b) => b,
            WriterMsg::Flush(_) => Vec::new(),
        };
        self.writer_tx
            .try_send(WriterMsg::Frame(bytes))
            .map_err(|e| match e {
                mpsc::error::TrySendError::Full(m) => mpsc::error::TrySendError::Full(unwrap(m)),
                mpsc::error::TrySendError::Closed(m) => {
                    mpsc::error::TrySendError::Closed(unwrap(m))
                }
            })
    }

    pub async fn flush(&self) {
        let (tx, rx) = oneshot::channel();
        if self.writer_tx.send(WriterMsg::Flush(tx)).await.is_ok() && rx.await.is_err() {
            tracing::trace!("RPC writer exited before flush ack");
        }
    }

    pub async fn closed(&self) {
        if self.is_closed() {
            return;
        }
        let notified = self.core.closed_notify.notified();
        if !self.is_closed() {
            notified.await;
        }
    }
}

struct PendingCleanupGuard(Arc<RpcCore>, Option<String>);
impl Drop for PendingCleanupGuard {
    fn drop(&mut self) {
        if let Some(key) = self.1.take() {
            lock_unpoisoned(&self.0.pending).remove(&key);
        }
    }
}

pub struct IncomingRequest {
    pub request: RpcRequest,
    pub responder: RpcResponder,
}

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
        let payload = serde_json::to_vec(&RpcMessage::Response(response.clone()))?;
        let bytes = if payload.len() > self.max_frame_bytes {
            serde_json::to_vec(&RpcMessage::Response(RpcResponse::err(
                response.id,
                ERR_FRAME_TOO_LARGE,
                format!(
                    "response ({} bytes) exceeded {} byte limit",
                    payload.len(),
                    self.max_frame_bytes
                ),
            )))?
        } else {
            payload
        };
        self.writer_tx
            .send(WriterMsg::Frame(bytes))
            .await
            .map_err(|_| anyhow!("RPC writer task closed"))
    }
}

pub struct RpcEndpoint;

impl RpcEndpoint {
    pub fn spawn<R, W>(
        reader: R,
        mut writer: W,
        config: RpcTransportConfig,
    ) -> (RpcClient, mpsc::Receiver<IncomingRequest>)
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (writer_tx, mut writer_rx) =
            mpsc::channel::<WriterMsg>(config.writer_channel_cap.max(1));
        let (incoming_tx, incoming_rx) =
            mpsc::channel::<IncomingRequest>(config.incoming_channel_cap.max(1));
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
        let w_core = core.clone();
        tokio::spawn(async move {
            while let Some(msg) = writer_rx.recv().await {
                match msg {
                    WriterMsg::Frame(frame) => {
                        if let Err(err) = write_frame(&mut writer, &frame).await {
                            w_core.mark_closed(format!("RPC write failed: {err:#}"));
                            break;
                        }
                    }
                    WriterMsg::Flush(done) => {
                        if done.send(()).is_err() {
                            tracing::trace!("RPC flush caller dropped");
                        }
                    }
                }
            }
        });
        let (r_core, weak_w, enforce) = (
            core.clone(),
            writer_tx.downgrade(),
            config.enforce_incoming_limits,
        );
        tokio::spawn(async move {
            run_reader_loop(reader, r_core, weak_w, incoming_tx, enforce).await;
        });
        (RpcClient { core, writer_tx }, incoming_rx)
    }
}

async fn run_reader_loop<R: AsyncRead + Unpin>(
    reader: R,
    core: Arc<RpcCore>,
    weak_writer: mpsc::WeakSender<WriterMsg>,
    incoming_tx: mpsc::Sender<IncomingRequest>,
    enforce_limits: bool,
) {
    let mut buf = BufReader::new(reader);
    loop {
        let frame = match read_frame(&mut buf, core.max_frame_bytes).await {
            Ok(Some(b)) => b,
            Ok(None) => {
                core.mark_closed("RPC peer closed stream (EOF)");
                break;
            }
            Err(e) => {
                core.mark_closed(format!("RPC read failed: {e:#}"));
                break;
            }
        };
        let msg = match parse_rpc_message(&frame) {
            Ok(m) => m,
            Err(e) => {
                core.mark_closed(format!("malformed RPC frame: {e:#}"));
                break;
            }
        };
        match msg {
            RpcMessage::Response(resp) => dispatch_response(&core, resp),
            RpcMessage::Request(req) => {
                let Some(wtx) = weak_writer.upgrade() else {
                    core.mark_closed("RPC client dropped");
                    break;
                };
                if !dispatch_request(&core, &wtx, &incoming_tx, enforce_limits, req) {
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
    let waiter = lock_unpoisoned(&core.pending).remove(&key);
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
        && let Err(e) = core.role.validate_incoming_request_id(id)
    {
        return try_send_err(
            core,
            writer_tx,
            id.clone(),
            ERR_INVALID_REQUEST,
            format!("{e:#}"),
        );
    }
    let permit = if enforce_limits && req.id.is_some() {
        match core
            .incoming_limiter
            .try_acquire(req.params.get("_invocation_id").and_then(Value::as_str))
        {
            Ok(p) => Some(p),
            Err(e) => {
                return try_send_err(
                    core,
                    writer_tx,
                    req.id.unwrap_or(Value::Null),
                    ERR_REVERSE_RPC_LIMIT,
                    e.to_string(),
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
    match incoming_tx.try_send(IncomingRequest {
        request: req,
        responder,
    }) {
        Ok(()) => true,
        Err(mpsc::error::TrySendError::Full(d)) => d.request.id.is_none_or(|id| {
            try_send_err(
                core,
                writer_tx,
                id,
                ERR_REVERSE_RPC_LIMIT,
                "incoming RPC queue saturated".into(),
            )
        }),
        Err(mpsc::error::TrySendError::Closed(_)) => {
            core.mark_closed("RPC incoming request consumer dropped");
            false
        }
    }
}

fn try_send_err(
    core: &RpcCore,
    writer_tx: &mpsc::Sender<WriterMsg>,
    id: Value,
    code: i64,
    message: String,
) -> bool {
    let Ok(bytes) = serde_json::to_vec(&RpcMessage::Response(RpcResponse::err(id, code, message)))
    else {
        return false;
    };
    match writer_tx.try_send(WriterMsg::Frame(bytes)) {
        Ok(()) => true,
        Err(mpsc::error::TrySendError::Full(_)) => {
            core.mark_closed("RPC writer saturated while rejecting request");
            false
        }
        Err(mpsc::error::TrySendError::Closed(_)) => {
            core.mark_closed("RPC writer channel closed");
            false
        }
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
#[path = "multiplex_tests.rs"]
mod tests;

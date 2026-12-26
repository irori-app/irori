//! Length-prefixed JSON-RPC 2.0 framing (`Content-Length: N\r\n\r\n<json>`)
//! over private stdio pipes for `irori-ext-host`.

use anyhow::{Context as _, Result, bail};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

use crate::ndjson::read_ndjson_line;

/// Default maximum JSON-RPC 2.0 frame payload size (2 MiB).
pub const DEFAULT_MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;
/// Maximum JSON-RPC 2.0 frame payload size for `irori-ext-host` (8 MiB).
pub const EXT_HOST_MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
/// Maximum byte length of a single frame header line (4 KiB).
pub const MAX_HEADER_LINE_BYTES: usize = 4 * 1024;
/// Maximum number of header lines before the blank separator.
pub const MAX_HEADER_LINES: usize = 16;

/// JSON-RPC 2.0 version tag.
pub const JSONRPC_VERSION: &str = "2.0";

/// Endpoint role in a bidirectional multiplexed RPC channel.
///
/// Host and worker originate requests with disjoint string ID prefixes
/// (`"h:<n>"` vs `"w:<n>"`) so concurrent bidirectional requests can never
/// collide on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RpcRole {
    Host,
    Worker,
}

impl RpcRole {
    /// Disjoint ID prefix emitted by this endpoint (`"h:"` or `"w:"`).
    pub const fn id_prefix(self) -> &'static str {
        match self {
            Self::Host => "h:",
            Self::Worker => "w:",
        }
    }

    /// Format a locally originated request ID (`"h:<seq>"` or `"w:<seq>"`).
    pub fn format_id(self, seq: u64) -> String {
        format!("{}{seq}", self.id_prefix())
    }

    /// Validate that an incoming peer request ID belongs to the peer's
    /// namespace and cannot collide with IDs originated by `self`.
    pub fn validate_incoming_request_id(self, id: &Value) -> Result<()> {
        match self {
            Self::Host => match id.as_str() {
                Some(s) if is_prefixed_seq(s, "w:") => Ok(()),
                _ => bail!("worker request id must use disjoint 'w:<n>' namespace, got {id}"),
            },
            Self::Worker => match id {
                Value::String(s) if is_prefixed_seq(s, "h:") => Ok(()),
                Value::Number(n) if n.is_u64() => Ok(()),
                _ => bail!(
                    "host request id must use 'h:<n>' (or unsigned integer) namespace, got {id}"
                ),
            },
        }
    }
}

fn is_prefixed_seq(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix)
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

/// Canonical string lookup key for matching JSON-RPC request/response IDs.
pub fn rpc_id_key(id: &Value) -> Option<String> {
    match id {
        Value::String(s) => Some(format!("s:{s}")),
        Value::Number(n) => Some(format!("n:{n}")),
        _ => None,
    }
}

/// JSON-RPC 2.0 request envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcRequest {
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

impl RpcRequest {
    pub fn new(id: u64, method: impl Into<String>, params: Value) -> Self {
        Self::new_with_id(Value::from(id), method, params)
    }

    pub fn new_with_id(id: impl Into<Value>, method: impl Into<String>, params: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_owned(),
            id: Some(id.into()),
            method: method.into(),
            params,
        }
    }

    pub fn notification(method: impl Into<String>, params: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_owned(),
            id: None,
            method: method.into(),
            params,
        }
    }
}

/// JSON-RPC 2.0 error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// JSON-RPC 2.0 response envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl RpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_owned(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_owned(),
            id,
            result: None,
            error: Some(RpcError {
                code,
                message: message.into(),
                data: None,
            }),
        }
    }
}

/// Multiplexed bidirectional JSON-RPC 2.0 envelope carried on a shared stdio pipe.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum RpcMessage {
    Request(RpcRequest),
    Response(RpcResponse),
}

impl<'de> Deserialize<'de> for RpcMessage {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        parse_rpc_message_value(value).map_err(serde::de::Error::custom)
    }
}

/// Parse a serialized JSON-RPC 2.0 frame body into a multiplexed [`RpcMessage`].
pub fn parse_rpc_message(bytes: &[u8]) -> Result<RpcMessage> {
    let value: Value = serde_json::from_slice(bytes).context("parsing JSON-RPC message")?;
    parse_rpc_message_value(value)
}

fn parse_rpc_message_value(value: Value) -> Result<RpcMessage> {
    let Some(obj) = value.as_object() else {
        bail!("JSON-RPC message must be a JSON object");
    };
    if obj.get("jsonrpc").and_then(Value::as_str) != Some(JSONRPC_VERSION) {
        bail!("JSON-RPC message missing valid jsonrpc=\"2.0\" field");
    }
    let has_method = obj.contains_key("method");
    let has_result = obj.contains_key("result");
    let has_error = obj.contains_key("error");

    if has_method {
        if has_result || has_error {
            bail!("JSON-RPC request cannot contain result or error fields");
        }
        let req: RpcRequest = serde_json::from_value(value).context("decoding JSON-RPC request")?;
        return Ok(RpcMessage::Request(req));
    }

    if !obj.contains_key("id") {
        bail!("JSON-RPC response missing id field");
    }
    if has_result == has_error {
        bail!("JSON-RPC response must contain exactly one of result or error");
    }
    let resp: RpcResponse = serde_json::from_value(value).context("decoding JSON-RPC response")?;
    Ok(RpcMessage::Response(resp))
}

fn parse_content_length_header(line: &str) -> Result<Option<usize>> {
    let Some((name, value)) = line.split_once(':') else {
        bail!("malformed Content-Length frame header (missing ':')");
    };
    if !name.trim().eq_ignore_ascii_case("content-length") {
        return Ok(None);
    }
    let parsed: usize = value
        .trim()
        .parse()
        .context("invalid Content-Length header value")?;
    Ok(Some(parsed))
}

/// Read one `Content-Length`-framed payload from `reader`, bounded by
/// `max_bytes`. Returns `Ok(None)` on clean EOF before any header line.
pub async fn read_frame<R>(reader: &mut R, max_bytes: usize) -> Result<Option<Vec<u8>>>
where
    R: AsyncBufRead + Unpin,
{
    let mut content_length: Option<usize> = None;
    let mut header_count = 0usize;

    loop {
        let Some(line) = read_ndjson_line(reader, MAX_HEADER_LINE_BYTES).await? else {
            if header_count == 0 {
                return Ok(None);
            }
            bail!("unexpected EOF while reading Content-Length headers");
        };
        if line.is_empty() {
            if header_count == 0 {
                continue;
            }
            break;
        }
        header_count += 1;
        if header_count > MAX_HEADER_LINES {
            bail!("too many frame headers (max {MAX_HEADER_LINES})");
        }
        if let Some(len) = parse_content_length_header(&line)? {
            if content_length.is_some() {
                bail!("duplicate Content-Length header");
            }
            content_length = Some(len);
        }
    }

    let len = content_length.context("missing Content-Length header")?;
    if len > max_bytes {
        bail!("frame length {len} exceeds maximum {max_bytes} bytes");
    }
    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .await
        .context("reading Content-Length frame body")?;
    Ok(Some(body))
}

/// Write a single `Content-Length`-framed payload and flush `writer`.
pub async fn write_frame<W>(writer: &mut W, payload: &[u8]) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    let header = format!("Content-Length: {}\r\n\r\n", payload.len());
    writer
        .write_all(header.as_bytes())
        .await
        .context("writing Content-Length header")?;
    writer
        .write_all(payload)
        .await
        .context("writing Content-Length body")?;
    writer.flush().await.context("flushing RPC stream")?;
    Ok(())
}

/// Read and deserialize one JSON-RPC message bounded by `max_bytes`.
pub async fn read_json_frame<R, T>(reader: &mut R, max_bytes: usize) -> Result<Option<T>>
where
    R: AsyncBufRead + Unpin,
    T: DeserializeOwned,
{
    let Some(body) = read_frame(reader, max_bytes).await? else {
        return Ok(None);
    };
    let parsed = serde_json::from_slice(&body).context("parsing JSON-RPC frame")?;
    Ok(Some(parsed))
}

/// Serialize and write one JSON-RPC message bounded by `max_bytes`.
pub async fn write_json_frame<W, T>(writer: &mut W, value: &T, max_bytes: usize) -> Result<()>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let payload = serde_json::to_vec(value).context("serializing JSON-RPC frame")?;
    if payload.len() > max_bytes {
        bail!(
            "serialized JSON-RPC frame ({} bytes) exceeds maximum {max_bytes} bytes",
            payload.len()
        );
    }
    write_frame(writer, &payload).await
}

/// Synchronously parse one `Content-Length` frame from an in-memory buffer,
/// returning `Ok(Some((body, remainder)))`, `Ok(None)` when incomplete, or
/// `Err` on malformed/oversized headers (exercised by fuzzing).
pub fn parse_content_length_frame(
    input: &[u8],
    max_bytes: usize,
) -> Result<Option<(&[u8], &[u8])>> {
    let mut offset = 0usize;
    let mut header_count = 0usize;
    let mut content_length: Option<usize> = None;

    loop {
        let rest = input.get(offset..).unwrap_or_default();
        if rest.is_empty() {
            return Ok(None);
        }
        let Some(nl) = rest.iter().position(|&b| b == b'\n') else {
            if rest.len() > MAX_HEADER_LINE_BYTES {
                bail!("frame header line exceeded {MAX_HEADER_LINE_BYTES} bytes");
            }
            return Ok(None);
        };
        if nl > MAX_HEADER_LINE_BYTES {
            bail!("frame header line exceeded {MAX_HEADER_LINE_BYTES} bytes");
        }
        let raw_line = rest.get(..nl).unwrap_or_default();
        let raw_line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        offset += nl + 1;
        if raw_line.is_empty() {
            if header_count == 0 {
                continue;
            }
            break;
        }
        header_count += 1;
        if header_count > MAX_HEADER_LINES {
            bail!("too many frame headers (max {MAX_HEADER_LINES})");
        }
        let line = std::str::from_utf8(raw_line).context("frame header is not UTF-8")?;
        if let Some(len) = parse_content_length_header(line)? {
            if content_length.is_some() {
                bail!("duplicate Content-Length header");
            }
            content_length = Some(len);
        }
    }

    let len = content_length.context("missing Content-Length header")?;
    if len > max_bytes {
        bail!("frame length {len} exceeds maximum {max_bytes} bytes");
    }
    let body_start = offset;
    let Some(body_end) = body_start.checked_add(len) else {
        bail!("frame length overflow");
    };
    if body_end > input.len() {
        return Ok(None);
    }
    let body = input.get(body_start..body_end).unwrap_or_default();
    let tail = input.get(body_end..).unwrap_or_default();
    Ok(Some((body, tail)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::io::BufReader;

    use super::*;

    #[tokio::test]
    async fn rpc_frame_round_trips_and_ends_on_eof() {
        let (mut tx, rx) = tokio::io::duplex(1024);
        let mut reader = BufReader::new(rx);
        let req = RpcRequest::new(1, "hook.invoke", json!({ "slot": "game_card_badge" }));
        write_json_frame(&mut tx, &req, DEFAULT_MAX_FRAME_BYTES)
            .await
            .unwrap();
        drop(tx);

        let decoded: Option<RpcRequest> = read_json_frame(&mut reader, DEFAULT_MAX_FRAME_BYTES)
            .await
            .unwrap();
        assert_eq!(decoded, Some(req));
        assert_eq!(
            read_json_frame::<_, RpcRequest>(&mut reader, DEFAULT_MAX_FRAME_BYTES)
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn rpc_frame_rejects_duplicate_and_oversized_content_length() {
        let dup = b"Content-Length: 2\r\ncontent-length: 2\r\n\r\n{}";
        let mut r = BufReader::new(std::io::Cursor::new(dup));
        assert!(read_frame(&mut r, 64).await.is_err());

        let big = b"Content-Length: 1024\r\n\r\n{}";
        let mut r2 = BufReader::new(std::io::Cursor::new(big));
        assert!(read_frame(&mut r2, 64).await.is_err());
    }

    #[test]
    fn sync_parser_handles_case_insensitive_headers_and_remainder() {
        let raw = b"X-Test: 1\r\ncontent-length: 4\r\n\r\n{\"a\":1}";
        let (body, rest) = parse_content_length_frame(raw, 64).unwrap().unwrap();
        assert_eq!(body, b"{\"a\"");
        assert_eq!(rest, b":1}");
    }
}

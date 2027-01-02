//! Length-prefixed JSON-RPC 2.0 framing (`Content-Length: N\r\n\r\n<json>`).

use anyhow::{Context as _, Result, bail, ensure};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

use crate::ndjson::read_ndjson_line;

pub const DEFAULT_MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;
pub const EXT_HOST_MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_HEADER_LINE_BYTES: usize = 4 * 1024;
pub const MAX_HEADER_LINES: usize = 16;
pub const JSONRPC_VERSION: &str = "2.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RpcRole {
    Host,
    Worker,
}

impl RpcRole {
    pub const fn id_prefix(self) -> &'static str {
        match self {
            Self::Host => "h:",
            Self::Worker => "w:",
        }
    }
    pub fn format_id(self, seq: u64) -> String {
        format!("{}{seq}", self.id_prefix())
    }
    pub fn validate_incoming_request_id(self, id: &Value) -> Result<()> {
        let ok = match self {
            Self::Host => id.as_str().is_some_and(|s| is_prefixed_seq(s, "w:")),
            Self::Worker => {
                matches!(id, Value::String(s) if is_prefixed_seq(s, "h:"))
                    || matches!(id, Value::Number(n) if n.is_u64())
            }
        };
        ensure!(ok, "disjoint request id namespace violated: {id}");
        Ok(())
    }
}

fn is_prefixed_seq(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix)
        .is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
}

pub fn rpc_id_key(id: &Value) -> Option<String> {
    match id {
        Value::String(s) => Some(format!("s:{s}")),
        Value::Number(n) => Some(format!("n:{n}")),
        _ => None,
    }
}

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
            jsonrpc: JSONRPC_VERSION.into(),
            id: Some(id.into()),
            method: method.into(),
            params,
        }
    }
    pub fn notification(method: impl Into<String>, params: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.into(),
            id: None,
            method: method.into(),
            params,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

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
            jsonrpc: JSONRPC_VERSION.into(),
            id,
            result: Some(result),
            error: None,
        }
    }
    pub fn err(id: Value, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.into(),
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

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum RpcMessage {
    Request(RpcRequest),
    Response(RpcResponse),
}

impl<'de> Deserialize<'de> for RpcMessage {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        parse_rpc_message_value(Value::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

pub fn parse_rpc_message(bytes: &[u8]) -> Result<RpcMessage> {
    parse_rpc_message_value(serde_json::from_slice(bytes).context("parse JSON-RPC")?)
}

fn parse_rpc_message_value(value: Value) -> Result<RpcMessage> {
    let obj = value
        .as_object()
        .context("JSON-RPC message must be object")?;
    ensure!(
        obj.get("jsonrpc").and_then(Value::as_str) == Some(JSONRPC_VERSION),
        "missing jsonrpc=2.0"
    );
    let (has_m, has_r, has_e) = (
        obj.contains_key("method"),
        obj.contains_key("result"),
        obj.contains_key("error"),
    );
    if has_m {
        ensure!(!has_r && !has_e, "request cannot contain result or error");
        return Ok(RpcMessage::Request(serde_json::from_value(value)?));
    }
    ensure!(
        obj.contains_key("id") && has_r != has_e,
        "invalid JSON-RPC response"
    );
    Ok(RpcMessage::Response(serde_json::from_value(value)?))
}

fn parse_header_line(line: &str, count: &mut usize, cl: &mut Option<usize>) -> Result<()> {
    *count += 1;
    ensure!(*count <= MAX_HEADER_LINES, "too many frame headers");
    let (name, val) = line
        .split_once(':')
        .context("malformed header (missing ':')")?;
    if name.trim().eq_ignore_ascii_case("content-length") {
        ensure!(cl.is_none(), "duplicate Content-Length header");
        *cl = Some(val.trim().parse().context("invalid Content-Length")?);
    }
    Ok(())
}

pub async fn read_frame<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>> {
    let (mut cl, mut headers) = (None, 0usize);
    loop {
        let Some(line) = read_ndjson_line(reader, MAX_HEADER_LINE_BYTES).await? else {
            if headers == 0 {
                return Ok(None);
            }
            bail!("unexpected EOF in headers");
        };
        if line.is_empty() {
            if headers == 0 {
                continue;
            }
            break;
        }
        parse_header_line(&line, &mut headers, &mut cl)?;
    }
    let len = cl.context("missing Content-Length header")?;
    ensure!(len <= max_bytes, "frame length {len} exceeds {max_bytes}");
    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .await
        .context("read frame body")?;
    Ok(Some(body))
}

pub async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, payload: &[u8]) -> Result<()> {
    writer
        .write_all(format!("Content-Length: {}\r\n\r\n", payload.len()).as_bytes())
        .await?;
    writer.write_all(payload).await?;
    writer.flush().await.context("flush RPC stream")
}

pub async fn read_json_frame<R: AsyncBufRead + Unpin, T: DeserializeOwned>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<T>> {
    let Some(body) = read_frame(reader, max_bytes).await? else {
        return Ok(None);
    };
    Ok(Some(
        serde_json::from_slice(&body).context("parse JSON-RPC frame")?,
    ))
}

pub async fn write_json_frame<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    value: &T,
    max_bytes: usize,
) -> Result<()> {
    let payload = serde_json::to_vec(value)?;
    ensure!(
        payload.len() <= max_bytes,
        "serialized frame exceeds {max_bytes}"
    );
    write_frame(writer, &payload).await
}

pub fn parse_content_length_frame(
    input: &[u8],
    max_bytes: usize,
) -> Result<Option<(&[u8], &[u8])>> {
    let (mut off, mut headers, mut cl) = (0usize, 0usize, None);
    loop {
        let rest = input.get(off..).unwrap_or_default();
        if rest.is_empty() {
            return Ok(None);
        }
        let Some(nl) = rest.iter().position(|&b| b == b'\n') else {
            ensure!(rest.len() <= MAX_HEADER_LINE_BYTES, "header line too long");
            return Ok(None);
        };
        ensure!(nl <= MAX_HEADER_LINE_BYTES, "header line too long");
        let raw = rest.get(..nl).unwrap_or_default();
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        off += nl + 1;
        if raw.is_empty() {
            if headers == 0 {
                continue;
            }
            break;
        }
        parse_header_line(
            std::str::from_utf8(raw).context("non-UTF8 header")?,
            &mut headers,
            &mut cl,
        )?;
    }
    let len = cl.context("missing Content-Length header")?;
    ensure!(len <= max_bytes, "frame length {len} exceeds {max_bytes}");
    let end = off.checked_add(len).context("frame length overflow")?;
    if end > input.len() {
        return Ok(None);
    }
    Ok(Some((
        input.get(off..end).unwrap_or_default(),
        input.get(end..).unwrap_or_default(),
    )))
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

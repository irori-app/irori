//! Bounded newline-delimited JSON (NDJSON) framing over async stdio pipes.

use anyhow::{Context as _, Result, bail};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncBufRead, AsyncBufReadExt as _, AsyncWrite, AsyncWriteExt as _};

pub const DEFAULT_MAX_LINE_BYTES: usize = 64 * 1024;

pub async fn read_ndjson_line_into<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> Result<Option<String>> {
    loop {
        let available = reader.fill_buf().await.context("reading NDJSON stream")?;
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            let line = String::from_utf8(std::mem::take(buf))
                .context("NDJSON frame is not valid UTF-8")?;
            return Ok(Some(line.trim_end_matches('\r').to_owned()));
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            if buf.len().saturating_add(pos) > max_bytes {
                reader.consume(pos + 1);
                buf.clear();
                bail!("NDJSON frame exceeded maximum size of {max_bytes} bytes");
            }
            if let Some(chunk) = available.get(..pos) {
                buf.extend_from_slice(chunk);
            }
            reader.consume(pos + 1);
            let mut bytes = std::mem::take(buf);
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
            return Ok(Some(
                String::from_utf8(bytes).context("NDJSON frame is not valid UTF-8")?,
            ));
        }
        let chunk_len = available.len();
        if buf.len().saturating_add(chunk_len) > max_bytes {
            reader.consume(chunk_len);
            buf.clear();
            bail!("NDJSON frame exceeded maximum size of {max_bytes} bytes");
        }
        buf.extend_from_slice(available);
        reader.consume(chunk_len);
    }
}

pub async fn read_ndjson_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<String>> {
    read_ndjson_line_into(reader, &mut Vec::new(), max_bytes).await
}

pub async fn read_ndjson_into<R: AsyncBufRead + Unpin, T: DeserializeOwned>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> Result<Option<T>> {
    loop {
        let Some(line) = read_ndjson_line_into(reader, buf, max_bytes).await? else {
            return Ok(None);
        };
        if !line.trim().is_empty() {
            return Ok(Some(
                serde_json::from_str(&line).context("parsing NDJSON frame")?,
            ));
        }
    }
}

pub async fn read_ndjson<R: AsyncBufRead + Unpin, T: DeserializeOwned>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<T>> {
    read_ndjson_into(reader, &mut Vec::new(), max_bytes).await
}

pub async fn write_ndjson<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    value: &T,
) -> Result<()> {
    let mut encoded = serde_json::to_vec(value).context("serializing NDJSON frame")?;
    if encoded.contains(&b'\n') {
        bail!("serialized NDJSON frame unexpectedly contained a newline");
    }
    encoded.push(b'\n');
    writer
        .write_all(&encoded)
        .await
        .context("writing NDJSON frame")?;
    writer.flush().await.context("flushing NDJSON stream")
}

pub fn parse_ndjson_frame<T: DeserializeOwned>(line: &[u8], max_bytes: usize) -> Result<T> {
    if line.len() > max_bytes {
        bail!("NDJSON frame exceeded maximum size of {max_bytes} bytes");
    }
    let trimmed = line.strip_suffix(b"\n").unwrap_or(line);
    let trimmed = trimmed.strip_suffix(b"\r").unwrap_or(trimmed);
    serde_json::from_slice(trimmed).context("parsing NDJSON frame")
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};
    use tokio::io::BufReader;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct Msg {
        kind: String,
        value: u32,
    }

    #[tokio::test]
    async fn ndjson_round_trips_and_handles_clean_eof() {
        let (mut tx, rx) = tokio::io::duplex(256);
        let mut reader = BufReader::new(rx);
        let first = Msg {
            kind: "ping".into(),
            value: 1,
        };
        let second = Msg {
            kind: "pong".into(),
            value: 2,
        };
        write_ndjson(&mut tx, &first).await.unwrap();
        write_ndjson(&mut tx, &second).await.unwrap();
        drop(tx);

        assert_eq!(
            read_ndjson::<_, Msg>(&mut reader, DEFAULT_MAX_LINE_BYTES)
                .await
                .unwrap(),
            Some(first)
        );
        assert_eq!(
            read_ndjson::<_, Msg>(&mut reader, DEFAULT_MAX_LINE_BYTES)
                .await
                .unwrap(),
            Some(second)
        );
        assert_eq!(
            read_ndjson::<_, Msg>(&mut reader, DEFAULT_MAX_LINE_BYTES)
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn ndjson_rejects_oversized_line_without_unbounded_buffering() {
        let mut payload = vec![b'a'; 128];
        payload.push(b'\n');
        let mut reader = BufReader::new(std::io::Cursor::new(payload));
        let err = read_ndjson_line(&mut reader, 64).await.unwrap_err();
        assert!(err.to_string().contains("exceeded maximum size"));
    }

    #[test]
    fn parse_ndjson_frame_rejects_oversized_and_accepts_crlf() {
        let ok: Msg = parse_ndjson_frame(br#"{"kind":"ok","value":7}"#, 64).unwrap();
        assert_eq!(ok.value, 7);
        let crlf: Msg = parse_ndjson_frame(b"{\"kind\":\"ok\",\"value\":9}\r\n", 64).unwrap();
        assert_eq!(crlf.value, 9);
        assert!(parse_ndjson_frame::<Msg>(b"{\"kind\":\"long\",\"value\":1}", 8).is_err());
    }

    #[tokio::test]
    async fn read_ndjson_into_preserves_partial_frame_across_select_cancellation() {
        let (mut tx, rx) = tokio::io::duplex(256);
        let mut reader = BufReader::new(rx);
        let mut buf = Vec::new();
        let (notify_tx, mut notify_rx) = tokio::sync::mpsc::channel::<()>(1);

        // Write first half of a JSON line without trailing newline.
        tx.write_all(br#"{"kind":"split","#).await.unwrap();
        tx.flush().await.unwrap();

        // Trigger a concurrent wakeup after the reader consumes the first chunk.
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            let _ = notify_tx.send(()).await;
        });

        let interrupted = tokio::select! {
            _ = read_ndjson_into::<_, Msg>(&mut reader, &mut buf, DEFAULT_MAX_LINE_BYTES) => false,
            _ = notify_rx.recv() => true,
        };
        assert!(interrupted, "select should cancel mid-line read");
        assert!(
            !buf.is_empty(),
            "partial bytes must remain buffered after cancellation"
        );

        // Complete the JSON line and verify it still parses intact.
        tx.write_all(b"\"value\":42}\n").await.unwrap();
        tx.flush().await.unwrap();
        let decoded: Option<Msg> = read_ndjson_into(&mut reader, &mut buf, DEFAULT_MAX_LINE_BYTES)
            .await
            .unwrap();
        assert_eq!(
            decoded,
            Some(Msg {
                kind: "split".into(),
                value: 42,
            })
        );
        assert!(buf.is_empty());
    }
}

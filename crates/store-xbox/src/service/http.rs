//! Bounded, deadline-aware HTTP response body reading shared by Xbox
//! service handlers.

use std::time::Duration;

/// Read an HTTP response body up to `max_bytes`, enforcing `deadline` and
/// `chunk_timeout` on every chunk and pre-allocating from `Content-Length`.
pub(crate) async fn read_bounded_body(
    mut response: reqwest::Response,
    max_bytes: usize,
    chunk_timeout: Duration,
    deadline: tokio::time::Instant,
    fail_code: u32,
) -> Result<Vec<u8>, u32> {
    if response
        .content_length()
        .is_some_and(|n| n > max_bytes as u64)
    {
        return Err(fail_code);
    }
    let initial_cap = response
        .content_length()
        .and_then(|n| usize::try_from(n).ok())
        .map_or(0, |n| n.min(max_bytes));
    let mut bytes = Vec::with_capacity(initial_cap);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(fail_code);
        }
        let chunk = tokio::time::timeout(remaining.min(chunk_timeout), response.chunk())
            .await
            .map_err(|_| fail_code)?
            .map_err(|_| fail_code)?;
        let Some(chunk) = chunk else {
            break;
        };
        if chunk.len() > max_bytes.saturating_sub(bytes.len()) {
            return Err(fail_code);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

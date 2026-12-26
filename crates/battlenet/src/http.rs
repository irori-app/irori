// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared async HTTP helpers with strict response size caps and MD5 verification.

use std::sync::atomic::{AtomicBool, Ordering};

use md5::{Digest as _, Md5};
use reqwest::Response;

use crate::error::{Error, Result};

/// Read a response body up to `limit` bytes, aborting immediately if either
/// `Content-Length` or the streamed byte count exceeds `limit`.
pub(crate) async fn read_bounded(
    mut response: Response,
    limit: u64,
    context: &'static str,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<u8>> {
    if let Some(len) = response.content_length()
        && len > limit
    {
        return Err(Error::ResponseTooLarge { context, limit });
    }
    let initial_cap = response
        .content_length()
        .and_then(|n| usize::try_from(n.min(limit).min(1024 * 1024)).ok())
        .unwrap_or(0);
    let mut out = Vec::with_capacity(initial_cap);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| Error::from_reqwest(context, err))?
    {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(Error::Cancelled);
        }
        let next_len = (out.len() as u64).saturating_add(chunk.len() as u64);
        if next_len > limit {
            return Err(Error::ResponseTooLarge { context, limit });
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Compute lowercase hexadecimal MD5 of `bytes`.
pub(crate) fn md5_hex(bytes: &[u8]) -> String {
    hex::encode(Md5::digest(bytes))
}

/// Verify that `bytes` matches the expected 32-char lowercase hex MD5 digest.
pub(crate) fn verify_md5(what: &str, expected_hex: &str, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let actual = md5_hex(&bytes);
    if actual.eq_ignore_ascii_case(expected_hex) {
        Ok(bytes)
    } else {
        Err(Error::Integrity {
            what: what.to_owned(),
            expected: expected_hex.to_ascii_lowercase(),
            actual,
        })
    }
}

/// Validate a 32-character hexadecimal content hash and return it lowercased.
pub fn validate_content_hash(value: &str, what: &'static str) -> Result<String> {
    if value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(value.to_ascii_lowercase())
    } else {
        Err(Error::format(
            what,
            format!("`{value}` is not a 32-digit hex hash"),
        ))
    }
}

/// Build the two-level hex CDN path `{base}/{prefix}/{h0..2}/{h2..4}/{hash}`
/// without raw string slicing.
pub(crate) fn cdn_hash_url(base: &str, prefix: &str, hash: &str) -> Result<String> {
    let normalized = validate_content_hash(hash, "CDN hash")?;
    let (Some(p1), Some(p2)) = (normalized.get(..2), normalized.get(2..4)) else {
        return Err(Error::format("CDN hash", "hash shorter than 4 bytes"));
    };
    let clean_base = base.trim_end_matches('/');
    let clean_prefix = prefix.trim_matches('/');
    if clean_prefix.is_empty() {
        Ok(format!("{clean_base}/{p1}/{p2}/{normalized}"))
    } else {
        Ok(format!(
            "{clean_base}/{clean_prefix}/{p1}/{p2}/{normalized}"
        ))
    }
}

/// Check that a relative CDN path segment contains only safe URL path characters
/// and no `..` traversal segments.
pub(crate) fn is_safe_url_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|seg| seg != "..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'-' | b'_'))
}

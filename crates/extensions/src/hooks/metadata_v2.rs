//! Metadata v2 hooks (`metadata.find`, `metadata.fetch`, `metadata.test`),
//! strict [`IdPattern`] validator, bounded `description_html` sanitizer, ROM
//! hash hints, `unreachable` classification, and `matched_by` verification.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, ensure};
use irori_core::cmd_spec::CancellationToken;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ext_host::{CallCancelledError, ExtHostManager, WorkerKey};

pub const MAX_ID_PATTERN_LEN: usize = 200;
pub const MAX_ID_PATTERN_PREFIXES: usize = 16;
pub const MAX_DESC_HTML_BYTES: usize = 64 * 1024;
pub const MAX_DESC_HTML_TAGS: usize = 2_048;
pub const MAX_DESC_HTML_DEPTH: usize = 32;
const METADATA_V2_TIMEOUT_MS: u64 = 8_000;
const ALLOWED_HTML_TAGS: &str =
    "p br b strong i em u s ul ol li h1 h2 h3 h4 blockquote code pre hr";

#[derive(Debug, Clone)]
pub struct IdPattern {
    raw: String,
    regex: regex::Regex,
}

impl IdPattern {
    pub fn compile(pattern: &str, example: &str) -> Result<Self> {
        ensure!(
            (1..=MAX_ID_PATTERN_LEN).contains(&pattern.len())
                && pattern.is_ascii()
                && !pattern.chars().any(char::is_control)
                && pattern.starts_with(r"\b")
                && pattern.ends_with(r"\b")
                && !pattern.contains("[^"),
            "invalid IdPattern"
        );
        validate_pattern_structure(pattern)?;
        let regex = regex::RegexBuilder::new(pattern)
            .size_limit(64 * 1024)
            .dfa_size_limit(64 * 1024)
            .build()
            .context("invalid IdPattern regex")?;
        let ex = example.trim();
        ensure!(
            regex.find(ex).is_some_and(|m| m.as_str() == ex),
            "IdPattern must match example"
        );
        Ok(Self {
            raw: pattern.to_owned(),
            regex,
        })
    }
    pub fn as_str(&self) -> &str {
        &self.raw
    }
    pub fn extract_unique(&self, text: &str) -> Option<String> {
        let scan = |s: &str| -> Option<BTreeSet<String>> {
            let mut found = BTreeSet::new();
            for m in self.regex.find_iter(s) {
                found.insert(m.as_str().to_ascii_uppercase());
                if found.len() > 1 {
                    return None;
                }
            }
            Some(found)
        };
        let found = scan(text)?;
        if found.len() == 1 {
            return found.into_iter().next();
        }
        text.contains('_')
            .then(|| scan(&text.replace('_', " "))?.into_iter().next())
            .flatten()
    }
}

fn validate_pattern_structure(pattern: &str) -> Result<()> {
    let inner = pattern
        .strip_prefix(r"\b")
        .and_then(|s| s.strip_suffix(r"\b"))
        .unwrap_or(pattern);
    let (bytes, mut i, mut in_class, mut saw_bounded) = (inner.as_bytes(), 0usize, false, false);
    while let Some(&b) = bytes.get(i) {
        if b == b'\\' {
            i += 2;
            continue;
        }
        if b == b'[' || b == b']' {
            in_class = b == b'[';
            i += 1;
            continue;
        }
        if !in_class {
            ensure!(
                !matches!(b, b'.' | b'*' | b'+'),
                "IdPattern forbids '.', '*', '+'"
            );
            if b == b'{' {
                let end = bytes
                    .get(i + 1..)
                    .and_then(|s| s.iter().position(|&c| c == b'}'))
                    .context("unclosed '{'")?;
                let spec = inner.get(i + 1..i + 1 + end).unwrap_or("");
                let (lo, hi) = match spec.split_once(',') {
                    Some((a, b)) => (a.parse::<u32>()?, b.parse::<u32>()?),
                    None => {
                        let n = spec.parse::<u32>()?;
                        (n, n)
                    }
                };
                ensure!(
                    lo >= 4 && hi <= 64 && lo <= hi,
                    "IdPattern repeat bounds must be 4..=64"
                );
                saw_bounded = true;
                i += end + 2;
                continue;
            }
        }
        i += 1;
    }
    ensure!(
        saw_bounded,
        "IdPattern requires bounded repeat {{min,max}} with min >= 4"
    );
    let prefixes: Vec<&str> = if let Some(rest) = inner
        .strip_prefix("(?:")
        .or_else(|| inner.strip_prefix('('))
    {
        let close = rest.find(')').context("unclosed prefix group")?;
        rest.get(..close).unwrap_or("").split('|').collect()
    } else {
        vec![
            inner
                .get(..inner.bytes().take_while(u8::is_ascii_alphabetic).count())
                .unwrap_or(""),
        ]
    };
    ensure!(
        (1..=MAX_ID_PATTERN_PREFIXES).contains(&prefixes.len())
            && prefixes
                .iter()
                .all(|p| p.len() >= 2 && p.bytes().all(|b| b.is_ascii_alphabetic())),
        "invalid IdPattern prefixes"
    );
    Ok(())
}

pub fn sanitize_description_html(raw: &str) -> Result<String> {
    ensure!(
        raw.len() <= MAX_DESC_HTML_BYTES,
        "description_html exceeds 64 KiB"
    );
    ensure!(
        !raw.chars().any(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')),
        "description_html forbids bidi characters"
    );
    let (mut out, mut stack, mut tags, bytes, mut i) = (
        String::with_capacity(raw.len()),
        Vec::<&'static str>::new(),
        0usize,
        raw.as_bytes(),
        0usize,
    );
    let push_text = |dst: &mut String, s: &str| {
        dst.extend(
            s.chars()
                .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t')),
        )
    };
    while i < bytes.len() {
        let Some(rel) = bytes
            .get(i..)
            .and_then(|s| s.iter().position(|&b| b == b'<'))
        else {
            push_text(&mut out, raw.get(i..).unwrap_or(""));
            break;
        };
        if rel > 0 {
            push_text(&mut out, raw.get(i..i + rel).unwrap_or(""));
        }
        i += rel;
        let gt = bytes
            .get(i + 1..)
            .and_then(|s| s.iter().position(|&b| b == b'>'))
            .context("unclosed HTML tag")?
            + i
            + 1;
        let inside = raw.get(i + 1..gt).unwrap_or("").trim();
        ensure!(!inside.is_empty(), "empty HTML tag");
        if let Some(close_raw) = inside.strip_prefix('/') {
            let name = close_raw.trim().to_ascii_lowercase();
            let top = stack.pop().context("unexpected closing HTML tag")?;
            ensure!(top == name, "mismatched closing tag '</{name}>'");
            out.push_str(&format!("</{top}>"));
        } else {
            let self_close = inside.ends_with('/');
            let tag_raw = inside.strip_suffix('/').unwrap_or(inside).trim();
            ensure!(
                tag_raw.bytes().all(|b| b.is_ascii_alphanumeric()),
                "HTML tags must be attribute-free"
            );
            let lower = tag_raw.to_ascii_lowercase();
            let allowed = ALLOWED_HTML_TAGS
                .split(' ')
                .find(|&t| t == lower)
                .with_context(|| format!("disallowed tag '<{lower}>'"))?;
            tags += 1;
            ensure!(
                tags <= MAX_DESC_HTML_TAGS,
                "description_html exceeds {MAX_DESC_HTML_TAGS} tags"
            );
            if matches!(allowed, "br" | "hr") {
                out.push_str(&format!("<{allowed}/>"));
            } else {
                ensure!(
                    !self_close && stack.len() < MAX_DESC_HTML_DEPTH,
                    "invalid or overly deep tag '<{allowed}>'"
                );
                stack.push(allowed);
                out.push_str(&format!("<{allowed}>"));
            }
        }
        i = gt + 1;
    }
    ensure!(stack.is_empty(), "unclosed HTML tag(s)");
    Ok(out)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MetadataRomHashes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crc32: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub md5: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MetadataFindRequest {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub ids: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hashes: Option<MetadataRomHashes>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchBasis {
    Id,
    Hash,
    ExactTitle,
    Title,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataFindHit {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_by: Option<MatchBasis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataCallStatus<T> {
    Ok(T),
    Unreachable(String),
    Failed(String),
}

pub fn verify_find_hits(
    req: &MetadataFindRequest,
    mut hits: Vec<MetadataFindHit>,
) -> Vec<MetadataFindHit> {
    let norm = req.title.trim().to_ascii_lowercase();
    for hit in &mut hits {
        let mv = hit.matched_value.as_deref();
        let keep = |ok: bool, b: MatchBasis| Some(if ok { b } else { MatchBasis::Title });
        hit.matched_by = match hit.matched_by {
            Some(MatchBasis::Id) => keep(
                mv.is_some_and(|v| req.ids.values().any(|k| k.eq_ignore_ascii_case(v))),
                MatchBasis::Id,
            ),
            Some(MatchBasis::Hash) => keep(
                mv.is_some_and(|v| {
                    req.hashes.as_ref().is_some_and(|h| {
                        [h.crc32.as_deref(), h.md5.as_deref(), h.sha1.as_deref()]
                            .into_iter()
                            .flatten()
                            .any(|k| k.eq_ignore_ascii_case(v))
                    })
                }),
                MatchBasis::Hash,
            ),
            Some(MatchBasis::ExactTitle) => keep(
                hit.title.trim().to_ascii_lowercase() == norm,
                MatchBasis::ExactTitle,
            ),
            other => other,
        };
    }
    let exact: Vec<usize> = hits
        .iter()
        .enumerate()
        .filter_map(|(i, h)| (h.matched_by == Some(MatchBasis::ExactTitle)).then_some(i))
        .collect();
    if exact.len() > 1 {
        let ym: Vec<usize> = req
            .year
            .map(|y| {
                exact
                    .iter()
                    .copied()
                    .filter(|&i| hits.get(i).and_then(|h| h.year) == Some(y))
                    .collect()
            })
            .unwrap_or_default();
        for ix in exact {
            if (ym.len() != 1 || ym.first() != Some(&ix))
                && let Some(h) = hits.get_mut(ix)
            {
                h.matched_by = Some(MatchBasis::Title);
            }
        }
    }
    hits
}

pub fn is_unreachable_error(msg: &str) -> bool {
    let low = msg.to_ascii_lowercase();
    [
        "offline",
        "429",
        "503",
        "timed out",
        "unreachable",
        "connection refused",
    ]
    .iter()
    .any(|k| low.contains(k))
}

impl ExtHostManager {
    async fn run_metadata_raw(
        &self,
        ext_id: &str,
        hook: &str,
        payload: Value,
        cancel: CancellationToken,
    ) -> MetadataCallStatus<Value> {
        match self
            .invoke_hook_for_slot(
                &WorkerKey::default_slot(ext_id),
                hook,
                payload,
                None,
                Some(METADATA_V2_TIMEOUT_MS),
                cancel,
            )
            .await
        {
            Ok(v) => MetadataCallStatus::Ok(v),
            Err(e) if CallCancelledError::is_in(&e) || is_unreachable_error(&format!("{e:#}")) => {
                MetadataCallStatus::Unreachable(format!("{e:#}"))
            }
            Err(e) => MetadataCallStatus::Failed(format!("{e:#}")),
        }
    }
    pub async fn run_metadata_find(
        &self,
        ext_id: &str,
        req: &MetadataFindRequest,
        cancel: CancellationToken,
    ) -> MetadataCallStatus<Vec<MetadataFindHit>> {
        match self
            .run_metadata_raw(
                ext_id,
                "metadata.find",
                serde_json::to_value(req).unwrap_or_default(),
                cancel,
            )
            .await
        {
            MetadataCallStatus::Ok(v) => {
                let raw: Vec<MetadataFindHit> =
                    serde_json::from_value(v.get("hits").cloned().unwrap_or(v)).unwrap_or_default();
                MetadataCallStatus::Ok(verify_find_hits(req, raw.into_iter().take(50).collect()))
            }
            MetadataCallStatus::Unreachable(e) => MetadataCallStatus::Unreachable(e),
            MetadataCallStatus::Failed(e) => MetadataCallStatus::Failed(e),
        }
    }
    pub async fn run_metadata_fetch(
        &self,
        ext_id: &str,
        remote_id: &str,
        cancel: CancellationToken,
    ) -> MetadataCallStatus<Value> {
        match self
            .run_metadata_raw(ext_id, "metadata.fetch", json!({ "id": remote_id }), cancel)
            .await
        {
            MetadataCallStatus::Ok(mut v) => {
                if let Some(html) = v.get("description_html").and_then(Value::as_str) {
                    v["description_html"] = sanitize_description_html(html)
                        .map(Value::String)
                        .unwrap_or(Value::Null);
                }
                MetadataCallStatus::Ok(v)
            }
            other => other,
        }
    }
    pub async fn run_metadata_test(
        &self,
        ext_id: &str,
        cancel: CancellationToken,
    ) -> MetadataCallStatus<Value> {
        self.run_metadata_raw(ext_id, "metadata.test", json!({}), cancel)
            .await
    }
}

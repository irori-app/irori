//! Optional unsigned `metrics.json` (`GET /v1/metrics.json`) parsing and
//! non-mutating merge with verified catalog entries.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::types::{CatalogError, CatalogPackEntry, MAX_METRICS_BYTES, VerifiedCatalog};

/// Anonymous download and upvote counts for one catalog entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PackMetrics {
    pub downloads: u64,
    pub upvotes: u64,
}

/// Unsigned `GET /v1/metrics.json` response snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MetricsSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated_at: Option<i64>,
    #[serde(default)]
    pub packs: BTreeMap<String, PackMetrics>,
}

/// Verified catalog entry combined with optional unsigned metrics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntryWithMetrics {
    pub entry: CatalogPackEntry,
    pub metrics: PackMetrics,
}

/// Parse an unsigned `metrics.json` payload with a strict size cap.
pub fn parse_metrics_bytes(bytes: &[u8]) -> Result<MetricsSnapshot, CatalogError> {
    if bytes.len() > MAX_METRICS_BYTES {
        return Err(CatalogError::PayloadTooLarge {
            kind: "metrics.json",
            len: bytes.len(),
            max: MAX_METRICS_BYTES,
        });
    }
    serde_json::from_slice(bytes).map_err(|e| CatalogError::MalformedJson {
        kind: "metrics.json",
        detail: e.to_string(),
    })
}

/// Merge optional unsigned `metrics` into a verified catalog view without
/// mutating the signed `catalog.json` envelope or invalidating its signature.
pub fn merge_catalog_metrics(
    verified: &VerifiedCatalog,
    metrics: Option<&MetricsSnapshot>,
) -> Vec<CatalogEntryWithMetrics> {
    verified
        .payload
        .packs
        .iter()
        .map(|entry| {
            let counts = metrics
                .and_then(|m| m.packs.get(&entry.id).copied())
                .unwrap_or_default();
            CatalogEntryWithMetrics {
                entry: entry.clone(),
                metrics: counts,
            }
        })
        .collect()
}

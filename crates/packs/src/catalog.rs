//! Signed Community Catalog client (`catalog.json`, `root.json` key rotation,
//! anti-downgrade `addons_trust.json`, post-install revocations, Quick Peek
//! seed extraction, and unsigned `metrics.json` merge).

mod cache;
pub mod metrics;
mod resolver;
mod transport;
pub use transport::{rehearsal_bytes, rehearsal_enabled};
pub(crate) mod requirements;
pub mod revocation;
pub mod trust;
pub mod types;

pub use metrics::{
    CatalogEntryWithMetrics, MetricsSnapshot, PackMetrics, merge_catalog_metrics,
    parse_metrics_bytes,
};
pub use revocation::{
    InstalledAddonRef, RevocationAction, RevocationEntry, RevocationEvaluation, RevocationMatch,
    RevocationNoticePayload, RevocationSeverity, RevokedVersions, evaluate_revocations,
    find_critical_revocation, parse_revocation_entries_bytes, should_run_periodic_revocation_check,
};
pub use trust::{
    AddonsTrustState, AddonsTrustStore, check_timestamp_window, parse_catalog_envelope_bytes,
    parse_root_envelope_bytes, verify_catalog_envelope, verify_root_envelope,
};
pub use types::{
    ADDONS_TRUST_FILE_NAME, AddonKind, CATALOG_BASE_URL, CLOCK_SKEW_TOLERANCE_SECS,
    CatalogEnvelope, CatalogError, CatalogPackEntry, CatalogPayload, EnvelopeSignature,
    MAX_CATALOG_ENVELOPE_BYTES, MAX_METRICS_BYTES, MAX_ROOT_ENVELOPE_BYTES, MIN_KEY_OVERLAP_SECS,
    RootEnvelope, RootPayload, TrustedKey, VerifiedCatalog,
};

#[cfg(test)]
mod tests;

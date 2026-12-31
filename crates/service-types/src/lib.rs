//! Pure service DTOs, play-status state models, search folding helpers,
//! library sort/score/enrichment types, download queue records, and headless
//! port traits (`#![forbid(unsafe_code)]`).
//!
//! Depends only on `irori-core` and `serde` (zero `reqwest`, `rusqlite`,
//! `tokio`, `irori-depot`, or `irori-runtime`), allowing UI models and
//! services to share domain contracts while compiling in parallel.

#![forbid(unsafe_code)]

pub mod downloads;
pub mod library_types;
pub mod play_status;
pub mod ports;
pub mod search_fold;

pub use downloads::{DownloadItem, DownloadKind, DownloadState};
pub use library_types::{
    EnrichmentBucket, EnrichmentMap, GameEnrichment, LibrarySort, ScoreProvider, StoreFilter,
    enrichment_for, insert_enrichment, parse_date_time, recent_activity,
};
pub use play_status::{
    EffectiveStatus, MAX_STATUS_CHANGES, PlayStatus, PlayStatusRecord, StatusChange, StatusHistory,
};
pub use ports::{LibraryScorePort, PlayStatusPort};
pub use search_fold::fold;

//! Bounded stdio IPC codecs and helper-process supervision primitives shared
//! across Irori's isolated worker processes (`irori --galaxy-service` and
//! `irori-ext-host`).
//!
//! Zero workspace dependencies (`LAYER_1_ZERO`) so protocol crates, services,
//! and standalone helper binaries can share the same length-capped framers and
//! crash kill-switches without pulling `irori-core` or GPUI.

#![forbid(unsafe_code)]

pub mod bin_locate;
pub mod content_length_rpc;
pub mod extension_events;
pub mod extension_slot;
pub mod multiplex;
pub mod ndjson;
#[cfg(feature = "supervisor")]
pub mod supervisor;

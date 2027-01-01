//! Declarative v1 and v2 scene IR, card templates, Orbit curve math, typed
//! data-binding expressions, reactive scene state, multi-file JSONC resolution,
//! and offline TypeScript/JavaScript pack compilation via `irori-ext-host`.
//!
//! Layer 3 domain crate: zero GPUI, store, service, or network dependencies.

#![forbid(unsafe_code)]

pub mod cards;
pub mod compiler;
pub mod jsonc;
pub mod public_text;
pub mod scenes;
pub mod surfaces;
pub mod ts_strip;
pub mod v2;

/// Offline TypeScript SDK definitions shipped alongside `irori pack new --code`.
pub const IRORI_PACK_DTS: &str = include_str!("../assets/irori-pack.d.ts");

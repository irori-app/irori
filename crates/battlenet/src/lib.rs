// SPDX-License-Identifier: GPL-3.0-or-later
//! Clean-room Battle.net protocol client.
//!
//! Covers public Ribbit HTTPS version/CDN tables, CDN product configs (Windows
//! and macOS), Blizzard's public catalog (`tpr/catalogs`), web account session
//! and library endpoints (`account.battle.net`), async TACT/BLTE/CASC
//! installation/verification, cross-platform local installation discovery,
//! declarative product compatibility metadata, and opt-in on-demand BGS
//! one-time game-token exchange (`bgs`, `game_token`).
//!
//! Callers pass a [`reqwest::Client`] explicitly; this crate never builds
//! ad-hoc global HTTP clients. The `bgs` module connects to
//! `wss://{region}.actual.battle.net:1119/` only when explicitly invoked by a
//! caller with opt-in Battle.net login services enabled, and closes the socket
//! immediately after obtaining a game token (zero idle connections, zero
//! social, friends, chat, or Vivox support).

#![forbid(unsafe_code)]

pub mod account;
pub mod bgs;
pub mod catalog;
pub mod classic;
pub mod compat;
pub mod detect;
pub mod error;
pub mod game_token;
mod http;
pub mod installer;
pub mod product_config;
pub mod product_db;
pub mod ribbit;
pub mod wow;

pub use error::{Error, Result, TargetPlatform};
pub use game_token::GameToken;
pub use http::validate_content_hash;
pub use ribbit::{CdnRecord, Region, RibbitClient, SummaryRecord, VersionRecord};

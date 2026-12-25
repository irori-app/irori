// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure protocol parsers and cross-platform local CASC storage for Battle.net
//! TACT, BLTE, BPSV, and NGDP manifests.
//!
//! Adapted from clean-room TACT/BLTE/CASC format parsers (see
//! `THIRD-PARTY-NOTICES.md`), with zero networking, zero UI, and portable
//! filesystem operations across Windows, macOS, and Linux.

#![forbid(unsafe_code)]

pub mod blte;
pub mod bpsv;
pub mod config;
pub mod download;
pub mod encoding;
pub mod error;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
pub mod index;
pub mod install;
mod jenkins;
pub mod key;
mod reader;
mod salsa20;
pub mod store;
pub mod tags;

pub use error::{Error, Result};
pub use key::Key;

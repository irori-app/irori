#![forbid(unsafe_code)]

//! Ludusavi CLI client, managed installer, backup mapping and title matching,
//! prefix-aware restore planning, and pre-restore undo snapshots.

pub mod client;
pub mod custom;
pub mod install;
pub mod mapping;
pub mod names;
pub mod preview;
pub mod restore;
pub mod undo;

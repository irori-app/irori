//! Direct HTTP probing, torrent and magnet metadata parsing, optional cloud
//! debrid adapters, and on-demand `aria2c` discovery and loopback WebSocket
//! JSON-RPC for Irori web downloads.

#![forbid(unsafe_code)]

pub mod aria2;
pub mod aria2_download;
pub mod aria2_rpc;
pub mod debrid;
pub mod http_probe;
pub mod model;
pub mod torrent_meta;

#[cfg(test)]
mod aria2_resilience_tests;
#[cfg(test)]
mod tests;

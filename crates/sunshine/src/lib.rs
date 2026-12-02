#![forbid(unsafe_code)]

//! Sunshine and Apollo game-streaming host detection, TOFU-pinned HTTPS client,
//! cover image formatting, app sync planning, and stream client parsing.

pub mod client;
pub mod cover;
pub mod detect;
pub mod plan;
pub mod remote;
pub mod stream;

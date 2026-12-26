//! Declarative Theme and Layout Pack animated backdrop & game artwork streaming
//! decoder (`irori-packs`).
//!
//! Pure Layer 3 domain crate (`#![forbid(unsafe_code)]`, zero GPUI/UI deps)
//! exposing bounded, single-frame streaming GIF/WebP playback (`animated_backdrop`).

#![forbid(unsafe_code)]

pub mod animated_backdrop;

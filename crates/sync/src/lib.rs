#![forbid(unsafe_code)]
//! Multi-device sync transports (local folder, WebDAV, rclone) and generic LWW
//! hybrid-clock register primitives.

pub mod crdt;
pub mod rclone;
pub mod target;

pub use crdt::{Lww, Millis, Reg, Seen};
pub use rclone::{Rclone, Scratch};
pub use target::{Target, WebDavLogin};

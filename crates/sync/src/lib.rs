#![forbid(unsafe_code)]
//! Multi-device sync transports (local folder, WebDAV, rclone, Google Drive)
//! and generic LWW hybrid-clock register primitives.

pub mod crdt;
pub mod gdrive;
pub mod rclone;
pub mod target;

pub use crdt::{Lww, Millis, Reg, Seen};
pub use gdrive::{
    DRIVE_FILE_SCOPE, GDriveCredentials, GDriveEndpoints, GDriveOAuthApp, GDriveSignInPending,
    GoogleDrive, PersistCredentialsFn, escape_q, revoke_token,
};
pub use rclone::{Rclone, Scratch};
pub use target::{RemoteEntry, Target, WebDavLogin};

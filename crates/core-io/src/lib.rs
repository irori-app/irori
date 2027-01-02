//! Mutable I/O, filesystem guard, archive guard, HTTP/network policy,
//! subprocess execution, executable detection, crash reports, and OS utilities
//! shared across Irori's runtime, store, and service crates.

pub mod achievement_cache;
pub mod archive_guard;
pub mod crash;
pub mod display_size;
pub mod exe_detect;
pub mod flatpak;
pub mod frame_gen_meta;
pub mod fs_guard;
pub mod fs_part;
pub mod fs_watch;
pub mod gamescope_sandbox;
pub mod github_releases;
pub mod home_rename;
pub mod host;
pub mod http;
pub mod json_store;
pub mod live_file;
pub mod log_cap;
pub mod metadata_platforms;
pub mod net;
pub mod prefix_links;
pub mod process;
pub mod relocation;
pub mod session_config;
pub mod store_helpers;
pub mod windows_file;

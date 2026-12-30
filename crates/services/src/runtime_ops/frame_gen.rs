//! Frame generation status and install-kind types re-exported for shared UI
//! panels; the live probing and installation operations live in
//! `irori-services-media-tuning` so `irori-services` stays decoupled from
//! `irori-framegen`.

pub use irori_core_io::frame_gen_meta::{FrameGenInstallKind, FrameGenToolStatus};

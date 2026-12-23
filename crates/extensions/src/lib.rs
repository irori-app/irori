#![forbid(unsafe_code)]
//! Unified declarative Theme and Layout Packs, boot-sentinel safe-mode
//! recovery, declarative UI slot schema/validation, and lazy out-of-process
//! supervision of `irori-ext-host` (Steps A and B of `docs/EXTENSIONS.md`).

pub mod boot_sentinel;
pub mod ext_host;
pub mod packs;
pub mod ui_slot;

pub use boot_sentinel::{BootDecision, BootSentinel};
pub use ext_host::{ExtHostManager, ExtensionManifest, ExtensionPermissions, MediatedFetchError};
pub use packs::{
    InstalledPack, PackManifest, PackTarget, PacksService, contrast_ratio, validate_palette_pair,
};
pub use ui_slot::{
    MAX_SLOT_DEPTH, MAX_SLOT_NODES, UiSlotKind, UiSlotNode, UiSlotShelfEntry, validate_slot_tree,
};

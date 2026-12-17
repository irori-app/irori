//! Domain-aware components shared by feature crates.

mod backdrop;
mod brand;
mod capsule_tabs;
mod clip;
pub mod color_wheel;
mod cover;
mod drag;
mod empty;
mod page;
mod status;
mod store_badge;
mod store_logo;
mod system_logo;

pub use backdrop::{
    ArtBackdrop, BackdropInk, library_backdrop, library_backdrop_url, strongest_legible_weight,
};
pub use brand::{BrandMark, BrandWordmark, PROTONDB_SVG, clear_wordmark_cache, protondb_icon};
pub use capsule_tabs::{CapsuleTab, CapsuleTabs};
pub use clip::{clip_length, clip_mark, is_clip};
pub use color_wheel::{
    ColorSwatchTrigger, ColorWheel, ColorWheelLabels, ColorWheelPick, ColorWheelReset,
    ColorWheelSwatch,
};
pub use cover::{
    ArtImage, GameCover, art_arrival, art_image, art_image_cover, art_img, art_img_cover,
    art_img_path, art_is_fresh, art_is_fresh_cover, art_loading, art_missing, cover_art_for,
    cover_radius, missing_art_fill, physical_width, program_icon_cover, program_icon_img,
};
pub use drag::DraggedItem;
pub use empty::EmptyState;
pub use page::{PageHeader, SectionTitle};
pub use status::{ProgressSummary, progress_text};
pub use store_badge::{BadgeMark, BadgeRow, MAX_BADGES, StoreBadge, badge_row};
pub use store_logo::{StoreLogo, runner_icon};
pub use system_logo::{SystemLogo, clear_system_logo_cache};

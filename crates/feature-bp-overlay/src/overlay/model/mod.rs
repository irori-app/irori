//! Re-exports the shared achievement toast model and queue from
//! `irori-ui-dialogs` so live in-game notices, the overlay drawer, and
//! Settings preview share a single source of truth.

pub use irori_ui_dialogs::achievement_toast::{Toast, ToastQueue as Toasts};

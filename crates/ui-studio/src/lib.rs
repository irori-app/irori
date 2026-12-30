#![forbid(unsafe_code)]
//! Embedded authoring UI. The shell wires the public entry points through
//! Addons. No editor instance, background task or project exists until opened.
pub mod appearance;
pub mod cards;
pub mod labels;
pub mod orbit;
pub mod palette;
pub use irori_ui_widgets::widgets;

#[cfg(test)]
mod tests;

use irori_ui_dialogs::authoring as host;

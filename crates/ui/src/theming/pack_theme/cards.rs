//! Virtualized hosts contribute only geometry. Studio never creates another
//! Library view, calls a store, or reads artwork from the user's games.
use gpui_kit::Global;
pub use irori_packs::scenes::cards::{CardRow, density};
use irori_packs::{scenes::geometry::Plan, surfaces::Template};
use irori_settings_schema::{UiPrefs, settings::Density};

/// Registered at feature initialization. Callbacks take immutable presentation
/// values, with no window, App or route handle that could trigger navigation.
pub struct DesktopCards(pub fn(Density, f32, &UiPrefs) -> Option<CardRow>);
impl Global for DesktopCards {}

pub struct ScreenCards(
    pub fn(&irori_packs::BpCoverStyle, Template, &Plan<'_>, f32, f32) -> Option<CardRow>,
);
impl Global for ScreenCards {}

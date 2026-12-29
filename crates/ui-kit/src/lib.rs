//! Pure, backend-free GPUI design-system primitives shared across Irori.
//!
//! This crate depends strictly on `gpui-kit` with zero workspace, async,
//! network, or domain dependencies. `irori-ui` re-exports its public surface
//! so feature crates keep using `irori_ui::*` paths without breaking changes.

use gpui_kit::{App, Global};

pub mod components;
pub mod controller_hint;
pub mod ext_collections;
pub mod focus_zones;
pub mod layout_rows;
pub mod middle_scroll;
pub mod motion;
pub mod native;
pub mod paint_layer;
pub mod panel_deck;
pub mod pointer_activity;
pub mod popovers;
pub mod style;
pub mod surface;
pub mod toast;
pub mod tooltip;
pub mod treemap;

/// Host-supplied predicate reporting whether reduced transparency is active.
///
/// Installed once by `irori-ui` during theme initialization; defaults to
/// `false` in standalone contexts (such as headless unit tests).
struct ReduceTransparencyProvider(fn(&App) -> bool);

impl Global for ReduceTransparencyProvider {}

/// Register the predicate queried by [`reduce_transparency`].
pub fn set_reduce_transparency_provider(provider: fn(&App) -> bool, cx: &mut App) {
    cx.set_global(ReduceTransparencyProvider(provider));
}

/// Whether the host asked to reduce translucency on floating surfaces and
/// tooltips.
pub fn reduce_transparency(cx: &App) -> bool {
    cx.try_global::<ReduceTransparencyProvider>()
        .is_some_and(|provider| (provider.0)(cx))
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::{reduce_transparency, set_reduce_transparency_provider};

    fn always_solid(_: &gpui_kit::App) -> bool {
        true
    }

    #[gpui_kit::test]
    fn reduce_transparency_defaults_false_and_honors_provider(cx: &mut TestAppContext) {
        cx.read(|cx| assert!(!reduce_transparency(cx)));
        cx.update(|cx| set_reduce_transparency_provider(always_solid, cx));
        cx.read(|cx| assert!(reduce_transparency(cx)));
    }
}

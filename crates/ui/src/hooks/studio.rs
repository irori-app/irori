//! Optional Theme Studio hooks installed by `crates/feature-studio` when the
//! `feature-studio` Cargo feature is enabled. Keeps `irori-extensions-ui` and
//! `irori-ui-widgets` completely decoupled from visual authoring UI.

use std::any::Any;
use std::sync::Arc;

use anyhow::Result;
use gpui_kit::{AnyElement, AnyView, App, Global, Window};
use irori_settings_schema::settings::ThemeProfile;

/// Proposed freshly validated Studio pack copy passed to the profile mixer.
#[derive(Clone, Debug)]
pub struct StudioCopy {
    pub id: String,
    pub screen: Option<&'static str>,
    pub layout: bool,
    pub motion: bool,
}

type PreparedBox = Box<dyn Any + Send>;
type ComparePrepareFn = Arc<
    dyn Fn(ThemeProfile, ThemeProfile, &App) -> Box<dyn FnOnce() -> Result<PreparedBox> + Send>
        + Send
        + Sync,
>;
type CompareMountFn = Arc<dyn Fn(PreparedBox, &mut Window, &mut App) -> AnyView + Send + Sync>;

/// Optional visual authoring hooks installed by `crates/feature-studio`.
/// When absent (e.g. builds with `--no-default-features`), Studio buttons stay
/// hidden and all installed themes continue rendering via `irori-ui-widgets`.
#[derive(Clone, Default)]
pub struct StudioHooks {
    pub open_studio: Option<fn(&mut Window, &mut App)>,
    pub open_gallery: Option<fn(&mut Window, &mut App)>,
    pub open_widget_editor: Option<fn(&mut Window, &mut App)>,
    pub appearance_buttons: Option<fn(&App) -> AnyElement>,
    pub compare_prepare: Option<ComparePrepareFn>,
    pub compare_mount: Option<CompareMountFn>,
}

impl Global for StudioHooks {}

/// Return the installed Studio hook bundle when `crates/feature-studio` is active.
pub fn hooks(cx: &App) -> Option<StudioHooks> {
    cx.try_global::<StudioHooks>().cloned()
}

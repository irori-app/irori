//! Feature-owned screen declarations. The application installs static metadata
//! during feature init. Opening the Studio is never required to apply a theme.
use std::any::TypeId;
use std::collections::HashSet;

use gpui_kit::{App, Global};

pub use irori_packs::surfaces::{
    Destination, Host, Policy, Protection, Registry, Surface, Template,
};

#[derive(Default)]
struct Installed {
    screens: Registry,
    providers: HashSet<TypeId>,
}

impl Global for Installed {}

/// Feature initialization may run more than once for the same App. Conflicting
/// providers fail closed without replacing any previously installed policies.
pub fn register<D: Destination + 'static>(cx: &mut App) {
    if !cx.has_global::<Installed>() {
        cx.set_global(Installed::default());
    }
    let installed = cx.global_mut::<Installed>();
    if installed.providers.insert(TypeId::of::<D>())
        && let Err(error) = installed.screens.register(D::SURFACES)
    {
        tracing::error!(provider = std::any::type_name::<D>(), %error, "theme screen registration failed");
    }
}

pub fn screens(cx: &App) -> Option<&Registry> {
    cx.try_global::<Installed>()
        .map(|installed| &installed.screens)
}

/// Always require the window's native role, including for fallback popups.
/// The wrapper never queries a theme to decide whether a window may open.
pub fn open<V: gpui_kit::Render>(
    role: Host,
    options: gpui_kit::WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut gpui_kit::Window, &mut App) -> gpui_kit::Entity<V>,
) -> anyhow::Result<(gpui_kit::AnyWindowHandle, gpui_kit::Entity<V>)> {
    tracing::trace!(surface = role.theme_surface().id, "opening native window");
    gpui_kit::open_window(options, cx, build)
}

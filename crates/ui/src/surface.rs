//! Elevated tonal surfaces, glass panels, hairline dividers, and rounded
//! interactive primitives shared across Irori's desktop and overlay screens.
//!
//! Surfaces distinguish themselves through tonal contrast, whisper-quiet alpha
//! hairlines, and soft elevation shadows instead of heavy solid borders around
//! every box.

use std::path::Path;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, BoxShadow, Div, ElementId, Entity, Global, Hsla, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Pixels, Rems, Stateful,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, img, point, px, rems,
};

use crate::art::LruImageCache;
use crate::style::{ICON_CONTRAST, legible};
use crate::theme::reduce_transparency;

/// Active ambient blurred backdrop file for the current page, published by
/// [`crate::components::ArtBackdrop`] so floating glass panels can echo the
/// page's artwork without re-blurring on the UI thread.
#[derive(Default)]
struct ActiveBackdrop(Option<Arc<Path>>);

impl Global for ActiveBackdrop {}

/// Top-left corner radius of the desktop shell's main content pane (`Some`
/// while the sidebar is visible), so full-bleed backdrops and sticky top
/// headers clip cleanly to the shell's rounded corner instead of leaking a
/// square 90-degree corner behind the border curve.
#[derive(Default)]
struct ContentTopLeftRadius(Option<Rems>);

impl Global for ContentTopLeftRadius {}

/// Bounded LRU cache backing [`glass_panel`] backdrops so popovers, menus, and
/// dialogs rendered outside `AppShell` never fall through to `App::loading_assets`.
struct GlassBackdropCache(Entity<LruImageCache>);

impl Global for GlassBackdropCache {}

/// Install the bounded image cache shared by [`glass_panel`] and
/// [`crate::components::ArtBackdrop`].
pub(crate) fn install(cx: &mut App) {
    let cache = LruImageCache::new(2, cx);
    cx.set_global(GlassBackdropCache(cache));
}

/// Shared bounded cache for pre-blurred ambient backdrops so page backdrops
/// and floating glass surfaces never decode duplicate copies.
pub fn backdrop_cache(cx: &App) -> Option<Entity<LruImageCache>> {
    cx.try_global::<GlassBackdropCache>().map(|c| c.0.clone())
}

/// Drop the cached glass backdrop images (e.g. when hiding to the tray).
pub fn clear_backdrop_cache(cx: &mut App) {
    set_backdrop_path(None, cx);
    if let Some(cache) = cx.try_global::<GlassBackdropCache>().map(|c| c.0.clone()) {
        cache.update(cx, |c, cx| c.clear(None, cx));
    }
}

/// Drop the cached glass backdrop images and evict their textures from `window`.
pub fn clear_backdrop_cache_in(window: &mut gpui_kit::Window, cx: &mut App) {
    set_backdrop_path(None, cx);
    if let Some(cache) = cx.try_global::<GlassBackdropCache>().map(|c| c.0.clone()) {
        cache.update(cx, |c, cx| c.clear(Some(window), cx));
    }
}

/// Publish the current page's pre-blurred ambient backdrop path for floating
/// glass panels. Passing `None` clears it.
pub fn set_backdrop_path(path: Option<Arc<Path>>, cx: &mut App) {
    if let Some(current) = cx.try_global::<ActiveBackdrop>()
        && current.0.as_deref() == path.as_deref()
    {
        return;
    }
    cx.set_global(ActiveBackdrop(path));
}

/// The current page's pre-blurred ambient backdrop path, if any.
pub fn backdrop_path(cx: &App) -> Option<Arc<Path>> {
    if reduce_transparency(cx) {
        return None;
    }
    cx.try_global::<ActiveBackdrop>().and_then(|b| b.0.clone())
}

/// Publish the main content pane's top-left corner radius (`Some` while the
/// sidebar is visible and the content pane rounds its top-left corner).
pub fn set_content_top_left_radius(radius: Option<Rems>, cx: &mut App) {
    if cx
        .try_global::<ContentTopLeftRadius>()
        .is_some_and(|current| current.0 == radius)
    {
        return;
    }
    cx.set_global(ContentTopLeftRadius(radius));
}

/// The main content pane's top-left corner radius, if the shell rounds it.
pub fn content_top_left_radius(cx: &App) -> Option<Rems> {
    cx.try_global::<ContentTopLeftRadius>().and_then(|c| c.0)
}

/// Whisper-quiet 1 px hairline color derived from the active theme's ink.
pub fn hairline_color(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.07 } else { 0.09 };
    theme.foreground.opacity(alpha)
}

/// Slightly stronger hairline for floating panels, popovers, and menus.
pub fn hairline_strong(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.12 } else { 0.14 };
    theme.foreground.opacity(alpha)
}

/// 1 px top specular rim highlight for floating glass surfaces.
pub fn specular_color(cx: &App) -> Hsla {
    let theme = cx.theme();
    if theme.mode.is_dark() {
        theme.foreground.opacity(0.11)
    } else {
        theme.background.opacity(0.85)
    }
}

/// Translucent neutral hover wash for squircle buttons, menu rows, and list
/// items.
pub fn hover_wash(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.08 } else { 0.06 };
    theme.foreground.opacity(alpha)
}

/// Pressed-state wash slightly stronger than [`hover_wash`].
pub fn active_wash(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.13 } else { 0.10 };
    theme.foreground.opacity(alpha)
}

/// Horizontal 1 px hairline divider inside a card or menu.
pub fn hairline(cx: &App) -> Div {
    div().w_full().h(px(1.)).bg(hairline_color(cx))
}

/// Vertical 1 px hairline divider separating cells inside a strip.
pub fn hairline_vertical(cx: &App) -> Div {
    div().w(px(1.)).h_full().bg(hairline_color(cx))
}

/// Soft elevation shadow for floating panels, drawers, palettes, and menus.
pub fn elevation_shadow(cx: &App) -> Vec<BoxShadow> {
    let dark = cx.theme().mode.is_dark();
    let shadow_ink = if dark {
        cx.theme().background.opacity(0.68)
    } else {
        cx.theme().foreground.opacity(0.16)
    };
    let close_ink = if dark {
        cx.theme().background.opacity(0.42)
    } else {
        cx.theme().foreground.opacity(0.08)
    };
    vec![
        BoxShadow {
            color: shadow_ink,
            offset: point(px(0.), px(16.)),
            blur_radius: px(42.),
            spread_radius: px(-6.),
            inset: false,
        },
        BoxShadow {
            color: close_ink,
            offset: point(px(0.), px(4.)),
            blur_radius: px(12.),
            spread_radius: px(0.),
            inset: false,
        },
    ]
}

/// Unpadded tonal surface card for grouped rows, KPI strips, and inspectors.
pub fn surface_box(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .rounded(theme.radius_lg)
        .bg(theme.secondary)
        .border_1()
        .border_color(hairline_color(cx))
}

/// Padded tonal surface column (`p_4`, `gap_3`) replacing hard-bordered boxes.
pub fn surface(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .p_4()
        .gap_3()
        .rounded(theme.radius_lg)
        .bg(theme.secondary)
        .border_1()
        .border_color(hairline_color(cx))
}

/// Subtle recessed surface for nested rows or code/log blocks inside a surface
/// without adding a second heavy card border.
pub fn surface_inset(cx: &App) -> Div {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.45 } else { 0.60 };
    div()
        .rounded(theme.radius)
        .bg(theme.muted.opacity(alpha))
        .border_1()
        .border_color(hairline_color(cx))
}

/// Floating elevated glass panel (drawers, palettes, popovers, and sheets) with
/// subtle pre-blurred ambient backdrop tint, soft elevation shadow, and a 1 px
/// specular rim highlight along its top edge.
pub fn glass_panel(radius: Pixels, cx: &App) -> Div {
    let theme = cx.theme();
    let solid = reduce_transparency(cx);
    let art = (!solid).then(|| backdrop_path(cx)).flatten();
    let fill_alpha = if solid || art.is_none() {
        0.96
    } else if theme.mode.is_dark() {
        0.86
    } else {
        0.90
    };
    let art_opacity = if theme.mode.is_dark() { 0.22 } else { 0.10 };
    let border = hairline_strong(cx);
    let spec = specular_color(cx);
    let fill = theme.popover.opacity(fill_alpha);

    let backdrop_cache = cx.try_global::<GlassBackdropCache>().map(|c| c.0.clone());

    div()
        .relative()
        .overflow_hidden()
        .rounded(radius)
        .border_1()
        .border_color(border)
        .bg(fill)
        .shadow(elevation_shadow(cx))
        .when_some(art, |el, path| {
            let mut image = img(path)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(radius)
                .object_fit(ObjectFit::Cover)
                .opacity(art_opacity);
            if let Some(cache) = backdrop_cache {
                image = image.image_cache(&cache);
            }
            el.child(image).child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(radius)
                    .bg(fill),
            )
        })
        .child(
            div()
                .absolute()
                .top_0()
                .left(radius)
                .right(radius)
                .h(px(1.))
                .bg(spec),
        )
}

/// Floating glass container tailored for context menus and dropdowns.
pub fn glass_menu_surface(cx: &App) -> Div {
    glass_panel(cx.theme().radius_lg, cx).p_1p5()
}

/// Frosted glass popover container matching Library Display, Filters, and Edit tabs
/// popovers. Use with `Popover::new(...).appearance(false)`.
pub fn popover_frame(content: impl IntoElement, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let is_dark = theme.mode.is_dark();
    let solid = reduce_transparency(cx);
    let glass_bg = if solid {
        theme.popover
    } else {
        theme.popover.opacity(if is_dark { 0.95 } else { 0.98 })
    };
    let specular = specular_color(cx);
    v_flex()
        .relative()
        .overflow_hidden()
        .p_3()
        .rounded(rems(0.9))
        .bg(glass_bg)
        .text_color(theme.popover_foreground)
        .border_1()
        .border_color(hairline_strong(cx))
        .shadow(elevation_shadow(cx))
        .child(
            div()
                .absolute()
                .top_0()
                .left(rems(0.85))
                .right(rems(0.85))
                .h(px(1.))
                .bg(specular),
        )
        .child(content)
        .into_any_element()
}

/// Circular colored icon halo (`tone.opacity(0.16)` circle + contrast-checked icon)
/// shared by toasts, tour balloons, popovers, and status banners.
pub fn icon_halo(icon: IconName, tone: Hsla, diameter: Rems, cx: &App) -> Div {
    let theme = cx.theme();
    let fg = legible(tone, &[theme.popover, theme.secondary], ICON_CONTRAST, cx);
    let icon_size = diameter * 0.52;
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(diameter)
        .rounded_full()
        .bg(tone.opacity(0.16))
        .child(Icon::new(icon).size(icon_size).text_color(fg))
}

/// Compact rounded squircle icon button with a translucent hover wash.
pub fn squircle_button(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    let hover = hover_wash(cx);
    let active = active_wash(cx);
    let fg = cx.theme().foreground;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(rems(1.8))
        .rounded(rems(0.55))
        .text_color(cx.theme().muted_foreground)
        .cursor_pointer()
        .hover(move |s| s.bg(hover).text_color(fg))
        .active(move |s| s.bg(active).text_color(fg))
}

#[cfg(test)]
mod tests {
    use super::ActiveBackdrop;

    #[test]
    fn active_backdrop_defaults_empty() {
        assert!(ActiveBackdrop::default().0.is_none());
    }
}

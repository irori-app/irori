//! Elevated tonal surfaces, hairline dividers, popover frames, and rounded
//! interactive primitives shared across Irori's desktop and overlay screens.
//!
//! Art-backdrop-backed glass panels (`glass_panel`, `glass_menu_surface`,
//! backdrop path/cache globals) stay in `irori-ui::surface`, which re-exports
//! everything from this module.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, v_flex};
use gpui_kit::{
    AnyElement, App, BoxShadow, Div, ElementId, Global, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Rems, Stateful, StatefulInteractiveElement as _, Styled as _, div, point,
    px, rems,
};

use crate::reduce_transparency;
use crate::style::{ICON_CONTRAST, legible};

/// Top-left corner radius of the desktop shell's main content pane (`Some`
/// while the sidebar is visible), so full-bleed backdrops and sticky top
/// headers clip cleanly to the shell's rounded corner instead of leaking a
/// square 90-degree corner behind the border curve.
#[derive(Default)]
struct ContentTopLeftRadius(Option<Rems>);

impl Global for ContentTopLeftRadius {}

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

/// Subtle recessed fill color matching [`surface_inset`].
pub fn inset_bg(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.45 } else { 0.60 };
    theme.muted.opacity(alpha)
}

/// Subtle recessed surface for nested rows or code/log blocks inside a surface
/// without adding a second heavy card border.
pub fn surface_inset(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .rounded(theme.radius)
        .bg(inset_bg(cx))
        .border_1()
        .border_color(hairline_color(cx))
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

/// A resolved collection or system shelf icon: either a Lucide glyph or one of
/// the 67 bundled 24x24 monochrome console icons (`icons/consoles/<id>.svg`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CategoryIcon {
    Lucide(IconName),
    System(&'static str),
}

impl CategoryIcon {
    /// Convert into a renderable GPUI [`Icon`] that honors `.xsmall()`,
    /// `.small()`, `.size(...)`, and `.text_color(...)`.
    pub fn into_icon(self) -> Icon {
        match self {
            Self::Lucide(name) => Icon::new(name),
            Self::System(id) => Icon::empty().path(format!("icons/consoles/{id}.svg")),
        }
    }
}

impl From<CategoryIcon> for Icon {
    fn from(value: CategoryIcon) -> Self {
        value.into_icon()
    }
}

impl From<IconName> for CategoryIcon {
    fn from(value: IconName) -> Self {
        Self::Lucide(value)
    }
}

/// Circular colored icon halo (`tone.opacity(0.16)` circle + contrast-checked icon)
/// shared by toasts, tour balloons, popovers, and status banners.
pub fn icon_halo(icon: IconName, tone: Hsla, diameter: Rems, cx: &App) -> Div {
    icon_halo_for(Icon::new(icon), tone, diameter, cx)
}

/// Circular colored icon halo accepting any [`Icon`] (Lucide, store mark, or console icon).
pub fn icon_halo_for(icon: Icon, tone: Hsla, diameter: Rems, cx: &App) -> Div {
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
        .child(icon.size(icon_size).text_color(fg))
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

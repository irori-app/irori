//! Irori's visual vocabulary on top of the theme.
//!
//! Pure helpers live in [`irori_ui_kit::style`] and are re-exported here;
//! `SidebarPalette` (depends on [`crate::glass`]) and `reduce_motion` (depends
//! on [`mod@crate::models`]) stay in `irori-ui`.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla};

pub use irori_ui_kit::style::*;

use crate::models;

/// The sidebar's row colours, held readable on what the rows sit on: the
/// sidebar, or the highlight of a selected or hovered row, at the current
/// glass (where the desktop behind could be anything).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidebarPalette {
    /// Fill of the selected row and of a hovered one.
    pub highlight: Hsla,
    /// Label of an idle row.
    pub text: Hsla,
    /// Icon of an idle row, which stays while it is hovered.
    pub icon: Hsla,
    /// Small headings ("RECENT").
    pub caption: Hsla,
    /// Label of the selected or hovered row.
    pub selected_text: Hsla,
    /// Icon and marker of the selected row.
    pub selected_icon: Hsla,
}

impl SidebarPalette {
    pub fn new(cx: &App) -> Self {
        let theme = cx.theme();
        let idle = crate::glass::chrome_surfaces(&[theme.sidebar], cx);
        let lit = crate::glass::chrome_surfaces(&[theme.sidebar, theme.sidebar_accent], cx);
        let both = [idle[0], idle[1], lit[0], lit[1]];
        Self {
            highlight: crate::glass::chrome(theme.sidebar_accent, cx),
            text: legible(theme.sidebar_foreground, &idle, TEXT_CONTRAST, cx),
            icon: legible(theme.muted_foreground, &both, ICON_CONTRAST, cx),
            caption: legible(theme.muted_foreground, &idle, TEXT_CONTRAST, cx),
            selected_text: legible(theme.sidebar_accent_foreground, &lit, TEXT_CONTRAST, cx),
            selected_icon: legible(theme.sidebar_primary, &lit, ICON_CONTRAST, cx),
        }
    }
}

/// Whether the user asked for less motion (Settings -> Appearance -> Motion).
/// Animations and pulsing placeholders hold still when this is set.
pub fn reduce_motion(cx: &App) -> bool {
    let app = &models(cx).settings.read(cx).app;
    app.ui.reduce_motion || app.disable_animations
}

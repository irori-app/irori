//! Desktop artwork preferences for the current library tab.
use super::LibraryView;
use crate::{grid, layouts, views::TabViewPrefs};
use gpui_kit::Context;
use irori_settings_schema::{CoverShape, FocusSidebarMode, IconStyle, LibraryLayout, UiPrefs};
pub(super) use irori_ui_dialogs::library_icon::card_artwork;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct IconPrefs {
    pub grid_icons: bool,
    pub list_icons: bool,
    pub grid_icon_style: IconStyle,
    pub focus_icon_style: IconStyle,
}

impl IconPrefs {
    pub(super) fn resolve(p: &TabViewPrefs, u: &UiPrefs) -> Self {
        Self {
            grid_icons: p.grid_icons.unwrap_or(u.grid_icons),
            list_icons: p.list_icons.unwrap_or(u.list_icons),
            grid_icon_style: p.grid_icon_style.unwrap_or(u.grid_icon_style),
            focus_icon_style: p.focus_icon_style.unwrap_or(u.focus_icon_style),
        }
    }
}

impl LibraryView {
    pub(super) fn icon_style(&self) -> Option<IconStyle> {
        match self.layout {
            LibraryLayout::Grid if self.icons.grid_icons => Some(self.icons.grid_icon_style),
            LibraryLayout::Focus if self.focus_sidebar_mode == FocusSidebarMode::Icons => {
                Some(self.icons.focus_icon_style)
            }
            _ => None,
        }
    }

    pub(super) fn sidebar_tile(&self) -> f32 {
        if self.focus_sidebar_mode == FocusSidebarMode::Icons {
            grid::icon_side(self.icons.focus_icon_style.size)
        } else {
            layouts::focus_tile_rem(self.focus_cover_size)
        }
    }

    /// Switch cover shape for the active tab (or globally when no tab is active).
    pub(crate) fn set_cover_shape(&mut self, shape: CoverShape, cx: &mut Context<Self>) {
        if self.cover_shape == shape && !self.icons.grid_icons {
            return;
        }
        self.icons.grid_icons = false;
        self.scroll_to_focused();
        self.cover_shape = shape;
        self.save_tab_or_global(
            |p| {
                p.cover_shape = Some(shape);
                p.grid_icons = Some(false);
            },
            move |ui| {
                ui.cover_shape = shape;
                ui.grid_icons = false;
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn enable_grid_icons(&mut self, cx: &mut Context<Self>) {
        self.icons.grid_icons = true;
        self.shape_timer = None;
        self.shape_preview = None;
        self.cancel_compat();
        self.save_tab_or_global(|p| p.grid_icons = Some(true), |u| u.grid_icons = true, cx);
        self.scroll_to_focused();
        cx.notify();
    }

    pub(super) fn set_list_icons(&mut self, value: bool, cx: &mut Context<Self>) {
        self.icons.list_icons = value;
        self.save_tab_or_global(
            |p| p.list_icons = Some(value),
            move |u| u.list_icons = value,
            cx,
        );
        cx.notify();
    }

    pub(super) fn set_icon_style(&mut self, focus: bool, style: IconStyle, cx: &mut Context<Self>) {
        if focus {
            self.icons.focus_icon_style = style;
            self.save_tab_or_global(
                |p| p.focus_icon_style = Some(style),
                move |u| u.focus_icon_style = style,
                cx,
            );
        } else {
            self.icons.grid_icon_style = style;
            self.save_tab_or_global(
                |p| p.grid_icon_style = Some(style),
                move |u| u.grid_icon_style = style,
                cx,
            );
        }
        self.scroll_to_focused();
        cx.notify();
    }
}

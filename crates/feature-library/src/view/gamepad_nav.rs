//! Desktop controller 2D navigation for [`LibraryView`]: horizontal band
//! stepping, vertical band jumping, Focus/Drawer three-column focus zones, and
//! `LB` / `RB` view-tab cycling.

use gpui_kit::{
    AnyElement, Context, FocusHandle, InteractiveElement as _, IntoElement as _, KeyDownEvent,
    ParentElement as _, ScrollStrategy, Styled as _, Window, div,
};
use irori_settings_schema::settings::LibraryLayout;
use irori_ui::focus_zones::{self, ZoneSlot};
use irori_ui::models;

use super::LibraryView;
use crate::chips;
use crate::views::{self, TabKey};

/// Vertical navigation bands inside the Library screen, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(super) enum Band {
    SteamHint = 0,
    Header = 1,
    TopRow = 2,
    Tabs = 3,
    Toolbar = 4,
    Grid = 5,
    Bulk = 6,
}

/// Container focus handles for Library's horizontal bands and side panels.
pub(super) struct LibraryNavFocus {
    bands: [FocusHandle; 7],
    pub side_panel: FocusHandle,
}

impl LibraryNavFocus {
    pub(super) fn new(cx: &mut Context<LibraryView>) -> Self {
        Self {
            bands: std::array::from_fn(|_| cx.focus_handle()),
            side_panel: cx.focus_handle(),
        }
    }
    pub(super) fn band(&self, band: Band) -> &FocusHandle {
        &self.bands[band as usize]
    }
}

impl LibraryView {
    pub(super) fn wrap_empty_body(&self, body: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .track_focus(self.nav_focus.band(Band::Grid))
            .on_key_down(cx.listener(|this, e, w, cx| this.on_band_key_down(Band::Grid, e, w, cx)))
            .child(body)
            .into_any_element()
    }

    pub(super) fn any_popover_open(&self) -> bool {
        self.filters_open || self.look_open || self.search_help_open
    }

    pub(super) fn has_side_panel(&self) -> bool {
        self.layout == LibraryLayout::Focus
            || (self.layout == LibraryLayout::Grid && self.panels.drawer_open)
    }

    pub(super) fn register_focus_zones(&self, window: &Window, cx: &mut Context<Self>) {
        if !focus_zones::has_zones(window, cx) {
            return;
        }
        let slot = if self.has_side_panel() {
            focus_zones::register_zone(ZoneSlot::SubNav, &self.focus_handle, window, cx);
            focus_zones::register_zone(ZoneSlot::Content, &self.nav_focus.side_panel, window, cx);
            ZoneSlot::SubNav
        } else {
            ZoneSlot::Content
        };
        if !self.frame.games.is_empty() {
            focus_zones::register_default_focus(slot, &self.grid_focus, window, cx);
        }
    }

    fn select_first_if_unfocused(&mut self, cx: &mut Context<Self>) -> bool {
        if self.focused_in_view().is_some() {
            return false;
        }
        let Some(first) = self.frame.games.first() else {
            return false;
        };
        let id = first.id();
        self.check_shortcut(&id, cx);
        self.focused = Some(id);
        self.focused_ix = Some(0);
        true
    }

    pub(super) fn ensure_grid_selection(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.grid_focus.is_focused(window) && focus_zones::has_zones(window, cx) {
            self.select_first_if_unfocused(cx);
        }
    }

    fn vertical_bands(&self, cx: &Context<Self>) -> Vec<Band> {
        let mut bands = Vec::new();
        if irori_ui::hooks::steam_library_hint_shown(cx) {
            bands.push(Band::SteamHint);
        }
        if self.has_separate_header_band() {
            bands.push(Band::Header);
        }
        if self.frame.toolbar_in_list
            && self.frame.top.is_some()
            && !self.ui_prefs.library_top_collapsed
        {
            bands.push(Band::TopRow);
        }
        if self.ui_prefs.library_quick_controls {
            bands.push(Band::Tabs);
        }
        bands.extend([Band::Toolbar, Band::Grid]);
        if self.selection.is_active() {
            bands.push(Band::Bulk);
        }
        bands
    }

    fn focus_band(&mut self, band: Band, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let handle = self.nav_focus.band(band).clone();
        match band {
            Band::Header if self.frame.toolbar_in_list => {
                if focus_zones::focus_first_in_container(&handle, window, cx) {
                    self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    return true;
                }
                self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                window.defer(cx, move |w, cx| {
                    focus_zones::focus_first_in_container(&handle, w, cx);
                });
                cx.notify();
                true
            }
            Band::TopRow => {
                if focus_zones::focus_first_in_container(&handle, window, cx) {
                    self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    return true;
                }
                if !matches!(self.frame.top.as_ref(), Some((_, g)) if !g.is_empty()) {
                    return false;
                }
                self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                let header = self.nav_focus.band(Band::Header).clone();
                window.defer(cx, move |w, cx| {
                    if !focus_zones::focus_first_in_container(&handle, w, cx) {
                        focus_zones::focus_first_in_container(&header, w, cx);
                    }
                });
                cx.notify();
                true
            }
            Band::Grid if !self.frame.games.is_empty() => {
                self.grid_focus.focus(window, cx);
                if self.select_first_if_unfocused(cx) {
                    self.show_focused(true, window, cx);
                }
                if let Some(ix) = self.focused.as_ref().and_then(|id| self.games.position(id))
                    && let Some(item) = self.item_of_game(ix)
                {
                    self.reveal_item(item);
                }
                cx.notify();
                true
            }
            _ => focus_zones::focus_first_in_container(&handle, window, cx),
        }
    }

    pub(super) fn step_band(
        &mut self,
        from: Band,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let bands = self.vertical_bands(cx);
        let Some(pos) = bands.iter().position(|&b| b == from) else {
            return false;
        };
        if down {
            bands[pos + 1..]
                .iter()
                .any(|&b| self.focus_band(b, window, cx))
        } else {
            bands[..pos]
                .iter()
                .rev()
                .any(|&b| self.focus_band(b, window, cx))
        }
    }

    pub(super) fn on_band_key_down(
        &mut self,
        band: Band,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers.modified() || self.any_popover_open() {
            return;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "left" | "right" => {
                let row = self.nav_focus.band(band).clone();
                let to_drawer = band == Band::TopRow
                    && self.layout == LibraryLayout::Grid
                    && self.panels.drawer_open;
                if focus_zones::handle_row_arrow(key, &row, to_drawer, window, cx) {
                    cx.stop_propagation();
                }
            }
            "up" | "down" => {
                self.step_band(band, key == "down", window, cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    pub(super) fn step_view_tab(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ui_prefs.library_quick_controls {
            return;
        }
        let saved = views::saved_views(cx).read(cx).views().clone();
        let user = models(cx).library.read(cx).user.clone();
        let col_tabs = views::all_collection_tabs(&user);
        let filter = self.filters.read(cx).filter().clone();
        let include_emulated = self.has_emulated_tab(&filter);
        let tabs: Vec<TabKey> = saved
            .visible_tabs_with_emulated(&col_tabs, include_emulated)
            .into_iter()
            .filter(|tab| match tab {
                TabKey::Collection(id) => user.smart_categories.contains_key(id),
                TabKey::ManualCollection(name) => user.categories.contains_key(name),
                TabKey::View(_) => false,
                _ => true,
            })
            .collect();
        let layout = &self.ui_prefs.library_toolbar;
        let tabs = if layout.is_empty() {
            tabs
        } else {
            use irori_settings_schema::settings::LibraryControl;
            let controls = tabs
                .into_iter()
                .map(|k| (LibraryControl::Tab(k.clone()), k))
                .collect();
            layout
                .arrange(controls)
                .into_iter()
                .map(|(_, key)| key)
                .collect()
        };
        if tabs.len() <= 1 {
            return;
        }
        let active =
            chips::active_tab_for_collections(&filter, self.active_tab.as_ref(), &col_tabs);
        let idx = active
            .as_ref()
            .and_then(|c| tabs.iter().position(|t| t == c))
            .unwrap_or(0);
        let next = (idx + if delta >= 0 { 1 } else { tabs.len() - 1 }) % tabs.len();
        if let Some(tab) = tabs.get(next).cloned() {
            self.apply_tab(tab, Some(window), cx);
        }
    }
}

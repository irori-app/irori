//! Dock around the real, measured virtual viewport. Do not modify tab settings,
//! preload any covers or install a second set of keyboard and drag handlers.
use super::*;

use irori_ui::pack_theme::{
    scene,
    scenes::{Dock, Kind, Style},
};

impl LibraryView {
    pub(super) fn composition(&self, window: &Window, cx: &App) -> Style {
        if self.layout == LibraryLayout::Focus || self.panels.drawer_open {
            return Style::default();
        }
        scene::desktop("desktop.library", cx)
            .and_then(|(s, p)| s.native_style(p, Kind::Cards, scene::facts(window)))
            .unwrap_or_default()
    }

    pub(super) fn arrange_library(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        use irori_settings_schema::settings::widgets::Recipe::Classic;
        let dashboard = scene::dashboard(cx);
        self.board.orbit_game = None;
        if dashboard
            .as_ref()
            .is_none_or(|p| p.desk.shelf.recipe == Classic)
        {
            self.shelf = None;
        }
        let Some(panel) = dashboard.filter(|_| {
            self.layout != LibraryLayout::Focus
                && !self.panels.drawer_open
                && self.filters.read(cx).filter().query.trim().is_empty()
        }) else {
            return self.widget_sections(window, cx);
        };
        if panel.desk.shelf.recipe != Classic
            && self.layout == LibraryLayout::Grid
            && !self.widget_home
            && let Some(draw) = irori_ui::hooks::addons::hook(cx, |h| h.library_shelf)
        {
            let header = self.render_header(true, window, cx);
            let focus_grid = self.grid_focus.is_focused(window)
                || self.focus_handle.is_focused(window)
                || self.shelf.is_none() && window.focused(cx).is_none();
            let games = self.frame.games.clone();
            let body = draw(&mut self.shelf, focus_grid, panel, games, window, cx);
            return header.into_iter().chain([body]).collect();
        }
        let parts = self.widget_sections(window, cx);
        let end = self.board_active() && self.board.style.dock == Some(Dock::End);
        irori_ui::pack_theme::library::stage::arrange(
            parts,
            end,
            self.widget_home,
            panel,
            self.spotlight_game().cloned(),
            window,
            cx,
        )
    }
    pub(super) fn spotlight_game(&self) -> Option<&Arc<GameInfo>> {
        if self.board_active() && self.board.orbit_game.is_some() {
            return self.board.orbit_game.as_ref();
        }
        let games = &self.frame.games;
        games
            .get(self.focused_ix.unwrap_or_default())
            .or_else(|| games.first())
    }
    fn widget_sections(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let style = self.composition(window, cx);
        let mut parts = Vec::with_capacity(2);
        parts.extend(self.render_header(false, window, cx));
        let body = self.render_body(window, cx);
        if self.board_active() {
            parts.push(self.render_board(body, window, cx));
            if self.board.style.dock == Some(Dock::End) {
                parts.reverse();
            }
            return parts;
        }
        parts.push(irori_ui::pack_theme::library::spotlight(
            body,
            style,
            self.spotlight_game(),
            window,
            cx,
        ));
        if style.dock == Some(Dock::End) {
            parts.reverse()
        }
        parts
    }
}

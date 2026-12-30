//! Dock around the real, measured virtual viewport. Do not modify tab settings,
//! preload any covers or install a second set of keyboard and drag handlers.
use super::*;
use irori_ui::pack_theme::{
    scene,
    scenes::{Dock, Kind, Spotlight, Style},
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
        use irori_settings_schema::settings::widgets::{Recipe::Classic, Zone::*};
        let dashboard = scene::dashboard(cx);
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
        let mut parts = self.widget_sections(window, cx);
        let Some(render) = irori_ui::hooks::addons::hook(cx, |a| a.widget_panel) else {
            return parts;
        };
        let game = self.spotlight_game().cloned();
        let narrow = irori_ui::style::visible_size(window).width / window.rem_size() < 66.;
        let mut zone = |z| {
            panel
                .in_zone(z)
                .then(|| render((panel.clone(), z, game.clone()), window, cx))
        };
        let end = self.board_active() && self.board.style.dock == Some(Dock::End);
        let index = if end { 0 } else { parts.len() - 1 };
        if self.widget_home
            && panel.desk.shelf.recipe == Classic
            && let Some(home) = zone(Home)
        {
            parts[index] = home;
            return parts;
        }
        if ![Top, Bottom, Left, Right, Banner]
            .iter()
            .any(|z| panel.in_zone(*z))
        {
            return parts;
        }
        let body = parts.remove(index);

        let mut center = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .children(zone(Banner))
            .children(zone(Top));
        let mut group = h_flex().flex_1().min_w_0().min_h_0().w_full().items_start();
        if narrow {
            center = center
                .children([Left, Right].into_iter().filter_map(&mut zone))
                .child(body);
        } else {
            let side = |elem| div().w(rems(15.)).h_full().child(elem);
            group = group.children(zone(Left).map(side));
            center = center.child(body);
        }
        group = group.child(center.children(zone(Bottom)));
        if !narrow && let Some(right) = zone(Right) {
            group = group.child(div().w(rems(15.)).h_full().child(right));
        }
        parts.insert(index, group.into_any_element());
        parts
    }
    fn spotlight_game(&self) -> Option<&Arc<GameInfo>> {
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
        let size = irori_ui::style::visible_size(window);
        let placement = style.spotlight.unwrap_or_default().fit(
            size.width / window.rem_size(),
            size.height / window.rem_size(),
        );
        let game = self.spotlight_game();
        if let Some(game) = game
            && placement != Spotlight::Off
        {
            let top = placement == Spotlight::Top;
            let cover = irori_ui::components::GameCover::new(game.clone())
                .desktop("shelf", cx)
                .width(rems(if top { 3.5 } else { 8. }));
            let labels = v_flex()
                .min_w_0()
                .w_full()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().primary)
                        .child(t("ui.studio.spotlight")),
                )
                .child(div().text_lg().truncate().child(game.title.clone()))
                .children(game.developer.clone().map(|v| {
                    div()
                        .text_sm()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(v)
                }))
                .when(!top, |d| {
                    d.children(game.description.as_ref().map(|v| {
                        div()
                            .text_sm()
                            .child(v.chars().take(180).collect::<String>())
                    }))
                });
            let hero = div()
                .id("library-spotlight")
                .debug_selector(|| "library-spotlight".into())
                .flex()
                .flex_shrink_0()
                .gap_3()
                .p_3()
                .mx_2()
                .my_1()
                .rounded_lg()
                .bg(cx.theme().primary.opacity(0.065))
                .overflow_hidden()
                .when(top, |d| d.h(rems(6.75)).items_center())
                .when(!top, |d| d.flex_col().w(rems(14.)).items_center())
                .child(div().flex_shrink_0().child(cover))
                .child(labels);
            let split = div()
                .flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .items_stretch()
                .when(top, |d| d.flex_col())
                .when(placement == Spotlight::Right, |d| d.flex_row_reverse())
                .child(hero)
                .child(v_flex().flex_1().min_w_0().min_h_0().child(body));
            parts.push(split.into_any_element());
        } else {
            parts.push(body);
        }
        if style.dock == Some(Dock::End) {
            parts.reverse()
        }
        parts
    }
}

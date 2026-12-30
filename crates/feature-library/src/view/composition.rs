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
        let style = self.composition(window, cx);
        let mut parts = Vec::with_capacity(2);
        parts.extend(self.render_header(window, cx));
        if self.layout != LibraryLayout::Focus
            && !self.panels.drawer_open
            && self.filters.read(cx).filter().query.trim().is_empty()
            && let Some(render) = irori_ui::hooks::addons::hook(cx, |a| a.widget_panel)
            && !backend(cx).boot_guard.is_suppressed()
            && let Some(panel) = self.ui_prefs.library_widgets.clone().or_else(|| {
                scene::desktop("desktop.library", cx)
                    .filter(|(_, p)| p.layout)
                    .and_then(|(s, _)| s.widgets.clone())
            })
            && !panel.tiles.is_empty()
        {
            parts.push(render(panel, window, cx));
        }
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
        let game = self
            .frame
            .games
            .get(self.focused_ix.unwrap_or_default())
            .or_else(|| self.frame.games.first());
        if let Some(game) = game
            && placement != Spotlight::Off
        {
            let top = placement == Spotlight::Top;
            let cover = irori_ui::components::GameCover::new(game.clone()).width(rems(if top {
                3.5
            } else {
                8.
            }));
            let labels = v_flex()
                .min_w_0()
                .w_full()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().primary)
                        .child(t("addons.studio.spotlight")),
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

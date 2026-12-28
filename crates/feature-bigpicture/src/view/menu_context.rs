//! Thin `BigPictureView` wiring for the non-interactive shelf preview beside
//! Quick Access; stateless rendering lives in `irori_ui_bigpicture::menu_context`.

use gpui_kit::{AnyElement, Context, Window};
use irori_ui_bigpicture::menu_context::{MenuContextProps, render_menu_context};
use irori_ui_bigpicture::row_helpers::BP_DRAWER_WIDTH;

use super::{BigPictureView, Colors, Overlay, Tab};
use crate::layout::Metrics;

impl BigPictureView {
    pub(super) fn menu_context(
        &self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.tab != Tab::Home
            || !matches!(self.overlay, Some(Overlay::Menu { .. }))
            || m.width < BP_DRAWER_WIDTH + 19.0
            || m.height < 26.0
        {
            return None;
        }
        let (row, col) = self.home_focused()?;
        let games = self.home_games(row);
        let game = games.get(col)?;
        let title = self.home_search_row_title()?;
        let left = (BP_DRAWER_WIDTH + 2.5).max(m.width * 0.435);
        let shape = self.look.effective_cover_style().shape;
        let base_tile = (m.height * 0.186).min(10.);
        let auto_dims = self.row_cover_dims(row, base_tile, shape, m, cx);
        let meta = Self::meta_line(game, Self::game_state(game, cx), true, cx);
        Some(render_menu_context(
            MenuContextProps {
                title: &title,
                game,
                games,
                col,
                meta,
                shape,
                auto_dims,
                base_tile,
                left,
                c,
                m,
            },
            window,
            cx,
        ))
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "menu_context_tests.rs"]
mod tests;

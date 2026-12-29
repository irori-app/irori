//! Route the physical shelf through the existing grid, media and focus owners.
use crate::theme::CoverShape;
use gpui_kit::{AnyElement, App, Context, Entity, SharedString, Window};
use irori_core::{GameId, GameInfo};
use irori_ui::art::LruImageCache;
pub(super) use irori_ui_bigpicture::hearth::Index;
use irori_ui_bigpicture::hearth::{self, Action, Host};
use std::sync::Arc;

use irori_ui::gamepad::GamepadInput;

use super::tile::CoverSlot;
use super::{BigPictureView, Colors, HomeFocus};
use crate::layout::{HomeLayout, Metrics};

impl BigPictureView {
    pub(super) fn hearth_shelves(&self) -> bool {
        self.look.is_hearth() && self.look.layout() == HomeLayout::Shelves
    }

    // Down is already reserved for a second row or a dock on the other
    // layouts. Never take it away from a game, shelf or action.
    pub(super) fn hearth_index_enabled(&self) -> bool {
        use HomeLayout::{Carousel, Cinema, Shelves, Showcase, Spotlight};
        self.look.is_hearth()
            && matches!(
                self.look.layout(),
                Shelves | Spotlight | Cinema | Carousel | Showcase
            )
    }

    pub(super) fn open_hearth_index(&mut self, cx: &mut Context<Self>) {
        let Some((row, col)) = self.home_focused() else {
            return;
        };
        self.hearth_index = Index::new(
            row,
            col,
            self.home_games(row).iter().map(|game| game.title.as_str()),
        )
        .map(Index::resume);
        self.home_focus = HomeFocus::Games;
        cx.notify();
    }

    fn focus_hearth_entry(&mut self, row: usize, col: usize, cx: &mut Context<Self>) {
        if self.home_games(row).get(col).is_some() {
            let lens = self.lens();
            self.grid.set(row, col, &lens);
            self.after_focus_change(cx);
        }
    }

    /// Only consume controls owned by the index. Confirm and Alt on a game
    /// go through the same detail and quick-action routes as ordinary covers.
    pub(super) fn handle_hearth_index(
        &mut self,
        input: GamepadInput,
        cx: &mut Context<Self>,
    ) -> bool {
        use GamepadInput::*;
        if !self.hearth_index_enabled() {
            self.hearth_index = None;
            return false;
        }
        let Some(index) = self.hearth_index.as_mut() else {
            return false;
        };
        let row = index.row;
        match input {
            Search | PrevTrigger | NextTrigger => {
                self.hearth_index = None;
                cx.notify();
                return false;
            }
            Back => {
                let origin = index.origin;
                self.hearth_index = None;
                self.focus_hearth_entry(row, origin, cx);
            }
            Left | Right => {
                index.shift(input == Right);
                cx.notify();
            }
            Confirm | Alt if index.item.is_some() => return false,
            Confirm | Down | Up => {
                if let Some(col) = index.step(input != Up) {
                    self.focus_hearth_entry(row, col, cx);
                } else {
                    cx.notify();
                }
            }
            _ => {}
        }
        true
    }

    pub(super) fn render_hearth(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((row, col)) = self.home_focused() else {
            return self.render_home(c, m, window, cx);
        };
        if self.home_osk_height(m) > 0.0 || self.home_games(row).is_empty() {
            return self.render_home(c, m, window, cx);
        }
        let tabs = self.shelf_switcher(row, false, c, cx);
        hearth::render(self, (row, col), tabs, c, m, window, cx)
    }
}
impl Host for BigPictureView {
    fn games(&self, row: usize) -> &[Arc<GameInfo>] {
        self.home_games(row)
    }
    fn facts(game: &GameInfo, cx: &App) -> SharedString {
        Self::meta_line(game, Self::game_state(game, cx), true, cx)
    }
    fn shelf_focused(&self) -> bool {
        self.home_focus == HomeFocus::Games && self.overlay.is_none()
    }
    fn settled(&self, id: &GameId) -> bool {
        self.hero.as_ref().is_some_and(|g| g.id() == *id)
    }
    fn expand(&self) -> bool {
        self.look.expand_focused_cover()
    }
    fn shape(&self) -> CoverShape {
        self.look.effective_cover_style().shape
    }
    fn cache(&self) -> &Entity<LruImageCache> {
        &self.image_cache
    }
    fn preview(&self, id: &GameId, w: f32, h: f32, c: Colors, cx: &App) -> Option<AnyElement> {
        self.render_preview_box(id, w, h, c.radius_lg, c.border, cx)
    }
    fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::OpenIndex => self.open_hearth_index(cx),
            Action::Back => {
                self.handle_hearth_index(GamepadInput::Back, cx);
            }
            Action::Jump(i, letter, item) => {
                if let Some((row, col)) = self
                    .hearth_index
                    .as_mut()
                    .and_then(|idx| idx.seek(i, letter, item))
                {
                    self.focus_hearth_entry(row, col, cx);
                }
            }
            Action::Details { row, col, id, item } => {
                if self.home_games(row).get(col).is_none_or(|g| g.id() != id) {
                    return;
                }
                if self
                    .select_cover_game(CoverSlot::Shelf { row, col }, &id, cx)
                    .is_some()
                {
                    if let Some(index) = self.hearth_index.as_mut() {
                        index.item = item;
                    }
                    self.home_focus = HomeFocus::Games;
                    self.open_page(id, cx);
                }
            }
            Action::Case(id) => {
                if self.tab_game().is_some_and(|g| g.id() == id) {
                    self.open_page(id, cx);
                }
            }
        }
        self.focus.focus(window, cx);
    }
}

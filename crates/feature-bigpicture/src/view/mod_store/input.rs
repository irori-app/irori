//! Controller and keyboard input handling for Big Picture's Mod Hub.

use gpui_kit::{Context, Window};

use super::{ModSourceTab, ModStoreFocus, next_sort};
use crate::gamepad::{self, GamepadInput};
use crate::nav_sound::Cue;
use crate::osk::OskState;
use crate::view::BigPictureView;

impl BigPictureView {
    pub(crate) fn mod_store_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mod_store.as_ref().is_some_and(|ms| ms.osk.is_some()) {
            self.osk_input(input, window, cx);
            return;
        }
        if self.mod_detail_input(input, window, cx) {
            return;
        }
        if self.mod_remove_confirm_input(input, window, cx) {
            return;
        }
        let compact = self.metrics(window).compact;
        let cols = if compact { 1 } else { 2 };

        let Some(focus) = self.mod_store.as_ref().map(|ms| ms.focus) else {
            self.overlay = None;
            return;
        };

        match input {
            GamepadInput::Search => {
                if let Some(ms) = &mut self.mod_store {
                    ms.osk_for_games = focus == ModStoreFocus::Games;
                    ms.osk = Some(OskState::default());
                }
                self.emit_cue(Cue::KeyboardOpen, cx);
            }
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                let delta = if input == GamepadInput::NextPage {
                    1
                } else {
                    -1
                };
                if let Some(ms) = &mut self.mod_store {
                    let is_steam = ms.is_current_game_steam();
                    ms.tab = ms.tab.step_for_game(delta, is_steam);
                }
                self.emit_cue(Cue::Tab, cx);
                self.reload_mod_store(cx);
            }
            GamepadInput::Menu => {
                self.close_mod_store(cx);
                return;
            }
            GamepadInput::Back => match focus {
                ModStoreFocus::Mods
                    if self
                        .mod_store
                        .as_ref()
                        .is_some_and(|ms| ms.opened_from_menu || compact) =>
                {
                    if let Some(ms) = &mut self.mod_store {
                        ms.focus = ModStoreFocus::Games;
                        ms.games_scroll.scroll_to_item(ms.game_ix);
                    }
                    self.emit_cue(Cue::Back, cx);
                }
                _ => {
                    self.close_mod_store(cx);
                    return;
                }
            },
            _ => match focus {
                ModStoreFocus::Games => self.mod_store_games_input(input, cx),
                ModStoreFocus::Mods => self.mod_store_mods_input(input, cols, window, cx),
            },
        }
        cx.notify();
    }

    fn close_mod_store(&mut self, cx: &mut Context<Self>) {
        gamepad::set_webview_pointer(None);
        self.mod_store = None;
        self.overlay = None;
        self.emit_cue(Cue::MenuClose, cx);
        cx.notify();
    }

    fn mod_remove_confirm_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((entry, cur)) = self.mod_store.as_ref().and_then(|ms| {
            ms.confirm_remove
                .as_ref()
                .map(|e| (e.clone(), ms.confirm_remove_ix))
        }) else {
            return false;
        };
        match input {
            GamepadInput::Left | GamepadInput::Up => {
                if let Some(ms) = &mut self.mod_store {
                    ms.confirm_remove_ix = 0;
                }
                self.emit_cue(if cur == 0 { Cue::Bump } else { Cue::Move }, cx);
            }
            GamepadInput::Right | GamepadInput::Down => {
                if let Some(ms) = &mut self.mod_store {
                    ms.confirm_remove_ix = 1;
                }
                self.emit_cue(if cur == 1 { Cue::Bump } else { Cue::Move }, cx);
            }
            GamepadInput::Confirm => {
                if cur == 1 {
                    self.emit_cue(Cue::Confirm, cx);
                    self.remove_installed_mod(entry, window, cx);
                } else {
                    if let Some(ms) = &mut self.mod_store {
                        ms.confirm_remove = None;
                    }
                    self.emit_cue(Cue::Back, cx);
                }
            }
            GamepadInput::Back | GamepadInput::Menu => {
                if let Some(ms) = &mut self.mod_store {
                    ms.confirm_remove = None;
                }
                self.emit_cue(Cue::Back, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    fn mod_store_games_input(&mut self, input: GamepadInput, cx: &mut Context<Self>) {
        let Some(visible_len) = self
            .mod_store
            .as_ref()
            .map(|ms| ms.filtered_game_indices().len())
        else {
            return;
        };
        if visible_len == 0 {
            if input.is_directional() {
                self.emit_cue(Cue::Bump, cx);
            }
            return;
        }
        match input {
            GamepadInput::Up => {
                let moved = if let Some(ms) = &mut self.mod_store {
                    let next = ms.game_ix.saturating_sub(1);
                    let changed = next != ms.game_ix;
                    ms.game_ix = next;
                    ms.games_scroll.scroll_to_item(next);
                    changed
                } else {
                    false
                };
                if moved {
                    self.emit_cue(Cue::Move, cx);
                    self.schedule_mod_store_reload(cx);
                } else {
                    self.emit_cue(Cue::Bump, cx);
                }
            }
            GamepadInput::Down => {
                let moved = if let Some(ms) = &mut self.mod_store {
                    let next = (ms.game_ix + 1).min(visible_len.saturating_sub(1));
                    let changed = next != ms.game_ix;
                    ms.game_ix = next;
                    ms.games_scroll.scroll_to_item(next);
                    changed
                } else {
                    false
                };
                if moved {
                    self.emit_cue(Cue::Move, cx);
                    self.schedule_mod_store_reload(cx);
                } else {
                    self.emit_cue(Cue::Bump, cx);
                }
            }
            GamepadInput::Right | GamepadInput::Confirm => {
                let needs_reload = self
                    .mod_store
                    .as_ref()
                    .is_some_and(|ms| ms._debounce_task.is_some());
                if let Some(ms) = &mut self.mod_store {
                    ms.focus = ModStoreFocus::Mods;
                    ms.ix = ms.ix.min(ms.right_item_count().saturating_sub(1));
                }
                self.emit_cue(
                    if input == GamepadInput::Confirm {
                        Cue::Confirm
                    } else {
                        Cue::Move
                    },
                    cx,
                );
                if needs_reload {
                    self.reload_mod_store(cx);
                }
            }
            GamepadInput::Left => {
                self.emit_cue(Cue::Bump, cx);
            }
            _ => {}
        }
    }

    fn mod_store_mods_input(
        &mut self,
        input: GamepadInput,
        cols: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((tab, ix, total, has_games)) = self.mod_store.as_ref().map(|ms| {
            (
                ms.tab,
                ms.ix,
                ms.right_item_count(),
                !ms.filtered_game_indices().is_empty(),
            )
        }) else {
            return;
        };

        match input {
            GamepadInput::Left => {
                let in_first_col = total == 0
                    || ix % cols == 0
                    || self
                        .mod_store
                        .as_ref()
                        .is_some_and(|ms| ms.is_load_more_ix(ix));
                if in_first_col {
                    if has_games {
                        if let Some(ms) = &mut self.mod_store {
                            ms.focus = ModStoreFocus::Games;
                            ms.games_scroll.scroll_to_item(ms.game_ix);
                        }
                        self.emit_cue(Cue::Move, cx);
                    } else {
                        self.emit_cue(Cue::Bump, cx);
                    }
                } else if let Some(ms) = &mut self.mod_store {
                    ms.ix = ix.saturating_sub(1);
                    ms.mods_scroll.scroll_to_item(ms.ix / cols);
                    self.emit_cue(Cue::Move, cx);
                }
            }
            GamepadInput::Right => {
                if total == 0
                    || cols == 1
                    || ix % cols == cols - 1
                    || ix + 1 >= total
                    || self
                        .mod_store
                        .as_ref()
                        .is_some_and(|ms| ms.is_load_more_ix(ix))
                {
                    self.emit_cue(Cue::Bump, cx);
                } else if let Some(ms) = &mut self.mod_store {
                    ms.ix = ix + 1;
                    ms.mods_scroll.scroll_to_item(ms.ix / cols);
                    self.emit_cue(Cue::Move, cx);
                }
            }
            GamepadInput::Up => {
                if total == 0 || ix < cols {
                    self.emit_cue(Cue::Bump, cx);
                } else if let Some(ms) = &mut self.mod_store {
                    let next = if ms.is_load_more_ix(ix) {
                        ms.items.len().saturating_sub(1)
                    } else {
                        ix.saturating_sub(cols)
                    };
                    ms.ix = next;
                    ms.mods_scroll.scroll_to_item(next / cols);
                    self.emit_cue(Cue::Move, cx);
                }
            }
            GamepadInput::Down => {
                if total == 0 {
                    self.emit_cue(Cue::Bump, cx);
                } else if let Some(ms) = &mut self.mod_store {
                    let next = (ix + cols).min(total.saturating_sub(1));
                    if next == ix {
                        self.emit_cue(Cue::Bump, cx);
                    } else {
                        ms.ix = next;
                        ms.mods_scroll.scroll_to_item(next / cols);
                        self.emit_cue(Cue::Move, cx);
                    }
                }
            }
            GamepadInput::Confirm => {
                if total == 0 {
                    if tab == ModSourceTab::Workshop
                        && self
                            .mod_store
                            .as_ref()
                            .is_some_and(|ms| ms.aurelia_unavailable)
                    {
                        self.emit_cue(Cue::Confirm, cx);
                        crate::exit_big_picture(cx);
                        irori_ui::hooks::open_steam_store(window, cx);
                    }
                    return;
                }
                if tab == ModSourceTab::Installed {
                    let entry = self
                        .mod_store
                        .as_ref()
                        .and_then(|ms| ms.filtered_installed().get(ix).cloned());
                    if let Some(entry) = entry {
                        self.emit_cue(Cue::Toggle, cx);
                        self.toggle_installed_mod(entry, window, cx);
                    }
                } else if self
                    .mod_store
                    .as_ref()
                    .is_some_and(|ms| ms.is_load_more_ix(ix))
                {
                    self.emit_cue(Cue::Confirm, cx);
                    self.load_more_mod_store(cx);
                } else if let Some(entry) = self
                    .mod_store
                    .as_ref()
                    .and_then(|ms| ms.items.get(ix).cloned())
                {
                    self.emit_cue(Cue::Confirm, cx);
                    self.open_mod_detail(entry, cx);
                }
            }
            GamepadInput::Alt => {
                if total == 0 {
                    if tab != ModSourceTab::Installed {
                        self.cycle_mod_store_sort(cx);
                    }
                    return;
                }
                if tab == ModSourceTab::Installed {
                    let entry = self
                        .mod_store
                        .as_ref()
                        .and_then(|ms| ms.filtered_installed().get(ix).cloned());
                    if let Some(entry) = entry {
                        if let Some(ms) = &mut self.mod_store {
                            ms.confirm_remove = Some(entry);
                            ms.confirm_remove_ix = 0;
                        }
                        self.emit_cue(Cue::MenuOpen, cx);
                    }
                } else if self
                    .mod_store
                    .as_ref()
                    .is_some_and(|ms| ms.is_load_more_ix(ix))
                {
                    self.emit_cue(Cue::Confirm, cx);
                    self.load_more_mod_store(cx);
                } else if let Some(entry) = self
                    .mod_store
                    .as_ref()
                    .and_then(|ms| ms.items.get(ix).cloned())
                {
                    self.emit_cue(Cue::Confirm, cx);
                    self.install_mod_store_entry(entry, window, cx);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn cycle_mod_store_sort(&mut self, cx: &mut Context<Self>) {
        if let Some(ms) = &mut self.mod_store
            && ms.tab != ModSourceTab::Installed
        {
            ms.sort = next_sort(ms.sort);
            self.emit_cue(Cue::Toggle, cx);
            self.reload_mod_store(cx);
            cx.notify();
        }
    }
}

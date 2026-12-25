//! Controller and keyboard input handling for Big Picture's Mod Hub.

use gpui_kit::{Context, Window};

use super::{ModOverlaySheet, ModSourceTab, ModStoreFocus, next_sort};
use crate::BpStoreView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::gamepad_ext;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::osk::OskState;

impl BpStoreView {
    pub(super) fn open_mod_store_osk(&mut self, for_games: bool, cx: &mut Context<Self>) {
        self.with_mod_store(|ms| {
            ms.focus = if for_games {
                ModStoreFocus::Games
            } else {
                ModStoreFocus::Mods
            };
            ms.osk_for_games = for_games;
            ms.osk = Some(OskState::default());
        });
        self.emit_cue(Cue::KeyboardOpen, cx);
    }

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
        if self.advanced_sheet_input(input, window, cx)
            || self.tools_sheet_input(input, window, cx)
            || self.collection_sheet_input(input, window, cx)
            || self.mod_detail_input(input, window, cx)
            || self.mod_remove_confirm_input(input, window, cx)
        {
            return;
        }
        let compact = self.metrics(window).compact;
        let cols = if compact { 1 } else { 2 };
        let Some(focus) = self.mod_store.as_ref().map(|ms| ms.focus) else {
            self.set_overlay(None, cx);
            return;
        };

        match input {
            GamepadInput::Search => self.open_mod_store_osk(focus == ModStoreFocus::Games, cx),
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                let delta = if input == GamepadInput::NextPage {
                    1
                } else {
                    -1
                };
                self.with_mod_store(|ms| {
                    ms.tab = ms.tab.step_for_game(delta, ms.is_current_game_steam())
                });
                self.emit_cue(Cue::Tab, cx);
                self.reload_mod_store(cx);
            }
            GamepadInput::Menu => {
                self.close_mod_store(cx);
                return;
            }
            GamepadInput::Back
                if matches!(focus, ModStoreFocus::Mods | ModStoreFocus::InstalledBar(_))
                    && self
                        .mod_store
                        .as_ref()
                        .is_some_and(|ms| ms.opened_from_menu || compact) =>
            {
                self.with_mod_store(|ms| {
                    ms.focus = ModStoreFocus::Games;
                    ms.games_scroll.scroll_to_item(ms.game_ix);
                });
                self.emit_cue(Cue::Back, cx);
            }
            GamepadInput::Back => {
                self.close_mod_store(cx);
                return;
            }
            _ => match focus {
                ModStoreFocus::Games => self.mod_store_games_input(input, cx),
                ModStoreFocus::InstalledBar(bar_ix) => {
                    self.mod_store_installed_bar_input(input, bar_ix, window, cx)
                }
                ModStoreFocus::Mods => self.mod_store_mods_input(input, cols, window, cx),
            },
        }
        cx.notify();
    }

    fn close_mod_store(&mut self, cx: &mut Context<Self>) {
        gamepad_ext::set_webview_pointer(None);
        self.mod_store = None;
        self.set_overlay(None, cx);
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
            GamepadInput::Left | GamepadInput::Up | GamepadInput::Right | GamepadInput::Down => {
                let target = usize::from(matches!(input, GamepadInput::Right | GamepadInput::Down));
                self.with_mod_store(|ms| ms.confirm_remove_ix = target);
                self.emit_cue(if cur == target { Cue::Bump } else { Cue::Move }, cx);
            }
            GamepadInput::Confirm if cur == 1 => {
                self.emit_cue(Cue::Confirm, cx);
                self.remove_installed_mod(entry, window, cx);
            }
            GamepadInput::Confirm | GamepadInput::Back | GamepadInput::Menu => {
                self.with_mod_store(|ms| ms.confirm_remove = None);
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
            GamepadInput::Up | GamepadInput::Down => {
                let moved = self.mod_store.as_mut().is_some_and(|ms| {
                    let next = if input == GamepadInput::Up {
                        ms.game_ix.saturating_sub(1)
                    } else {
                        (ms.game_ix + 1).min(visible_len.saturating_sub(1))
                    };
                    let changed = next != ms.game_ix;
                    ms.game_ix = next;
                    ms.games_scroll.scroll_to_item(next);
                    changed
                });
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
                self.with_mod_store(|ms| {
                    if ms.tab == ModSourceTab::Installed && ms.right_item_count() == 0 {
                        ms.focus = ModStoreFocus::InstalledBar(0);
                    } else {
                        ms.focus = ModStoreFocus::Mods;
                        ms.ix = ms.ix.min(ms.right_item_count().saturating_sub(1));
                    }
                });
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
            GamepadInput::Left => self.emit_cue(Cue::Bump, cx),
            _ => {}
        }
    }

    fn mod_store_installed_bar_input(
        &mut self,
        input: GamepadInput,
        bar_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((actions, has_games, has_mods)) = self.mod_store.as_ref().map(|ms| {
            (
                ms.installed_bar_actions(),
                !ms.filtered_game_indices().is_empty(),
                ms.right_item_count() > 0,
            )
        }) else {
            return;
        };
        let last = actions.len().saturating_sub(1);
        let cur = bar_ix.min(last);
        match input {
            GamepadInput::Left => {
                if cur == 0 {
                    if has_games {
                        self.with_mod_store(|ms| ms.focus = ModStoreFocus::Games);
                        self.emit_cue(Cue::Move, cx);
                    } else {
                        self.emit_cue(Cue::Bump, cx);
                    }
                } else {
                    self.with_mod_store(|ms| ms.focus = ModStoreFocus::InstalledBar(cur - 1));
                    self.emit_cue(Cue::Move, cx);
                }
            }
            GamepadInput::Right => {
                if cur < last {
                    self.with_mod_store(|ms| ms.focus = ModStoreFocus::InstalledBar(cur + 1));
                    self.emit_cue(Cue::Move, cx);
                } else {
                    self.emit_cue(Cue::Bump, cx);
                }
            }
            GamepadInput::Down => {
                if has_mods {
                    self.with_mod_store(|ms| ms.focus = ModStoreFocus::Mods);
                    self.emit_cue(Cue::Move, cx);
                } else {
                    self.emit_cue(Cue::Bump, cx);
                }
            }
            GamepadInput::Up => self.emit_cue(Cue::Bump, cx),
            GamepadInput::Confirm => {
                if let Some(&action) = actions.get(cur) {
                    self.trigger_installed_bar_action(action, window, cx);
                }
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
        let Some((tab, ix, total, has_games, on_load_more)) = self.mod_store.as_ref().map(|ms| {
            (
                ms.tab,
                ms.ix,
                ms.right_item_count(),
                !ms.filtered_game_indices().is_empty(),
                ms.is_load_more_ix(ms.ix),
            )
        }) else {
            return;
        };

        let move_to = |this: &mut Self, next: usize, cx: &mut Context<Self>| {
            this.with_mod_store(|ms| {
                ms.ix = next;
                ms.mods_scroll.scroll_to_item(next / cols);
            });
            this.emit_cue(Cue::Move, cx);
        };

        match input {
            GamepadInput::Left => {
                if total == 0 || ix % cols == 0 || on_load_more {
                    if has_games {
                        self.with_mod_store(|ms| {
                            ms.focus = ModStoreFocus::Games;
                            ms.games_scroll.scroll_to_item(ms.game_ix);
                        });
                        self.emit_cue(Cue::Move, cx);
                    } else {
                        self.emit_cue(Cue::Bump, cx);
                    }
                } else {
                    move_to(self, ix.saturating_sub(1), cx);
                }
            }
            GamepadInput::Right | GamepadInput::Up | GamepadInput::Down => {
                let next = match input {
                    GamepadInput::Right
                        if total > 0
                            && cols > 1
                            && ix % cols < cols - 1
                            && ix + 1 < total
                            && !on_load_more =>
                    {
                        Some(ix + 1)
                    }
                    GamepadInput::Up if tab == ModSourceTab::Installed && ix < cols => {
                        self.with_mod_store(|ms| ms.focus = ModStoreFocus::InstalledBar(0));
                        self.emit_cue(Cue::Move, cx);
                        return;
                    }
                    GamepadInput::Up if total > 0 && ix >= cols => Some(if on_load_more {
                        self.mod_store
                            .as_ref()
                            .map_or(0, |ms| ms.items.len().saturating_sub(1))
                    } else {
                        ix.saturating_sub(cols)
                    }),
                    GamepadInput::Down if total > 0 => {
                        let cand = (ix + cols).min(total.saturating_sub(1));
                        (cand != ix).then_some(cand)
                    }
                    _ => None,
                };
                if let Some(n) = next {
                    move_to(self, n, cx);
                } else {
                    self.emit_cue(Cue::Bump, cx);
                }
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                let is_alt = input == GamepadInput::Alt;
                if total == 0 {
                    if is_alt && tab != ModSourceTab::Installed {
                        self.cycle_mod_store_sort(cx);
                    } else if !is_alt
                        && tab == ModSourceTab::Workshop
                        && self
                            .mod_store
                            .as_ref()
                            .is_some_and(|ms| ms.aurelia_unavailable)
                    {
                        self.emit_cue(Cue::Confirm, cx);
                        irori_ui_bigpicture::exit_big_picture(cx);
                        irori_ui::hooks::open_steam_store(window, cx);
                    }
                    return;
                }
                if tab == ModSourceTab::Collections {
                    if let Some(summary) = self
                        .mod_store
                        .as_ref()
                        .and_then(|ms| ms.collections.get(ix).cloned())
                    {
                        self.with_mod_store(|ms| {
                            ms.sheet = Some(ModOverlaySheet::CollectionAction {
                                summary,
                                ix: 0,
                                desktop_notice: None,
                            });
                        });
                        self.emit_cue(Cue::Confirm, cx);
                    }
                } else if tab == ModSourceTab::Installed {
                    let entry = self.mod_store.as_ref().and_then(|ms| {
                        let &real = ms.filtered_installed_indices().get(ix)?;
                        ms.installed_items.get(real).cloned()
                    });
                    if let Some(entry) = entry {
                        if is_alt {
                            self.with_mod_store(|ms| {
                                ms.confirm_remove = Some(entry);
                                ms.confirm_remove_ix = 0;
                            });
                            self.emit_cue(Cue::MenuOpen, cx);
                        } else {
                            self.emit_cue(Cue::Toggle, cx);
                            self.toggle_installed_mod(entry, window, cx);
                        }
                    }
                } else if on_load_more {
                    self.emit_cue(Cue::Confirm, cx);
                    self.load_more_mod_store(cx);
                } else if let Some(entry) = self
                    .mod_store
                    .as_ref()
                    .and_then(|ms| ms.items.get(ix).cloned())
                {
                    self.emit_cue(Cue::Confirm, cx);
                    if is_alt {
                        self.install_mod_store_entry(entry, window, cx);
                    } else {
                        self.open_mod_detail(entry, cx);
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn cycle_mod_store_sort(&mut self, cx: &mut Context<Self>) {
        if let Some(ms) = &mut self.mod_store
            && !matches!(ms.tab, ModSourceTab::Installed | ModSourceTab::Collections)
        {
            ms.sort = next_sort(ms.sort);
            self.emit_cue(Cue::Toggle, cx);
            self.reload_mod_store(cx);
            cx.notify();
        }
    }
}

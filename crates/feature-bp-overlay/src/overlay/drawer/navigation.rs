//! Drawer navigation and controller commands. The game owns keyboard focus
//! except during explicit physical text entry.
use super::{DrawerItem, DrawerPane, DrawerRow, DrawerTab, OverlayDrawerView, SCROLL_STEP_PX};
use crate::gamepad::{GamepadInput, InputOwner};
use gpui_kit::{App, Context, point, px};

impl OverlayDrawerView {
    pub(crate) fn select_tab(&mut self, tab: DrawerTab, cx: &mut Context<Self>) {
        self.quick.end_reorder();
        self.live.trial = None;
        let was_keyboard = self.stack.current().is_keyboard();
        self.set_physical_keyboard(false, cx);
        if was_keyboard {
            (self.on_lease_owner)(InputOwner::OverlayDrawer);
        }
        self.achievement_interest = None;
        self.stack.set_root_tab(tab);
        self.scroll.scroll_to_item(0);
        self.reconcile_monitor(cx);
        if tab == DrawerTab::Audio {
            self.refresh_audio(cx);
        } else if tab == DrawerTab::Performance {
            self.refresh_gamescope_live(cx);
            self.sync_session(None, cx);
        } else if tab == DrawerTab::System {
            self.refresh_brightness(cx);
            self.refresh_displays(cx);
            self.refresh_gamescope_integration(cx);
        }
        cx.notify();
    }

    pub(crate) fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.stack.current().is_keyboard() {
            self.close_keyboard(false, cx);
            return;
        }
        if self.mode_confirm.is_some() {
            self.revert_drawer_display_mode(false, cx);
            return;
        }
        if self.stack.current() == DrawerPane::QuickTrial {
            self.live.trial = None;
        }
        let editing = self.stack.current() == DrawerPane::Favorites;
        let panel = self.stack.current() == DrawerPane::NativePanel;
        if self.stack.pop() {
            self.achievement_interest = None;
            if editing {
                self.restore_focus(Some(DrawerRow::EditFavorites), cx);
            }
            if panel {
                self.restore_focus(Some(DrawerRow::Panel(super::panel::Control::Open)), cx);
            }
            self.set_physical_keyboard(false, cx);
            self.scroll.scroll_to_item(self.stack.focused_row());
            cx.notify();
        } else {
            (self.on_close)(cx);
        }
    }

    pub(crate) fn current_items(&self, cx: &App) -> Vec<DrawerItem> {
        match self.stack.current() {
            DrawerPane::Root(DrawerTab::Menu) => self.menu_root_items(),
            DrawerPane::Root(DrawerTab::Performance) => self.perf_root_items(),
            DrawerPane::Root(DrawerTab::Audio) => self.audio_root_items(cx),
            DrawerPane::Root(DrawerTab::Controllers) => self.controllers_root_items(cx),
            DrawerPane::Root(DrawerTab::System) => self.system_root_items(),
            pane @ (DrawerPane::HudFps
            | DrawerPane::OptiScaler
            | DrawerPane::FrameGen
            | DrawerPane::PostFx) => self.perf_subpane_items(pane, cx),
            DrawerPane::Studio(page) => self.studio_items(page, cx),
            DrawerPane::EndSession(_) => vec![
                DrawerItem::plain(DrawerRow::CancelEnd),
                DrawerItem::plain(DrawerRow::ConfirmEnd),
            ],
            DrawerPane::NativePanel => self.panel_items(cx),
            DrawerPane::QuickTrial => self.profile_items(cx),
            DrawerPane::Favorites => self.favorite_items(),
            DrawerPane::Notes => self.notes_subpane_items(),
            DrawerPane::Captures => self.captures_subpane_items(),
            DrawerPane::AudioOutputs => self.device_items(false),
            DrawerPane::Microphone => self.device_items(true),
            DrawerPane::DisplayModes => self.display_modes_items(),
            DrawerPane::Achievements | DrawerPane::Keyboard(_) => Vec::new(),
        }
    }

    fn scroll_pane_by(&self, delta_px: f32) {
        let cur = self.scroll.offset();
        let max_y = f32::from(self.scroll.max_offset().y).max(0.0);
        let next_y = (f32::from(cur.y) + delta_px).clamp(-max_y, 0.0);
        self.scroll.set_offset(point(cur.x, px(next_y)));
    }

    pub(crate) fn on_gamepad_input(&mut self, input: GamepadInput, cx: &mut Context<Self>) {
        if self.stack.current().is_keyboard() {
            self.handle_osk_input(input, cx);
            return;
        }
        let items = self.current_items(cx);
        self.stack.clamp_focus(items.len());
        let on_bar = items
            .get(self.stack.focused_row())
            .is_some_and(|item| item.row == DrawerRow::QuickBar);
        if on_bar && self.quick_input(input, cx) {
            return;
        }
        self.quick.end_reorder();
        let reading_history = matches!(
            self.stack.current(),
            DrawerPane::Notes | DrawerPane::Captures
        ) && self.stack.focused_row() + 1 == items.len();
        match input {
            GamepadInput::Guide => {
                self.physical_keyboard = false;
                (self.on_close)(cx);
            }
            GamepadInput::Back => self.go_back(cx),
            GamepadInput::Alt if self.stack.current() == DrawerPane::Root(DrawerTab::Menu) => {
                self.step_session(&DrawerRow::SessionHud, 1, cx);
            }
            GamepadInput::Search if self.stack.current() == DrawerPane::Root(DrawerTab::Menu) => {
                self.activate_row(DrawerRow::OpenNotes, cx);
            }
            GamepadInput::Alt
                if self.stack.current() == DrawerPane::Root(DrawerTab::Performance) =>
            {
                self.step_session(&DrawerRow::UndoSession, 1, cx)
            }
            GamepadInput::PrevPage if self.stack.current().is_root() => {
                let next = self.stack.root_tab().step(-1);
                self.select_tab(next, cx);
            }
            GamepadInput::NextPage if self.stack.current().is_root() => {
                let next = self.stack.root_tab().step(1);
                self.select_tab(next, cx);
            }
            GamepadInput::Up
                if items.is_empty() || (reading_history && self.scroll.offset().y < px(0.)) =>
            {
                self.scroll_pane_by(SCROLL_STEP_PX);
                cx.notify();
            }
            GamepadInput::Down if items.is_empty() || reading_history => {
                self.scroll_pane_by(-SCROLL_STEP_PX);
                cx.notify();
            }
            GamepadInput::Up if self.stack.move_focus(-1, items.len()) => {
                self.scroll.scroll_to_item(self.stack.focused_row());
                cx.notify();
            }
            GamepadInput::Down if self.stack.move_focus(1, items.len()) => {
                self.scroll.scroll_to_item(self.stack.focused_row());
                cx.notify();
            }
            GamepadInput::Left | GamepadInput::Right => {
                let step = if input == GamepadInput::Right { 1 } else { -1 };
                if let Some(item) = items.get(self.stack.focused_row()) {
                    let row = item.row.clone();
                    self.adjust_row(&row, step, cx);
                }
            }
            GamepadInput::Confirm => {
                if let Some(item) = items.get(self.stack.focused_row()) {
                    self.activate_row(item.row.clone(), cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn adjust_row(&mut self, row: &DrawerRow, step: isize, cx: &mut Context<Self>) {
        if let DrawerRow::Panel(control) = row {
            self.edit_panel(*control, step, false, cx)
        } else if let DrawerRow::Plan(action) = row {
            self.edit_plan(*action, step, false, cx)
        } else if matches!(row, DrawerRow::TrialFps | DrawerRow::TrialHud) {
            self.adjust_trial(row, step, cx);
        } else if let DrawerRow::Favorite(fav) = row {
            self.edit_favorite(*fav, step, cx);
        } else if !self.step_system_or_audio_row(row, step, cx) {
            self.step_perf_row(row, step, cx);
        }
    }

    pub(crate) fn activate_row(&mut self, row: DrawerRow, cx: &mut Context<Self>) {
        if self.handle_menu_or_game_action(&row, cx) {
            return;
        }
        if self.handle_system_or_audio_activate(&row, cx) {
            return;
        }
        match row {
            DrawerRow::QuickBar => {
                self.quick_input(GamepadInput::Confirm, cx);
            }
            DrawerRow::Panel(control) => self.edit_panel(control, 1, true, cx),
            DrawerRow::Plan(action) => self.edit_plan(action, 1, true, cx),
            DrawerRow::OpenTrial => self.open_trial(cx),
            DrawerRow::TrialFps | DrawerRow::TrialHud => self.adjust_trial(&row, 1, cx),
            DrawerRow::ApplyTrial => self.apply_trial(cx),
            DrawerRow::EditFavorites => {
                self.stack.push(DrawerPane::Favorites);
                self.scroll.scroll_to_item(0);
                cx.notify();
            }
            DrawerRow::Favorite(fav) => self.edit_favorite(fav, 0, cx),
            DrawerRow::OpenHudFps => {
                self.stack.push(DrawerPane::HudFps);
                self.scroll.scroll_to_item(0);
                cx.notify();
            }
            DrawerRow::OpenOptiScaler => {
                self.stack.push(DrawerPane::OptiScaler);
                self.scroll.scroll_to_item(0);
                cx.notify();
            }
            DrawerRow::Studio(super::studio::Control::Open(page)) => {
                self.stack.push(DrawerPane::Studio(page));
                self.scroll.scroll_to_item(0);
                cx.notify();
            }
            DrawerRow::OpenFrameGen => {
                self.stack.push(DrawerPane::FrameGen);
                self.scroll.scroll_to_item(0);
                cx.notify();
            }
            DrawerRow::OpenPostFx => {
                self.stack.push(DrawerPane::PostFx);
                self.scroll.scroll_to_item(0);
                cx.notify();
            }
            DrawerRow::SaveAndRestart(_) if self.can_restart() => self.ask_end(true, cx),
            other => {
                self.step_perf_row(&other, 1, cx);
            }
        }
    }
}

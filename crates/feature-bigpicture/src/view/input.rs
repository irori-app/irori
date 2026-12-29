//! Gamepad, keyboard and scroll-wheel input routing for Big Picture.

use gpui_kit::{App, Context, ScrollWheelEvent, Window};
use irori_ui::gamepad::{self, GamepadInput};
use irori_ui::models;
use irori_ui_bigpicture::hooks::SystemSheet;

use super::{
    BigPictureView, HomeFocus, LibraryFocus, NavKey, NavSnap, Overlay, PageNavKey, PageView, Tab,
    resolve_nav_cue, uses_shelf_rail,
};
use crate::layout::home::{Dir, grid_move, wall_step};
use crate::layout::wheel::WheelView;
use crate::layout::{GridStep, HomeLayout, grid_step};
use crate::model::{Chip, StatusFilter, cycle};

impl BigPictureView {
    /// What a navigation sound follows: where the focus is and what is
    /// open.
    pub(super) fn nav_key(&self, cx: &App) -> NavKey {
        NavKey {
            tab: self.tab,
            quick_tab: self.quick_tab(cx),
            page: self.page.as_ref().map(|p| PageNavKey {
                id: p.id.clone(),
                view: p.view,
                zone: p.zone,
                bar_ix: p.bar_ix,
                opt_tab: p.opt_tab,
                opt_focus: p.opt_focus,
                opt_ix: p.opt_ix,
                ach_focus: p.ach_focus,
                ach_rail_ix: p.ach_rail_ix,
                ach_ix: p.ach_ix,
                news_focus: p.news_focus,
                news_ix: p.news_ix,
                lightbox: p.screenshot_lightbox,
            }),
            flags: (
                self.show_log,
                self.look.editor.is_some(),
                self.active_osk().is_some(),
            ),
            overlay: self.overlay.clone(),
            picker_ix: self.tuning.as_ref().and_then(|t| t.picker_ix(cx)),
            file_picker_ix: self.file_picker.as_ref().map(|p| p.ix),
            transfer_sheet_ix: self.store.as_ref().and_then(|s| s.transfer_sheet_ix(cx)),
            welcome: self.welcome,
            empty_ix: self.empty_ix,
            grid: self.grid.clone(),
            home_focus: self.home_focus,
            library_focus: self.library.focus,
            library_ix: self.library.ix,
        }
    }

    /// Emit a semantic tactile cue: inside gamepad/keyboard `on_input` it
    /// overrides the generic transition cue so only one sound plays; on mouse
    /// clicks it plays immediately.
    pub(crate) fn emit_cue(&mut self, cue: crate::nav_sound::Cue, cx: &gpui_kit::App) {
        if self.in_gamepad_input {
            self.explicit_cue = Some(cue);
        } else {
            crate::nav_sound::play(cue, cx);
        }
    }

    fn nav_snap(&self, cx: &App) -> NavSnap {
        let overlay_is_modal =
            self.overlay.is_some() && !matches!(self.overlay, Some(Overlay::Menu { .. }));
        NavSnap {
            osk_or_search: self.active_osk().is_some()
                || self.home_search.searching
                || self.library.searching
                || self.log_filter.editing,
            has_overlay: self.overlay.is_some(),
            overlay_is_modal,
            perf_tab: self.tuning.as_ref().and_then(|t| t.perf_tab(cx)),
        }
    }

    pub(super) fn on_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // While the startup splash is active, swallow all controller inputs so
        // nothing leaks to Home; only deliberate action buttons after the
        // anti-bounce grace period dismiss the splash (Guide/stick never do).
        if self.intro.is_some() {
            if super::intro::is_skip_gamepad_input(input) {
                self.try_skip_intro(cx);
            }
            return;
        }
        // The launch splash covers everything: B skips it, the rest would
        // act on screens the user can't see.
        if self.launch_splash.is_some() {
            if input == GamepadInput::Back {
                self.skip_launch_splash(cx);
            }
            return;
        }
        // Interactive screensaver: Slideshow supports browsing slides and
        // opening the shown game; any other input wakes without leaking.
        if self.handle_idle_input(input, cx) {
            return;
        }
        if self.note_input(cx) {
            return;
        }
        self.last_input_source = irori_ui_bigpicture::gamepad_ext::last_input_source();
        let before = self.nav_key(cx);
        let snap_before = self.nav_snap(cx);
        let editing = self.look.editor.is_some() || self.active_osk().is_some();
        self.in_gamepad_input = true;
        self.explicit_cue = None;
        self.route_input(input, window, cx);
        self.in_gamepad_input = false;
        let explicit = self.explicit_cue.take();
        let snap_after = self.nav_snap(cx);
        let cue = explicit.or_else(|| {
            resolve_nav_cue(
                input,
                &snap_before,
                &snap_after,
                before != self.nav_key(cx),
                editing,
            )
        });
        if let Some(cue) = cue {
            crate::nav_sound::play(cue, cx);
        }
    }

    pub(super) fn route_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if input == GamepadInput::Guide {
            if self.overlay.is_some() {
                self.dismiss_transient_overlays(cx);
            } else if self.welcome.is_some() {
                if irori_core::platform::in_standalone_session() {
                    self.finish_welcome(cx);
                    self.open_menu(cx);
                } else {
                    crate::exit_big_picture(cx);
                }
            } else {
                self.open_menu(cx);
            }
            return;
        }
        if self.media_panel.osk.is_some() {
            self.osk_input(input, window, cx);
        } else if self.welcome.is_some() {
            self.welcome_input(input, window, cx);
        } else if let Some(overlay) = self.overlay.clone() {
            self.overlay_input(overlay, input, window, cx);
        } else if self.look.editor.is_some() {
            self.editor_input(input, window, cx);
        } else if self.active_osk().is_some() {
            self.osk_input(input, window, cx);
        } else if input == GamepadInput::Menu {
            if self
                .menu_guard_until
                .is_some_and(|until| std::time::Instant::now() < until)
            {
                return;
            }
            self.open_menu(cx);
        } else if models(cx).library.read(cx).snapshot.games.is_empty() {
            self.empty_input(input, window, cx);
        } else if self.page.is_some() {
            self.page_input(input, window, cx);
        } else if matches!(input, GamepadInput::PrevPage | GamepadInput::NextPage) {
            let delta = if input == GamepadInput::NextPage {
                1
            } else {
                -1
            };
            self.set_tab(
                super::row_helpers::cycle_slice(&Tab::ALL, self.tab, delta),
                cx,
            );
        } else {
            match self.tab {
                Tab::Home => self.home_input(input, window, cx),
                Tab::Library => self.library_input(input, window, cx),
            }
        }
    }

    /// Open the unified left Irori sidebar on its Menu tab.
    pub(super) fn open_menu(&mut self, cx: &mut Context<Self>) {
        self.open_quick_access(irori_ui_bigpicture::quick_types::QuickTab::Menu, cx);
    }

    pub(crate) fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.hearth_index = None;
            self.tab = tab;
            // Replacing the task also cancels a previous cue on fast shoulder repeats.
            self.tab_cue = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1100))
                    .await;
                if let Err(e) = this.update(cx, |this, cx| {
                    this.tab_cue = None;
                    cx.notify();
                }) {
                    tracing::debug!("tab cue dismissed after view close: {e}");
                }
            }));
            self.home_focus = HomeFocus::Games;
            self.library.osk = None;
            self.reset_home_search_state();
            self.emit_cue(crate::nav_sound::Cue::Tab, cx);
            self.after_focus_change(cx);
        }
    }

    fn home_input(&mut self, input: GamepadInput, window: &mut Window, cx: &mut Context<Self>) {
        if self.hearth_index.is_some() && self.handle_hearth_index(input, cx) {
            return;
        }
        if input == GamepadInput::Search {
            self.open_home_search(window, cx);
            return;
        }
        if matches!(input, GamepadInput::PrevTrigger | GamepadInput::NextTrigger) {
            let delta = if input == GamepadInput::NextTrigger {
                1
            } else {
                -1
            };
            self.step_home_shelf(delta, window, cx);
            return;
        }
        if self.no_home_matches() {
            if matches!(input, GamepadInput::Confirm | GamepadInput::Back) {
                self.clear_home_search(window, cx);
            }
            return;
        }
        let layout = self.look.layout();
        if uses_shelf_rail(layout) || self.hearth_shelves() {
            match self.home_focus {
                HomeFocus::ShelfBar => {
                    match input {
                        GamepadInput::Left | GamepadInput::Right => {
                            self.clear_home_search(window, cx);
                            let lens = self.lens();
                            let mv = if input == GamepadInput::Left {
                                crate::grid::GridMove::Up
                            } else {
                                crate::grid::GridMove::Down
                            };
                            if self.grid.apply(mv, &lens) {
                                self.after_focus_change(cx);
                            }
                        }
                        GamepadInput::Down | GamepadInput::Confirm | GamepadInput::Back => {
                            self.home_focus = HomeFocus::Games;
                            cx.notify();
                        }
                        _ => {}
                    }
                    return;
                }
                HomeFocus::DockBar(ix) => {
                    let count = super::dock::DockAction::ALL.len();
                    match input {
                        GamepadInput::Left => {
                            self.home_focus = HomeFocus::DockBar(ix.saturating_sub(1));
                            cx.notify();
                        }
                        GamepadInput::Right => {
                            self.home_focus = HomeFocus::DockBar((ix + 1).min(count - 1));
                            cx.notify();
                        }
                        GamepadInput::Up | GamepadInput::Back => {
                            self.home_focus = HomeFocus::Games;
                            cx.notify();
                        }
                        GamepadInput::Confirm | GamepadInput::Alt => {
                            self.activate_dock_action(ix, window, cx);
                        }
                        _ => {}
                    }
                    return;
                }
                HomeFocus::Games if layout != HomeLayout::Tiles => match input {
                    GamepadInput::Up => {
                        if self.rows.len() > 1 {
                            self.home_focus = HomeFocus::ShelfBar;
                            cx.notify();
                        }
                        return;
                    }
                    GamepadInput::Down => {
                        if self.hearth_index_enabled() {
                            self.open_hearth_index(cx);
                        } else if layout == HomeLayout::Dock {
                            self.home_focus = HomeFocus::DockBar(0);
                            cx.notify();
                        }
                        return;
                    }
                    _ => {}
                },
                HomeFocus::Games => {}
            }
        }

        let dir = match input {
            GamepadInput::Up => Dir::Up,
            GamepadInput::Down => Dir::Down,
            GamepadInput::Left => Dir::Left,
            GamepadInput::Right => Dir::Right,
            GamepadInput::Confirm => {
                if let Some(id) = self.tab_game().map(|g| g.id()) {
                    self.open_page(id, cx);
                }
                return;
            }
            GamepadInput::Alt => {
                self.quick_action(window, cx);
                return;
            }
            GamepadInput::Back => {
                if !self.home_search.query.is_empty() || self.home_search.row_id.is_some() {
                    self.clear_home_search(window, cx);
                }
                return;
            }
            _ => return,
        };
        let prev_row = self.home_focused().map(|(r, _)| r);
        let lens = self.lens();
        let moved = if layout == HomeLayout::Wall {
            let cols = self.metrics(window).wall().cols;
            match self
                .grid
                .focused(&lens)
                .and_then(|focus| wall_step(&lens, cols, focus, dir))
            {
                Some((row, col)) => {
                    self.grid.set(row, col, &lens);
                    true
                }
                None => false,
            }
        } else if layout == HomeLayout::Tiles {
            let cols = Self::tiles_cols(self.metrics(window));
            let step = match dir {
                Dir::Up => GridStep::Up,
                Dir::Down => GridStep::Down,
                Dir::Left => GridStep::Left,
                Dir::Right => GridStep::Right,
            };
            match self.grid.focused(&lens) {
                Some((row, col)) => {
                    let len = lens.get(row).copied().unwrap_or(0);
                    match grid_step(col, len, cols, step) {
                        Some(next) => {
                            self.grid.set(row, next, &lens);
                            true
                        }
                        None if dir == Dir::Up && self.rows.len() > 1 => {
                            self.home_focus = HomeFocus::ShelfBar;
                            cx.notify();
                            false
                        }
                        None => false,
                    }
                }
                None => false,
            }
        } else {
            self.grid.apply(grid_move(layout, dir), &lens)
        };
        if moved {
            if self.grid.focused(&lens).map(|(r, _)| r) != prev_row {
                self.clear_home_search(window, cx);
            }
            self.after_focus_change(cx);
        }
    }

    fn library_input(&mut self, input: GamepadInput, window: &mut Window, cx: &mut Context<Self>) {
        if input == GamepadInput::Search {
            let from_controller = self.last_input_source == gamepad::InputSource::Controller;
            self.activate_chip(Chip::Search, from_controller, window, cx);
            return;
        }
        let len = self.library.games.len();
        match self.library.focus {
            LibraryFocus::Chips(chip) => match input {
                GamepadInput::Left => {
                    self.set_library_focus(LibraryFocus::Chips(chip.saturating_sub(1)), cx)
                }
                GamepadInput::Right => self.set_library_focus(
                    LibraryFocus::Chips((chip + 1).min(Chip::ALL.len() - 1)),
                    cx,
                ),
                GamepadInput::Down if len > 0 => self.set_library_focus(LibraryFocus::Grid, cx),
                GamepadInput::Confirm | GamepadInput::Alt => {
                    let from_controller =
                        self.last_input_source == gamepad::InputSource::Controller;
                    self.activate_chip(
                        Chip::ALL[chip.min(Chip::ALL.len() - 1)],
                        from_controller,
                        window,
                        cx,
                    )
                }
                GamepadInput::Back if len > 0 => self.set_library_focus(LibraryFocus::Grid, cx),
                GamepadInput::Back => self.set_tab(Tab::Home, cx),
                _ => {}
            },
            LibraryFocus::Grid => {
                let cols = self.metrics(window).grid_cols;
                let step = match input {
                    GamepadInput::Up => GridStep::Up,
                    GamepadInput::Down => GridStep::Down,
                    GamepadInput::Left => GridStep::Left,
                    GamepadInput::Right => GridStep::Right,
                    GamepadInput::Confirm => {
                        if let Some(id) = self.tab_game().map(|g| g.id()) {
                            self.open_page(id, cx);
                        }
                        return;
                    }
                    GamepadInput::Alt => {
                        self.quick_action(window, cx);
                        return;
                    }
                    GamepadInput::Back => {
                        self.set_tab(Tab::Home, cx);
                        return;
                    }
                    _ => return,
                };
                match grid_step(self.library.ix, len, cols, step) {
                    Some(ix) => {
                        self.library.ix = ix;
                        self.after_focus_change(cx);
                    }
                    None if step == GridStep::Up || len == 0 => {
                        self.set_library_focus(LibraryFocus::Chips(0), cx)
                    }
                    None => {}
                }
            }
        }
    }

    pub(super) fn set_library_focus(&mut self, focus: LibraryFocus, cx: &mut Context<Self>) {
        if self.library.games.is_empty() && focus == LibraryFocus::Grid {
            return;
        }
        self.library.focus = focus;
        cx.notify();
    }

    /// Confirm on a chip: the next value of Show, Sort or Install, or search
    /// (on-screen virtual keyboard when activated from a controller, else the
    /// native keyboard search field).
    pub(super) fn activate_chip(
        &mut self,
        chip: Chip,
        from_controller: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library.focus =
            LibraryFocus::Chips(Chip::ALL.iter().position(|c| *c == chip).unwrap_or(0));
        match chip {
            Chip::Show => {
                let (snapshot, user) = {
                    let lib = models(cx).library.read(cx);
                    (lib.snapshot.clone(), lib.user.clone())
                };
                let achievements = irori_ui::backend(cx).cached_achievement_index();
                let options = self.show_options(&snapshot, &user, &achievements);
                let filter = &mut self.library.filter;
                filter.show = cycle(&options, filter.show.clone());
            }
            Chip::Sort => {
                let filter = &mut self.library.filter;
                filter.sort = cycle(&crate::model::Sort::ALL, filter.sort)
            }
            Chip::Status => {
                let filter = &mut self.library.filter;
                filter.status = cycle(&StatusFilter::ALL, filter.status)
            }
            Chip::Search => {
                if from_controller {
                    self.open_osk(cx);
                } else {
                    self.library.osk = None;
                    self.library.searching = true;
                    self.library.search.update(cx, |s, cx| s.focus(window, cx));
                }
            }
        }
        // `refresh` keeps the focused game when the new list still has it.
        self.refresh(cx);
        self.after_focus_change(cx);
    }

    /// Leave the search field for the grid (or the chips when nothing
    /// matches).
    pub(super) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.library.searching {
            return;
        }
        self.library.searching = false;
        let q = self.library.filter.query.clone();
        if !q.is_empty() {
            self.record_recent_search(&q, cx);
        }
        self.focus.focus(window, cx);
        self.library.focus = if self.library.games.is_empty() {
            LibraryFocus::Chips(Chip::ALL.len() - 1)
        } else {
            LibraryFocus::Grid
        };
        cx.notify();
    }

    fn page_input(&mut self, input: GamepadInput, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.page_game(cx) else {
            self.page = None;
            cx.notify();
            return;
        };
        // Full-screen screenshot lightbox intercepts navigation before anything else
        // (supports D-pad Left/Right, left analog stick, and LB/RB shoulders).
        if let Some(lb_ix) = self.page.as_ref().and_then(|p| p.screenshot_lightbox) {
            let extra = self.page.as_ref().and_then(|p| p.extras.extra.as_ref());
            let total = super::page::overview_screenshots(&game, extra).len();
            if let Some(page) = &mut self.page {
                match input {
                    GamepadInput::Left
                    | GamepadInput::PrevPage
                    | GamepadInput::Right
                    | GamepadInput::NextPage
                        if total > 0 =>
                    {
                        let fwd = matches!(input, GamepadInput::Right | GamepadInput::NextPage);
                        let next = if fwd { lb_ix + 1 } else { lb_ix + total - 1 } % total;
                        page.screenshot_lightbox = Some(next);
                        page.screenshot_ix = next;
                    }
                    GamepadInput::Back | GamepadInput::Confirm | GamepadInput::Menu => {
                        page.screenshot_lightbox = None;
                    }
                    _ => {}
                }
            }
            cx.notify();
            return;
        }
        let view = self.page.as_ref().map_or(PageView::Hero, |p| p.view);
        match view {
            PageView::Hero => self.hero_page_input(input, &game, window, cx),
            PageView::Options => self.options_input(input, &game, window, cx),
        }
    }

    fn overlay_input(
        &mut self,
        overlay: Overlay,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match overlay {
            Overlay::PowerMenu { ix } => self.power_menu_input(ix, input, window, cx),
            Overlay::DisplaySheet => {
                self.with_bridge(Some(window), cx, |this, w, cx| {
                    if let (Some(t), Some(w)) = (this.tuning.as_ref(), w.as_deref_mut()) {
                        t.system_sheet_input(SystemSheet::Display, input, w, cx);
                    }
                });
            }
            Overlay::WifiSheet => {
                self.with_bridge(Some(window), cx, |this, w, cx| {
                    if let (Some(t), Some(w)) = (this.tuning.as_ref(), w.as_deref_mut()) {
                        t.system_sheet_input(SystemSheet::Wifi, input, w, cx);
                    }
                });
            }
            Overlay::BluetoothSheet => {
                self.with_bridge(Some(window), cx, |this, w, cx| {
                    if let (Some(t), Some(w)) = (this.tuning.as_ref(), w.as_deref_mut()) {
                        t.system_sheet_input(SystemSheet::Bluetooth, input, w, cx);
                    }
                });
            }
            Overlay::GameOsk => {
                self.with_bridge(Some(window), cx, |this, w, cx| {
                    if let (Some(t), Some(w)) = (this.tuning.as_ref(), w.as_deref_mut()) {
                        t.system_sheet_input(SystemSheet::GameOsk, input, w, cx);
                    }
                });
            }
            Overlay::Prefixes => {
                self.with_bridge(Some(window), cx, |this, w, cx| {
                    if let (Some(t), Some(w)) = (this.tuning.as_ref(), w.as_deref_mut()) {
                        t.system_sheet_input(SystemSheet::Prefixes, input, w, cx);
                    }
                });
            }
            Overlay::Power { action, choice } => match two_choice_step(input, choice) {
                Some(TwoChoice::Toggle(c)) => {
                    self.overlay = Some(Overlay::Power { action, choice: c })
                }
                Some(TwoChoice::Confirm) => self.power(action, window, cx),
                Some(TwoChoice::Close) => self.overlay = None,
                None => {}
            },
            Overlay::DeleteTheme { id, choice } => match two_choice_step(input, choice) {
                Some(TwoChoice::Toggle(c)) => {
                    self.overlay = Some(Overlay::DeleteTheme { id, choice: c });
                }
                Some(TwoChoice::Confirm) => {
                    self.overlay = None;
                    self.delete_theme(id, window, cx);
                }
                Some(TwoChoice::Close) => self.overlay = None,
                None => {}
            },
            Overlay::Uninstall { id, choice } => {
                self.uninstall_sheet_input(id, choice, input, window, cx);
            }
            Overlay::ChooseExecutable {
                id,
                title,
                candidates,
                loading,
                ix,
                retry_verbose,
            } => self.handle_exe_picker_input(
                input,
                id,
                title,
                candidates,
                loading,
                ix,
                retry_verbose,
                window,
                cx,
            ),
            Overlay::InstallSheet { ix } => {
                self.install_sheet_input(ix, input, window, cx);
            }
            Overlay::ManageGame { id, ix } => {
                self.manage_sheet_input(id, ix, input, window, cx);
            }
            Overlay::FilePicker => {
                self.file_picker_input(input, window, cx);
            }
            Overlay::TransferSheet => {
                self.with_bridge(Some(window), cx, |this, w, cx| {
                    if let (Some(s), Some(w)) = (this.store.as_ref(), w.as_deref_mut()) {
                        s.transfer_sheet_input(input, w, cx);
                    }
                });
            }
            Overlay::ModStore => {
                self.with_bridge(Some(window), cx, |this, w, cx| {
                    if let (Some(s), Some(w)) = (this.store.as_ref(), w.as_deref_mut()) {
                        s.mod_store_input(input, w, cx);
                    }
                });
            }
            Overlay::MediaActivity => {
                let compact = self.metrics(window).compact;
                self.with_bridge(Some(window), cx, |this, w, cx| {
                    if let (Some(s), Some(w)) = (this.store.as_ref(), w.as_deref_mut()) {
                        s.media_activity_input(input, compact, w, cx);
                    }
                });
            }
            Overlay::PerfStudio => {
                self.with_bridge(Some(window), cx, |this, w, cx| {
                    if let (Some(t), Some(w)) = (this.tuning.as_ref(), w.as_deref_mut()) {
                        t.perf_studio_input(input, w, cx);
                    }
                });
            }
            Overlay::HudCustomizer => {
                self.with_bridge(Some(window), cx, |this, _, cx| {
                    if let Some(t) = this.tuning.as_ref() {
                        t.hud_customizer_input(input, cx);
                    }
                });
            }
            Overlay::Picker => {
                self.with_bridge(Some(window), cx, |this, w, cx| {
                    if let (Some(t), Some(w)) = (this.tuning.as_ref(), w.as_deref_mut()) {
                        t.picker_input(input, w, cx);
                    }
                });
            }
            Overlay::Menu { ix } => {
                if self.quick_access.is_some() {
                    self.with_bridge(Some(window), cx, |this, w, cx| {
                        if let (Some(qa), Some(w)) = (this.quick_access.as_ref(), w.as_deref_mut())
                        {
                            qa.handle_input(ix, input, w, cx);
                        }
                    });
                } else if matches!(input, GamepadInput::Back | GamepadInput::Menu) {
                    self.overlay = None;
                }
            }
        }
        cx.notify();
    }

    /// Wheel or touchpad travel, turned into the moves the controller
    /// makes (see [`crate::layout::wheel`]), so the view scrolls by the
    /// spring that follows the focus and never past an end. On a game's
    /// page and in the quick menu it moves through their rows (vertical
    /// only: sideways there would change a row's value).
    pub(super) fn on_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing = self.look.editor.as_ref().is_some_and(|e| {
            e.pane == super::editor::EditorPane::Settings && self.overlay.is_none()
        });
        if (self.look.editor.is_some() && !editing)
            || (self.page.is_some() && self.overlay.is_none())
            || matches!(self.overlay, Some(Overlay::Picker))
        {
            return;
        }
        let view = if editing || self.page.is_some() || self.overlay.is_some() {
            WheelView::Rows
        } else {
            match self.tab {
                Tab::Home if self.hearth_shelves() && self.hearth_index.is_none() => {
                    WheelView::Strip
                }
                Tab::Home => WheelView::Home(self.look.layout()),
                Tab::Library => WheelView::Grid,
            }
        };
        let delta = event.delta.pixel_delta(window.line_height());
        for dir in self
            .wheel
            .feed(view, f32::from(delta.x), f32::from(delta.y))
        {
            if view == WheelView::Grid && self.library.focus != LibraryFocus::Grid {
                break;
            }
            let input = match dir {
                Dir::Up => GamepadInput::Up,
                Dir::Down => GamepadInput::Down,
                Dir::Left => GamepadInput::Left,
                Dir::Right => GamepadInput::Right,
            };
            self.on_input(input, window, cx);
        }
    }
}

enum TwoChoice {
    Toggle(usize),
    Confirm,
    Close,
}

fn two_choice_step(input: GamepadInput, choice: usize) -> Option<TwoChoice> {
    match input {
        GamepadInput::Up | GamepadInput::Down | GamepadInput::Left | GamepadInput::Right => {
            Some(TwoChoice::Toggle(1 - choice.min(1)))
        }
        GamepadInput::Confirm | GamepadInput::Alt => Some(if choice == 1 {
            TwoChoice::Confirm
        } else {
            TwoChoice::Close
        }),
        GamepadInput::Back | GamepadInput::Menu => Some(TwoChoice::Close),
        _ => None,
    }
}

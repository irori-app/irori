//! Unified 5-tab Quick Access sidebar entity (`Menu`, `Performance`,
//! `Audio`, `Controllers`, `System`), mounted by `BigPictureView` via
//! `irori_ui_bigpicture::hooks::BpHooks`.

pub(crate) mod actions;
mod customize;
pub(crate) mod media;
pub(crate) mod rows;
mod sections;
pub(crate) mod view;
mod volume;

use std::rc::Rc;

use gpui_kit::{AnyElement, App, AppContext as _, Entity, ScrollHandle, Task, Window};
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::hooks::{BpHost, BpHostAction, QuickAccessController, register_hooks};
use irori_ui_bigpicture::layout::Metrics;
pub use irori_ui_bigpicture::quick_types::{
    BG_FPS_CAPS, CONFIRM_BUTTON_ALL, GLYPH_STYLE_ALL, LAUNCH_SPLASH_ALL, NAV_SOUNDS_ALL, QuickRow,
    QuickTab, STARTUP_INTRO_ALL, confirm_button_label, glyph_style_label, launch_splash_value_key,
    nav_sounds_label, startup_intro_value_key, step_bg_fps_cap, step_confirm_button,
    step_glyph_style, step_launch_splash, step_remap_profile, step_startup_intro,
};
use irori_ui_bigpicture::types::{Hint, Overlay};

/// Stateful GPUI entity backing Big Picture's 5-tab Quick Access drawer.
pub struct QuickAccessDrawer {
    #[doc(hidden)]
    pub tab: QuickTab,
    customizing: bool,
    volume: volume::SystemVolume,
    pub(crate) host: BpHost,
    pub(crate) qa_scroll: ScrollHandle,
    pub(crate) desktop_apps: irori_ui_bigpicture::desktop_apps::DesktopAppsOverlayState,
    pub(crate) desktop_apps_scroll: ScrollHandle,
    pub(crate) _desktop_apps_task: Option<Task<()>>,
    pending_end: Option<(irori_core::GameId, std::time::Instant, bool)>,
    focus_anchor: Option<(QuickTab, usize, QuickRow)>,
}

impl QuickAccessDrawer {
    pub fn new(host: BpHost) -> Self {
        Self {
            tab: QuickTab::Menu,
            customizing: false,
            volume: Default::default(),
            host,
            qa_scroll: ScrollHandle::new(),
            desktop_apps: Default::default(),
            desktop_apps_scroll: ScrollHandle::new(),
            _desktop_apps_task: None,
            focus_anchor: None,
            pending_end: None,
        }
    }

    // Keep the same command selected when a download or game appears.
    // If it vanished, do not dispatch the input to its new neighbour.
    fn resolve_focus(&self, raw: usize, rows: &[QuickRow]) -> Option<usize> {
        if let Some((tab, ix, row)) = &self.focus_anchor
            && *tab == self.tab
            && *ix == raw
        {
            return rows.iter().position(|candidate| match (candidate, row) {
                (QuickRow::OpenWindowRow(a), QuickRow::OpenWindowRow(b)) => a.id == b.id,
                (
                    QuickRow::Menu(irori_ui_bigpicture::model::MenuItem::InterfaceSize(_)),
                    QuickRow::Menu(irori_ui_bigpicture::model::MenuItem::InterfaceSize(_)),
                ) => true,
                _ => candidate == row,
            });
        }
        (raw < rows.len()).then_some(raw)
    }

    #[doc(hidden)]
    pub fn rows_now(&self, cx: &App) -> Vec<QuickRow> {
        let snap = self.host.read_snapshot(cx);
        self.quick_rows(&snap, cx)
    }

    #[doc(hidden)]
    pub fn activate_row(
        &mut self,
        row: QuickRow,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.activate_quick_row(row, window, cx);
    }

    #[doc(hidden)]
    pub fn change_row(
        &mut self,
        row: QuickRow,
        step: isize,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.change_quick_row(row, step, window, cx);
    }
}

struct QuickAccessHandle(Entity<QuickAccessDrawer>);

/// Downcast a mounted [`QuickAccessController`] back to its [`QuickAccessDrawer`] entity.
#[doc(hidden)]
pub fn entity(ctrl: &dyn QuickAccessController) -> Option<Entity<QuickAccessDrawer>> {
    ctrl.as_any()
        .downcast_ref::<QuickAccessHandle>()
        .map(|h| h.0.clone())
}

impl QuickAccessController for QuickAccessHandle {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn tab(&self, cx: &App) -> QuickTab {
        self.0.read(cx).tab
    }

    fn set_tab(&self, tab: QuickTab, cx: &mut App) {
        self.0.update(cx, |drawer, cx| {
            if tab != drawer.tab {
                drawer.customizing = false;
                drawer.focus_anchor = None;
            } else if drawer.customizing
                && let Some((_, raw, _)) = &mut drawer.focus_anchor
            {
                // The file picker returns to Menu with raw index zero.
                *raw = 0;
            }
            drawer.tab = tab;
            cx.notify();
        });
    }

    fn on_open(&self, tab: QuickTab, cx: &mut App) {
        self.0.update(cx, |drawer, cx| {
            drawer.open_quick_access(tab, cx);
        });
    }

    fn handle_input(&self, ix: usize, input: GamepadInput, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |drawer, cx| {
            drawer.handle_input(ix, input, window, cx);
        });
    }

    fn render(&self, ix: usize, c: Colors, m: Metrics, cx: &mut App) -> AnyElement {
        self.0
            .update(cx, |drawer, cx| drawer.render_quick_access(ix, c, m, cx))
    }

    fn hints(&self, ix: usize, cx: &App) -> Vec<Hint> {
        let drawer = self.0.read(cx);
        let snap = drawer.host.read_snapshot(cx);
        let rows = drawer.quick_rows(&snap, cx);
        let focused_row = drawer.resolve_focus(ix, &rows).and_then(|i| rows.get(i));
        drawer.row_hints(&snap, focused_row)
    }

    fn open_desktop_apps(&self, cx: &mut App) {
        self.0
            .update(cx, |drawer, cx| drawer.open_desktop_apps_overlay(cx));
    }

    fn desktop_apps_input(&self, input: GamepadInput, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |drawer, cx| {
            drawer.handle_desktop_apps_input(input, window, cx)
        });
    }

    fn render_desktop_apps(&self, c: Colors, m: Metrics, cx: &mut App) -> AnyElement {
        self.0.update(cx, |drawer, cx| {
            drawer.render_desktop_apps_overlay(c, m, cx)
        })
    }

    fn desktop_apps_hints(&self, cx: &App) -> Vec<Hint> {
        self.0.read(cx).desktop_apps_overlay_hints()
    }
}

impl QuickAccessDrawer {
    fn row_hints(
        &self,
        snap: &irori_ui_bigpicture::hooks::BpHostSnapshot,
        focused_row: Option<&QuickRow>,
    ) -> Vec<Hint> {
        use GamepadInput::*;
        let one = |k, key| (vec![k], t(key));
        let pair = |a, b, key| (vec![a, b], t(key));
        if let Some(QuickRow::OpenWindowRow(win)) = focused_row
            && snap.system_hub.confirm_close_window.as_ref() == Some(&win.id)
        {
            return vec![
                one(Confirm, "bigpicture.hint.close"),
                one(Back, "bigpicture.hint.cancel"),
            ];
        }
        let mut out = Vec::new();
        let volume_unavailable =
            focused_row == Some(&QuickRow::SystemVolume) && self.volume.value.is_none();
        if !volume_unavailable && focused_row.is_some_and(QuickRow::has_value) {
            out.push(pair(Left, Right, "bigpicture.hint.change"));
        }
        let confirm = match focused_row {
            Some(QuickRow::SystemVolume) => match self.volume.value {
                Some(v) if v.muted => "ui.trailer.unmute",
                Some(_) => "ui.trailer.mute",
                None => "bigpicture.bluetooth.refresh",
            },
            Some(QuickRow::ResumeGame(_)) => "bigpicture.action.resume",
            _ => "bigpicture.hint.select",
        };
        out.extend([one(Confirm, confirm), one(Back, "bigpicture.hint.back")]);
        if matches!(focused_row, Some(QuickRow::OpenWindowRow(_))) {
            out.push(one(Alt, "bigpicture.quick.close_window"));
        }
        out
    }
}

/// Register the [`QuickAccessDrawer`] factory and Linux `EVIOCGRAB` lease hook
/// with `irori_ui_bigpicture::hooks`.
pub fn install_hooks(cx: &mut App) {
    register_hooks(
        |hooks| {
            hooks.quick_access = Some(Rc::new(|host, _window, cx| {
                let entity = cx.new(|_| QuickAccessDrawer::new(host));
                Box::new(QuickAccessHandle(entity))
            }));
            hooks.start_grab = Some(Rc::new(crate::gamepad::start_grab));
        },
        cx,
    );
}

impl QuickAccessDrawer {
    fn set_customizing(&mut self, open: bool, cx: &mut gpui_kit::Context<Self>) {
        self.customizing = open;
        let rows = self.rows_now(cx);
        let ix = if open {
            0
        } else {
            rows.iter()
                .position(|r| *r == QuickRow::Customize)
                .unwrap_or(0)
        };
        self.focus_anchor = rows.get(ix).cloned().map(|row| (self.tab, ix, row));
        self.host.set_overlay(Some(Overlay::Menu { ix }), cx);
        self.qa_scroll.scroll_to_item(ix);
        cx.notify();
    }

    fn handle_input(
        &mut self,
        ix: usize,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let snap = self.host.read_snapshot(cx);
        let rows = self.quick_rows(&snap, cx);
        if self.pending_end.is_some()
            && matches!(
                input,
                GamepadInput::Back
                    | GamepadInput::Menu
                    | GamepadInput::PrevPage
                    | GamepadInput::NextPage
            )
        {
            self.open_quick_access(self.tab, cx);
            return;
        }
        if self.customizing {
            match input {
                GamepadInput::Back => return self.set_customizing(false, cx),
                GamepadInput::PrevPage | GamepadInput::NextPage => return,
                _ => {}
            }
        }
        let last = rows.len().saturating_sub(1);
        let Some(ix) = self.resolve_focus(ix, &rows) else {
            self.focus_anchor = None;
            self.host.set_overlay(Some(Overlay::Menu { ix: 0 }), cx);
            cx.notify();
            return;
        };
        match input {
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                let step = if input == GamepadInput::NextPage {
                    1
                } else {
                    -1
                };
                self.host
                    .run_action(BpHostAction::SetConfirmCloseWindow(None), window, cx);
                self.focus_anchor = None;
                self.tab =
                    self.tab
                        .step_visible(step, snap.has_bp_tuning, snap.enhancer_restart_needed);
                if self.tab == QuickTab::Audio {
                    self.volume.invalidate();
                    self.host.refresh_outputs(cx);
                }
                if self.tab == QuickTab::System {
                    self.host
                        .run_action(BpHostAction::RefreshSystemHub, window, cx);
                }
                self.host.set_overlay(Some(Overlay::Menu { ix: 0 }), cx);
                self.qa_scroll.scroll_to_item(0);
            }
            GamepadInput::Up | GamepadInput::Down => {
                self.host
                    .run_action(BpHostAction::SetConfirmCloseWindow(None), window, cx);
                let next = if input == GamepadInput::Up {
                    ix.saturating_sub(1)
                } else {
                    (ix + 1).min(last)
                };
                self.focus_anchor = rows.get(next).cloned().map(|row| (self.tab, next, row));
                self.host.set_overlay(Some(Overlay::Menu { ix: next }), cx);
                self.qa_scroll.scroll_to_item(next);
            }
            GamepadInput::Confirm => {
                if let Some(row) = rows.get(ix).cloned() {
                    self.activate_quick_row(row, window, cx);
                }
            }
            GamepadInput::Alt => {
                if let Some(row) = rows.get(ix).cloned() {
                    match row {
                        QuickRow::OpenWindowRow(win) => {
                            self.host.run_action(
                                BpHostAction::SetConfirmCloseWindow(Some(win.id)),
                                window,
                                cx,
                            );
                        }
                        QuickRow::ConfirmEnd(..)
                        | QuickRow::StopGame(_)
                        | QuickRow::RestartRunningGame(_) => {}
                        other => self.activate_quick_row(other, window, cx),
                    }
                }
            }
            GamepadInput::Left | GamepadInput::Right => {
                if let Some(row) = rows.get(ix).cloned()
                    && row.has_value()
                {
                    let step = if input == GamepadInput::Right { 1 } else { -1 };
                    self.change_quick_row(row, step, window, cx);
                }
            }
            GamepadInput::Back => {
                if snap.system_hub.confirm_close_window.is_some() {
                    self.host
                        .run_action(BpHostAction::SetConfirmCloseWindow(None), window, cx);
                } else {
                    self.host.set_overlay(None, cx);
                }
            }
            GamepadInput::Menu => {
                self.host
                    .run_action(BpHostAction::SetConfirmCloseWindow(None), window, cx);
                self.host.set_overlay(None, cx);
            }
            _ => {}
        }
        cx.notify();
    }
}

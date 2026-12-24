//! Unified 5-tab Right Quick Access sidebar entity (`Menu`, `Performance`,
//! `Audio`, `Controllers`, `System`), mounted by `BigPictureView` via
//! `irori_ui_bigpicture::hooks::BpHooks`.

pub(crate) mod actions;
pub(crate) mod media;
pub(crate) mod rows;
mod sections;
pub(crate) mod view;

use std::rc::Rc;

use gpui_kit::{AnyElement, App, AppContext as _, Entity, ScrollHandle, Window};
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
    pub(crate) host: BpHost,
    pub(crate) qa_scroll: ScrollHandle,
}

impl QuickAccessDrawer {
    pub fn new(host: BpHost) -> Self {
        Self {
            tab: QuickTab::Menu,
            host,
            qa_scroll: ScrollHandle::new(),
        }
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
        use GamepadInput::*;
        let one = |k, key| (vec![k], t(key));
        let pair = |a, b, key| (vec![a, b], t(key));
        let snap = drawer.host.read_snapshot(cx);
        let rows = drawer.quick_rows(&snap, cx);
        let focused_row = rows.get(ix.min(rows.len().saturating_sub(1)));
        if let Some(QuickRow::OpenWindowRow(win)) = focused_row
            && snap.system_hub.confirm_close_window.as_ref() == Some(&win.id)
        {
            return vec![
                one(Confirm, "bigpicture.hint.close"),
                one(Back, "bigpicture.hint.cancel"),
            ];
        }
        let mut out = vec![one(Confirm, "bigpicture.hint.select")];
        if focused_row.is_some_and(QuickRow::has_value) {
            out.push(pair(Left, Right, "bigpicture.hint.change"));
        }
        if matches!(focused_row, Some(QuickRow::OpenWindowRow(_))) {
            out.push(one(Alt, "bigpicture.quick.close_window"));
        }
        out.extend([
            pair(PrevPage, NextPage, "bigpicture.hint.switch_tab"),
            one(Back, "bigpicture.hint.close"),
        ]);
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
    fn handle_input(
        &mut self,
        ix: usize,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let snap = self.host.read_snapshot(cx);
        let rows = self.quick_rows(&snap, cx);
        let last = rows.len().saturating_sub(1);
        match input {
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                let step = if input == GamepadInput::NextPage {
                    1
                } else {
                    -1
                };
                self.host
                    .run_action(BpHostAction::SetConfirmCloseWindow(None), window, cx);
                self.tab =
                    self.tab
                        .step_visible(step, snap.has_bp_tuning, snap.enhancer_restart_needed);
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
                self.host.set_overlay(Some(Overlay::Menu { ix: next }), cx);
                if rows.get(next) != Some(&QuickRow::OpenPower) {
                    self.qa_scroll.scroll_to_item(next);
                }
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

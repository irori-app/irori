//! Thin `BigPictureView` wiring for `Overlay::PowerMenu`; modal items, 2D
//! navigation, and GPUI rendering live in `irori_ui_bigpicture::power_menu`.

use std::rc::Rc;

use gpui_kit::{AnyElement, Context, Window};
use irori_ui::gamepad::GamepadInput;
#[cfg(test)]
pub(crate) use irori_ui_bigpicture::power_menu::build_power_menu_items_in;
pub(crate) use irori_ui_bigpicture::power_menu::{
    PowerMenuItem, build_power_menu_items, render_power_menu_modal, step_power_focus,
};

use super::{BigPictureView, Colors, Overlay};
use crate::layout::Metrics;

impl BigPictureView {
    pub(crate) fn open_power_menu(&mut self, cx: &mut Context<Self>) {
        // Both rendering and movement clamp to the final Cancel row even if
        // asynchronously refreshed power permissions changed the list.
        self.overlay = Some(Overlay::PowerMenu { ix: usize::MAX });
        self.emit_cue(crate::nav_sound::Cue::MenuOpen, cx);
        self.refresh_power(cx);
        cx.notify();
    }

    pub(crate) fn power_menu_items(&self) -> Vec<PowerMenuItem> {
        build_power_menu_items(&self.power)
    }

    pub(crate) fn power_menu_input(
        &mut self,
        ix: usize,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = self.power_menu_items();
        if items.is_empty() {
            self.overlay = None;
            return;
        }
        let cur = ix.min(items.len() - 1);
        match input {
            GamepadInput::Up | GamepadInput::Down | GamepadInput::Left | GamepadInput::Right => {
                let next = step_power_focus(&items, cur, input);
                if next != cur {
                    self.overlay = Some(Overlay::PowerMenu { ix: next });
                }
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                // Before the first answer the same index may change from
                // a launcher command to a power action.
                if self.power.is_empty() && self.probing_power {
                    return;
                }
                if let Some(&item) = items.get(cur) {
                    self.activate_power_menu_item(item, window, cx);
                }
            }
            GamepadInput::Back | GamepadInput::Menu | GamepadInput::Guide => self.overlay = None,
            _ => {}
        }
    }

    pub(crate) fn activate_power_menu_item(
        &mut self,
        item: PowerMenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match item {
            PowerMenuItem::System(action) => {
                self.overlay = Some(Overlay::Power { action, choice: 0 });
                cx.notify();
            }
            PowerMenuItem::MinimizeIrori => {
                self.overlay = None;
                window.minimize_window();
                cx.notify();
            }
            PowerMenuItem::ExitBigPicture => {
                self.overlay = None;
                crate::exit_big_picture(cx);
            }
            PowerMenuItem::QuitIrori => cx.quit(),
            PowerMenuItem::Cancel => {
                self.overlay = None;
                cx.notify();
            }
        }
    }

    pub(crate) fn render_power_menu(
        &self,
        ix: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = self.power_menu_items();
        let weak_hover = cx.weak_entity();
        let weak_click = cx.weak_entity();
        let on_hover = Rc::new(
            move |i: usize, _window: &mut Window, cx: &mut gpui_kit::App| {
                if let Err(err) = weak_hover.update(cx, |this, cx| {
                    if matches!(this.overlay, Some(Overlay::PowerMenu { ix: cur }) if cur != i) {
                        this.overlay = Some(Overlay::PowerMenu { ix: i });
                        cx.notify();
                    }
                }) {
                    tracing::debug!(?err, "power menu hover dropped");
                }
            },
        );
        let on_activate = Rc::new(
            move |item: PowerMenuItem, window: &mut Window, cx: &mut gpui_kit::App| {
                if let Err(err) = weak_click.update(cx, |this, cx| {
                    this.activate_power_menu_item(item, window, cx);
                    this.focus.focus(window, cx);
                }) {
                    tracing::debug!(?err, "power menu click dropped");
                }
            },
        );
        render_power_menu_modal(items, ix, c.console_panel(cx), m, on_hover, on_activate, cx)
    }
}

#[cfg(test)]
mod tests;

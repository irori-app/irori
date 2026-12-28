//! Switch between the side rail and a horizontal tab strip without changing
//! the active section, game settings, or selected content row. Stateless UI
//! rendering lives in `irori_ui_bigpicture::options_ui::layout`.

use std::rc::Rc;

use gpui_kit::{AnyElement, Context, KeyDownEvent, Window};
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::options_ui::layout::{
    is_layout_key, render_options_footer, render_options_layout_button, render_options_top_tabs,
};
use irori_ui_bigpicture::row_helpers::slice_index;

use crate::view::{BigPictureView, Colors, GamePage, OptionsFocus, OptionsTab, PageView};

pub(super) fn horizontal_step(
    focus: OptionsFocus,
    horizontal: bool,
    input: GamepadInput,
) -> Option<isize> {
    if focus != OptionsFocus::Rail || !horizontal {
        return None;
    }
    match input {
        GamepadInput::Left => Some(-1),
        GamepadInput::Right => Some(1),
        _ => None,
    }
}

impl BigPictureView {
    pub(super) fn options_footer(
        &self,
        tab: OptionsTab,
        compact: bool,
        wide: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rail_focused = self
            .page
            .as_ref()
            .is_some_and(|p| p.opt_focus == OptionsFocus::Rail);
        let weak = cx.weak_entity();
        let on_input = Rc::new(
            move |input: GamepadInput, window: &mut Window, cx: &mut gpui_kit::App| {
                if let Err(err) = weak.update(cx, |this, cx| {
                    this.on_input(input, window, cx);
                }) {
                    tracing::debug!(?err, "bp options footer click dropped");
                }
            },
        );
        render_options_footer(tab, compact, wide, rail_focused, c, on_input, cx)
    }

    pub(crate) fn on_options_layout_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_layout_key(event)
            && self.intro.is_none()
            && self.overlay.is_none()
            && self.active_osk().is_none()
            && !self.log_filter.editing
            && self
                .page
                .as_ref()
                .is_some_and(|p| p.view == PageView::Options && p.screenshot_lightbox.is_none())
        {
            self.toggle_options_layout(cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn toggle_options_layout(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.page.as_ref() else {
            return;
        };
        let ix = slice_index(&self.visible_options_tabs(&page.id, cx), &page.opt_tab);
        if let Some(page) = self.page.as_mut() {
            page.opt_horizontal = !page.opt_horizontal;
            page.opt_rail_scroll.set_offset(Default::default());
            page.opt_rail_scroll.scroll_to_item(ix);
            page.opt_scroll.scroll_to_item(page.opt_ix);
        }
        cx.notify();
    }

    pub(super) fn options_layout_button(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let horizontal = self.page.as_ref().is_some_and(|p| p.opt_horizontal);
        let weak = cx.weak_entity();
        let on_toggle = Rc::new(move |window: &mut Window, cx: &mut gpui_kit::App| {
            if let Err(err) = weak.update(cx, |this, cx| {
                this.toggle_options_layout(cx);
                this.focus.focus(window, cx);
            }) {
                tracing::debug!(?err, "bp options layout toggle dropped");
            }
        });
        render_options_layout_button(horizontal, c, on_toggle)
    }

    pub(super) fn options_top_tabs(
        &self,
        page: &GamePage,
        width: f32,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = self.overlay.is_none() && page.opt_focus == OptionsFocus::Rail;
        let tabs = self.visible_options_tabs(&page.id, cx);
        let weak = cx.weak_entity();
        let on_select = Rc::new(
            move |tab: OptionsTab, window: &mut Window, cx: &mut gpui_kit::App| {
                if let Err(err) = weak.update(cx, |this, cx| {
                    this.set_options_tab(tab, cx);
                    if let Some(p) = this.page.as_mut() {
                        p.opt_focus = OptionsFocus::Content;
                    }
                    this.focus.focus(window, cx);
                }) {
                    tracing::debug!(?err, "bp options top tab click dropped");
                }
            },
        );
        render_options_top_tabs(
            tabs,
            page.opt_tab,
            focused,
            width,
            &page.opt_rail_scroll,
            c,
            on_select,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Keystroke;

    #[test]
    fn layout_shortcut_ignores_repeat_and_modified_keys() {
        let event = |key, is_held| KeyDownEvent {
            keystroke: Keystroke::parse(key).expect("valid keystroke"),
            is_held,
            prefer_character_input: false,
        };
        assert!(is_layout_key(&event("l", false)));
        assert!(!is_layout_key(&event("l", true)));
        assert!(!is_layout_key(&event("ctrl-l", false)));
        assert!(!is_layout_key(&event("f24", false)));
    }

    #[test]
    fn arrows_change_categories_only_when_top_tabs_own_focus() {
        use GamepadInput::{Confirm, Left, Right};
        use OptionsFocus::{Content, Rail};
        assert_eq!(horizontal_step(Rail, true, Left), Some(-1));
        assert_eq!(horizontal_step(Rail, true, Right), Some(1));
        assert_eq!(horizontal_step(Rail, true, Confirm), None);
        for key in [Left, Right] {
            assert_eq!(horizontal_step(Rail, false, key), None);
            assert_eq!(horizontal_step(Content, true, key), None);
            assert_eq!(horizontal_step(Content, false, key), None);
        }
    }
}

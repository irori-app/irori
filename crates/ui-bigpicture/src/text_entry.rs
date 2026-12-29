//! Keyboard and glyphs for shared panels opened from the controller shell.
use crate::{
    colors::Colors,
    glyphs::{active_kind, glyph},
    layout::Metrics,
    osk::{OskOutcome, OskState},
    osk_deck::{OskDeckProps, render_message_osk_deck, render_osk_deck},
};
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_ui::gamepad::text_entry::{Controls, Key, Keyboard, Press};
use std::rc::Rc;

pub(super) fn install(cx: &mut App) {
    cx.set_global(Controls {
        keyboard: || Box::new(OskState::for_locale()),
        glyph: |input, cx| glyph(input, active_kind(cx), Colors::base(cx), cx),
    });
}

impl Keyboard for OskState {
    fn edit(&mut self, key: Key, text: &mut String) -> bool {
        let outcome = match key {
            Key::Button(button) => self.handle_input(button, text),
            Key::Click(r, c) => {
                let Some(key) = self.rows().get(r).and_then(|row| row.get(c)).copied() else {
                    return false;
                };
                self.activate_key(key, text)
            }
        };
        matches!(outcome, OskOutcome::CloseToGrid | OskOutcome::SpecialKey(_))
    }

    fn render(
        &self,
        query: String,
        placeholder: SharedString,
        message: bool,
        press: Press,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let props = OskDeckProps {
            osk: *self,
            query,
            placeholder,
            matches: None,
            is_filename: false,
            recent_strip: None,
            on_key: Rc::new(move |r, c, _, w, cx| press(r, c, w, cx)),
        };
        let width = irori_ui::style::visible_size(window).width / window.rem_size();
        let mut metrics = Metrics::styled(width.min(46.), 18., Default::default());
        metrics.hints = 0.;
        metrics.gutter = 0.;
        let deck = if message {
            render_message_osk_deck
        } else {
            render_osk_deck
        };
        div()
            .relative()
            .w_full()
            .h(rems(18.))
            .child(deck(props, Colors::base(cx), metrics, cx))
            .into_any_element()
    }
}

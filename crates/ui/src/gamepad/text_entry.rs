//! Optional controller UI installed by Big Screen. Editors retain ownership of
//! their text. A keyboard never injects events into an application or game.
use super::GamepadInput;
use gpui_kit::{AnyElement, App, Global, SharedString, Window};

pub type Press = std::rc::Rc<dyn Fn(usize, usize, &mut Window, &mut App)>;

pub enum Key {
    Button(GamepadInput),
    Click(usize, usize),
}

pub trait Keyboard {
    /// Returns true to close the keyboard. Finishing never submits the draft.
    fn edit(&mut self, key: Key, text: &mut String) -> bool;
    fn render(
        &self,
        text: String,
        placeholder: SharedString,
        message: bool,
        press: Press,
        window: &Window,
        cx: &App,
    ) -> AnyElement;
}

pub struct Controls {
    pub keyboard: fn() -> Box<dyn Keyboard>,
    pub glyph: fn(GamepadInput, &App) -> AnyElement,
}

impl Global for Controls {}

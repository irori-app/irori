//! A menu command shared by compact buttons and keyboard-accessible items.
use gpui_kit::{
    App, ClickEvent, SharedString, Window, assets::IconName, component::menu::PopupMenuItem,
};
use std::rc::Rc;
pub type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
#[derive(Clone)]
pub struct MenuShortcut {
    pub label: SharedString,
    pub icon: IconName,
    pub selected: bool,
    pub handler: Handler,
}
impl MenuShortcut {
    pub fn new(
        label: impl Into<SharedString>,
        icon: IconName,
        selected: bool,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            icon,
            selected,
            handler: Rc::new(move |_, w, cx| handler(w, cx)),
        }
    }
    pub fn item(&self) -> PopupMenuItem {
        let handler = self.handler.clone();
        PopupMenuItem::new(self.label.clone())
            .icon(self.icon)
            .on_click(move |e, w, cx| handler(e, w, cx))
    }
}

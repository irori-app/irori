//! Compact keyboard for profile names. Reuse Big Screen's layout, navigation,
//! symbols and accents without forwarding key strokes to the running game.
use super::*;
use irori_ui_dialogs::controller_ui::osk::{OskKey, OskLayer, OskOutcome, OskState};

impl Studio {
    pub(super) fn has_text_field(&self) -> bool {
        self.page == Page::Save
            || (self.page == Page::Test && cfg!(windows) && self.destination == 2)
    }

    pub(super) fn toggle_keyboard(&mut self) {
        if self.busy || !self.has_text_field() {
            return;
        }
        self.previewing = false;
        self.confirm = None;
        self.sharing.conflict = None;
        self.keyboard = self.keyboard.is_none().then(OskState::for_password);
        self.scroll.scroll_to_top_of_item(0);
        self.key_scroll.scroll_to_top_of_item(0);
    }

    pub(super) fn type_key(
        &mut self,
        input: GamepadInput,
        w: &mut Window,
        cx: &mut Context<ButtonMapPanel>,
    ) {
        let Some(osk) = &mut self.keyboard else {
            return;
        };
        let field = if self.page == Page::Save {
            &self.name
        } else {
            &self.target
        };
        let mut text = field.read(cx).value().to_string();
        match osk.handle_input(input, &mut text) {
            OskOutcome::QueryChanged if self.page != Page::Save || text.len() <= 128 => {
                field.update(cx, |field, cx| field.set_value(text, w, cx));
            }
            OskOutcome::CloseToGrid => self.keyboard = None,
            _ => {}
        }
        if let Some(osk) = self.keyboard {
            self.key_scroll.scroll_to_item(osk.row);
        } else {
            self.focus_item();
        }
        cx.notify();
    }

    pub(super) fn text_entry(&self, kind: ControllerKind, cx: &Context<ButtonMapPanel>) -> Div {
        let (label, input) = if self.page == Page::Save {
            (t("settings.pairs.save_name"), &self.name)
        } else {
            (t("settings.controller_map.universal.name"), &self.target)
        };
        let toggle = Button::new("studio-osk")
            .icon(IconName::Keyboard)
            .small()
            .ghost()
            .label(self.shortcut(kind, GamepadInput::Search))
            .disabled(self.busy)
            .tooltip(t("settings.controller_map.overview.col_keyboard"))
            .on_click(cx.listener(|p, _, _, cx| {
                if let Some(s) = &mut p.studio {
                    s.toggle_keyboard();
                }
                cx.notify();
            }));
        row_between()
            .gap_2()
            .px_2()
            .child(txt_xs(label, UiColors::of(cx).fg))
            .child(
                capsule_input_shell(cx).flex_1().child(
                    Input::new(input)
                        .disabled(self.busy)
                        .appearance(false)
                        .small(),
                ),
            )
            .child(toggle)
    }

    pub(super) fn keys(osk: OskState, cx: &Context<ButtonMapPanel>) -> Div {
        let mut grid = col().gap_1();
        for (i, keys) in osk.rows().iter().enumerate() {
            let mut strip = row().gap_1().w_full();
            for (j, key) in keys.iter().enumerate() {
                let text: SharedString = match key {
                    OskKey::Char(c) if osk.layer == OskLayer::Alpha => c.to_lowercase().into(),
                    OskKey::Char(c) => (*c).into(),
                    OskKey::ToggleLayer => match osk.layer {
                        OskLayer::Symbols => "ÁÇ",
                        OskLayer::Accents => "ABC",
                        _ => "123",
                    }
                    .into(),
                    OskKey::Shift => "⇧".into(),
                    OskKey::Clear => "✕".into(),
                    OskKey::CycleLayout => osk.layout.label().into(),
                    OskKey::Space => t("settings.controller_map.universal.space"),
                    OskKey::Backspace => "⌫".into(),
                    OskKey::Done | OskKey::Enter => "✓".into(),
                    OskKey::Escape => "Esc".into(),
                };
                let key = Button::new(("studio-key", i * 10 + j))
                    .label(text)
                    .small()
                    .min_w_0()
                    .flex_1()
                    .min_h(rems(2.))
                    .on_click(cx.listener(move |p, _, w, cx| {
                        if let Some(s) = &mut p.studio
                            && let Some(k) = &mut s.keyboard
                        {
                            k.row = i;
                            k.col = j;
                            s.type_key(GamepadInput::Confirm, w, cx);
                        }
                    }));
                strip = strip.child(if (i, j) == (osk.row, osk.col) {
                    key.primary()
                } else {
                    key.outline()
                });
            }
            grid = grid.child(strip);
        }
        grid
    }
}

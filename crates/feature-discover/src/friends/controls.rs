//! Entity-local controller routing, including text entry without OS input
//! injection. The keyboard edits the same GPUI input used by desktop.
use super::{FriendsDialog, FriendsSource as Source, Load, actions::copy_tag, activity::Key};
use gpui_kit::component::{WindowExt as _, h_flex, input::InputState};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, ScrollStrategy, SharedString, Stateful, Styled as _, Window, div,
};
use irori_ui::gamepad::text_entry::{Controls, Key as TextKey, Keyboard};
use irori_ui::gamepad::{self, GamepadInput as Pad};
use irori_ui::i18n::t;
use std::rc::Rc;

impl FriendsDialog {
    pub(super) fn toggle_online(&mut self, cx: &mut Context<Self>) {
        self.online = !self.online;
        self.rebuild(cx);
        self.scroll
            .scroll_to_item(self.activity.selected, ScrollStrategy::Top);
        cx.notify();
    }

    pub(super) fn bind_controls(
        &self,
        panel: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        macro_rules! bind {
            ($($button:ident),+) => {
                panel$(.on_action(cx.listener(|this,_:&gamepad::$button,w,cx| {
                    this.control(Pad::$button,w,cx);
                    cx.stop_propagation();
                })))+
            }
        }
        bind!(
            Up,
            Down,
            Left,
            Right,
            Confirm,
            Back,
            Alt,
            Search,
            Menu,
            PrevPage,
            NextPage,
            PrevTrigger,
            NextTrigger,
            Guide
        )
    }

    fn editor(&self) -> &Entity<InputState> {
        self.chat.as_ref().map_or(&self.search, |c| &c.draft)
    }

    fn edit(&mut self, key: TextKey, window: &mut Window, cx: &mut Context<Self>) {
        let original = self.editor().read(cx).value();
        let mut text = original.to_string();
        let Some(keyboard) = self.keyboard.as_mut() else {
            return;
        };
        if keyboard.edit(key, &mut text) {
            self.keyboard = None;
            self.focus.focus(window, cx);
        }
        if text != original.as_ref() {
            self.editor()
                .update(cx, |s, cx| s.set_value(text, window, cx));
        }
        cx.notify();
    }

    pub(super) fn keyboard_view(
        &self,
        osk: &dyn Keyboard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.weak_entity();
        let on_key = Rc::new(move |r, c, w: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.edit(TextKey::Click(r, c), w, cx))
                .ok();
        });
        let message = self.chat.is_some();
        let placeholder = if message {
            t("manage.friends.chat.draft")
        } else {
            t("manage.friends.search")
        };
        osk.render(
            self.editor().read(cx).value().to_string(),
            placeholder,
            message,
            on_key,
            window,
            cx,
        )
    }

    fn activate(&mut self, secondary: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.activity.current() else {
            return;
        };
        match &row.key {
            Key::Steam(id) => {
                let id = *id;
                if !secondary {
                    self.message(id, window, cx);
                } else if let Load::Ready(data) = &self.steam_friends
                    && let Some(link) = data.list.get(row.index).and_then(|f| f.join)
                {
                    self.join(id, link, window, cx);
                }
            }
            Key::Xbox(_) if secondary => self.open_app(true, window, cx),
            Key::Battle(_) if secondary => self.open_app(false, window, cx),
            Key::Xbox(_) => {
                if let Load::Ready(data) = &self.xbox_friends
                    && let Some(row) = data.list.get(row.index)
                    && row.xuid != row.gamertag
                {
                    copy_tag(&row.gamertag, window, cx);
                }
            }
            Key::Battle(_) => {
                if let Load::Ready(data) = &self.battlenet_friends
                    && let Some(row) = data.list.get(row.index)
                {
                    copy_tag(&row.battle_tag, window, cx);
                }
            }
        }
    }

    pub(super) fn control(&mut self, button: Pad, window: &mut Window, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) {
            return;
        }
        if self.keyboard.is_some() {
            self.edit(TextKey::Button(button), window, cx);
            return;
        }
        if let Some(chat) = &self.chat {
            match button {
                Pad::Back => self.close_chat(window, cx),
                Pad::Alt if chat.connected() => self.send_message(window, cx),
                Pad::Menu => self.external_chat(window, cx),
                Pad::Confirm if chat.connected() => {
                    self.keyboard = cx.try_global::<Controls>().map(|ui| (ui.keyboard)())
                }
                Pad::Confirm => self.connect_chat(cx),
                Pad::Up | Pad::Down => chat.scroll_messages(button == Pad::Down, window),
                _ => {}
            }
            cx.notify();
            return;
        }
        match button {
            Pad::Back if self.page => irori_ui::nav::go_back(cx),
            Pad::Back => window.close_dialog(cx),
            Pad::Left | Pad::Right | Pad::PrevPage | Pad::NextPage => {
                let prev = matches!(button, Pad::Left | Pad::PrevPage);
                let n = self.tabs.len();
                let index = self
                    .tabs
                    .iter()
                    .position(|s| *s == self.tab)
                    .unwrap_or_default();
                if n > 0
                    && let Some(next) = self.tabs.get((index + if prev { n - 1 } else { 1 }) % n)
                {
                    self.select(*next, cx);
                }
            }
            Pad::Up | Pad::Down | Pad::PrevTrigger | Pad::NextTrigger => {
                let step = if matches!(button, Pad::Up | Pad::Down) {
                    1
                } else {
                    6
                };
                let selected = &mut self.activity.selected;
                if matches!(button, Pad::Up | Pad::PrevTrigger) {
                    *selected = selected.saturating_sub(step);
                } else {
                    *selected = (*selected + step).min(self.activity.rows.len().saturating_sub(1));
                }
                self.scroll
                    .scroll_to_item(*selected, ScrollStrategy::Center);
            }
            Pad::Confirm | Pad::Alt => self.activate(button == Pad::Alt, window, cx),
            Pad::Search if self.tab != Source::Other && !self.owners.offline => {
                self.keyboard = cx.try_global::<Controls>().map(|ui| (ui.keyboard)())
            }
            Pad::Menu => self.reload(self.tab, true, cx),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn hints(&self, cx: &App) -> AnyElement {
        let mut hints: Vec<(Pad, SharedString)> = Vec::new();
        if let Some(chat) = &self.chat {
            if chat.connected() {
                hints.push((Pad::Confirm, t("manage.friends.chat.draft")));
                hints.push((Pad::Alt, t("manage.friends.chat.send")));
            } else {
                hints.push((Pad::Confirm, t("manage.friends.chat.open")));
                hints.push((Pad::Menu, t("manage.friends.open_steam")));
            }
        } else {
            if let Some(row) = self.activity.current() {
                match row.key {
                    Key::Steam(_) => {
                        hints.push((Pad::Confirm, t("manage.friends.message")));
                        if let Load::Ready(data) = &self.steam_friends
                            && data.list.get(row.index).is_some_and(|f| f.join.is_some())
                        {
                            hints.push((Pad::Alt, t("manage.friends.join")));
                        }
                    }
                    _ => {
                        hints.push((Pad::Confirm, t("ui.logs.copy")));
                        if match row.key {
                            Key::Xbox(_) => self.apps.xbox,
                            _ => self.apps.battle,
                        } {
                            hints.push((Pad::Alt, t("manage.launchers.open")));
                        }
                    }
                }
            }
            if self.tab != Source::Other && !self.owners.offline {
                hints.push((Pad::Search, t("ui.controller_hint.search")));
            }
        }
        hints.push((Pad::Back, t("ui.controller_hint.back")));
        let Some(ui) = cx.try_global::<Controls>() else {
            return div().into_any_element();
        };
        h_flex()
            .gap_3()
            .flex_wrap()
            .text_sm()
            .children(hints.into_iter().map(|(key, text)| {
                h_flex()
                    .items_center()
                    .gap_1()
                    .child((ui.glyph)(key, cx))
                    .child(text)
            }))
            .into_any_element()
    }
}

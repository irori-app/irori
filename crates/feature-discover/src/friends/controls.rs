//! Entity-local controller routing, including text entry without OS input
//! injection. The keyboard edits the same GPUI input used by desktop.
use super::{
    FriendsDialog, FriendsSource as Source, Load,
    actions::copy_tag,
    activity::{Key, Presence},
};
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
    pub(super) fn set_filter(&mut self, filter: Presence, cx: &mut Context<Self>) {
        self.filter = filter;
        self.filtered_collapsed.clear();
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
        let panel = panel
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::FocusSearch, w, cx| {
                    if !this.social.open
                        && this.can_search()
                        && (this.chat.is_none() || this.has_side_column(w))
                        && this.keyboard.is_none()
                    {
                        this.search.update(cx, |input, cx| input.focus(w, cx));
                    } else {
                        cx.propagate();
                    }
                }),
            )
            // The enclosing dialog binds Enter to its generic confirmation.
            // Let a focused store own it, without intercepting text input.
            .on_action(
                cx.listener(|this, _: &gpui_kit::component::dialog::Confirm, w, cx| {
                    if this.panel_focused(w) {
                        this.control(Pad::Confirm, w, cx);
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .on_action(
                cx.listener(|this, _: &gpui_kit::component::dialog::Cancel, w, cx| {
                    if this.social.open
                        || this.chat.is_some()
                        || this.info
                        || this.keyboard.is_some()
                        || this.mini
                    {
                        this.control(Pad::Back, w, cx);
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .on_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, w, cx| {
                if !this.panel_focused(w) || event.keystroke.modifiers.modified() {
                    return;
                }
                let button = match event.keystroke.key.as_str() {
                    "up" => Pad::Up,
                    "down" => Pad::Down,
                    "left" => Pad::Left,
                    "right" => Pad::Right,
                    "pageup" => Pad::PrevPage,
                    "pagedown" => Pad::NextPage,
                    "enter" => Pad::Confirm,
                    "escape" => Pad::Back,
                    _ => return,
                };
                this.control(button, w, cx);
                cx.stop_propagation();
            }));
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

    fn panel_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
            || self
                .chat
                .as_ref()
                .is_some_and(|chat| chat.focus.is_focused(window))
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
            self.chat
                .as_ref()
                .map_or(&self.focus, |chat| &chat.focus)
                .focus(window, cx);
        }
        if text != original.as_ref() {
            if self.chat.is_some() {
                self.editor()
                    .update(cx, |s, cx| s.set_value(text, window, cx));
            } else {
                // set_value is silent. Search needs the same Change event as typing.
                self.search
                    .update(cx, |s, cx| s.replace_all(text, window, cx));
            }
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
            Key::Group(_) if secondary && self.mini => super::floating::show_full(cx),
            Key::Group(_) if secondary => self.show_info(true, window, cx),
            Key::Group(source) => self.toggle_group(*source, cx),
            Key::Offline(source) if !secondary => self.toggle_offline(*source, cx),
            Key::Offline(_) => {}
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
        if self.social.open {
            if button == Pad::Back {
                self.toggle_social(window, cx);
            }
            return;
        }
        if self.keyboard.is_some() {
            self.edit(TextKey::Button(button), window, cx);
            return;
        }
        if self.info && self.tab != Source::Other {
            if matches!(button, Pad::Back | Pad::Alt | Pad::Left) {
                self.show_info(false, window, cx);
            }
            return;
        }
        // The roster remains interactive beside a conversation. A roster
        // shortcut (e.g. X to join) must never submit a background draft.
        if let Some(chat) = &self.chat
            && (!self.has_side_column(window)
                || chat.focus.contains_focused(window, cx)
                || (button == Pad::Back && !self.filter_focus))
        {
            match button {
                Pad::Back => self.close_chat(window, cx),
                Pad::Alt if chat.connected() => self.send_message(window, cx),
                Pad::Menu => self.external_chat(window, cx),
                Pad::NextTrigger if chat.unread > 0 => {
                    if let Some(chat) = &mut self.chat {
                        chat.latest();
                    }
                }
                Pad::Search if chat.invited.is_some() => {
                    self.invite_action(chat.invite_link(&self.steam_friends), window, cx)
                }
                Pad::Confirm if chat.connected() && (self.mini || self.detached) => {
                    chat.draft.update(cx, |input, cx| input.focus(window, cx));
                }
                Pad::Confirm if chat.connected() => {
                    self.keyboard = cx.try_global::<Controls>().map(|ui| (ui.keyboard)());
                    // The keyboard temporarily replaces both columns. Route
                    // its actions through the persistent panel focus target.
                    if self.keyboard.is_some() {
                        self.focus.focus(window, cx);
                    }
                }
                Pad::Confirm => self.connect_chat(cx),
                Pad::Up | Pad::Down => chat.scroll_messages(button == Pad::Down, window),
                _ => {}
            }
            cx.notify();
            return;
        }
        // The first row is immediately below the filter strip. Keep all three
        // choices reachable even if a filter has removed the last row.
        if self.can_search() {
            if self.filter_focus {
                match button {
                    Pad::Left | Pad::Right | Pad::Confirm if self.mini => {
                        self.mini_filter(cx);
                        return;
                    }
                    Pad::Left | Pad::Right => {
                        self.set_filter(self.filter.step(button == Pad::Left), cx);
                        return;
                    }
                    Pad::Confirm | Pad::Down | Pad::Back => {
                        self.filter_focus = false;
                        cx.notify();
                        return;
                    }
                    Pad::Up => return,
                    _ => self.filter_focus = false,
                }
            } else if button == Pad::Up && self.activity.selected == 0 {
                self.filter_focus = true;
                cx.notify();
                return;
            }
        }
        match button {
            Pad::Back if self.mini => super::floating::minimize(window, cx),
            Pad::Back if self.page => irori_ui::nav::go_back(cx),
            Pad::Back => window.close_dialog(cx),
            Pad::PrevPage | Pad::NextPage => {
                self.activity.jump(button == Pad::PrevPage);
                self.scroll
                    .scroll_to_item(self.activity.selected, ScrollStrategy::Top);
            }
            Pad::Left | Pad::Right => {
                if let Some(row) = self.activity.current() {
                    let source = row.section();
                    if let Some(group) = self.activity.offline_group(row) {
                        if group.offline_expanded != (button == Pad::Right) {
                            self.toggle_offline(source, cx);
                        } else if button == Pad::Left {
                            self.toggle_group(source, cx);
                        } else {
                            self.activity.selected += 1;
                            self.scroll
                                .scroll_to_item(self.activity.selected, ScrollStrategy::Center);
                        }
                    } else if let Some(group) = self.activity.group(row) {
                        if group.expanded != (button == Pad::Right) {
                            self.toggle_group(source, cx);
                        } else if button == Pad::Right && group.shown > 0 {
                            self.activity.selected += 1;
                            self.scroll
                                .scroll_to_item(self.activity.selected, ScrollStrategy::Center);
                        }
                    } else if button == Pad::Left {
                        self.toggle_group(source, cx);
                    }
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
            Pad::Search if self.can_search() => {
                if self.chat.is_some() || self.mini {
                    self.search.update(cx, |input, cx| input.focus(window, cx));
                } else {
                    self.keyboard = cx.try_global::<Controls>().map(|ui| (ui.keyboard)());
                }
            }
            Pad::Menu => {
                if let Some(key) = self
                    .activity
                    .current()
                    .filter(|row| self.can_favorite(&row.key))
                    .map(|row| row.key.clone())
                {
                    self.toggle_favorite(&key, cx);
                    self.scroll
                        .scroll_to_item(self.activity.selected, ScrollStrategy::Center);
                } else {
                    self.reload_visible(true, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn can_search(&self) -> bool {
        !self.info && self.filters_available()
    }

    pub(super) fn hints(&self, cx: &App) -> AnyElement {
        let mut hints: Vec<(Pad, SharedString)> = Vec::new();
        if let Some(chat) = &self.chat {
            if chat.connected() {
                hints.push((Pad::Confirm, t("manage.friends.chat.draft")));
                hints.push((Pad::Alt, t("manage.friends.chat.send")));
                if chat.unread > 0 {
                    hints.push((Pad::NextTrigger, chat.unread_label()));
                }
                if chat.invited.is_some() {
                    hints.push((
                        Pad::Search,
                        if chat.invite_link(&self.steam_friends).is_some() {
                            t("manage.friends.chat.current")
                        } else {
                            t("manage.friends.refresh")
                        },
                    ));
                }
            } else {
                hints.push((Pad::Confirm, t("manage.friends.chat.open")));
                hints.push((Pad::Menu, t("manage.friends.open_steam")));
            }
        } else if !self.info {
            if self.filter_focus {
                hints.push((Pad::Left, t("manage.deals.filters_btn")));
                hints.push((Pad::Confirm, t("manage.friends.title")));
            } else if let Some(row) = self.activity.current() {
                match row.key {
                    Key::Group(_) => {
                        if let Some(group) = self.activity.group(row) {
                            hints.push((Pad::Confirm, group.action()));
                            hints.push((Pad::Alt, t("manage.friends.other.tab")));
                        }
                    }
                    Key::Offline(source) => {
                        hints.push((
                            Pad::Confirm,
                            super::groups::disclosure_action(self.offline_open.contains(&source)),
                        ));
                    }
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
                if self.can_favorite(&row.key) {
                    hints.push((Pad::Menu, self.pin_label(&row.key)));
                }
            }
            if self.can_search() {
                if self.activity.selected == 0 && !self.filter_focus {
                    hints.push((Pad::Up, t("manage.deals.filters_btn")));
                }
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

//! Desktop Steam controls. Monitoring and notifications are separate session opt-ins.
//! Account-changing actions require a second click with the exact target visible.
use super::{FriendsDialog, FriendsSource, floating::inbox};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::steam::{SocialAction, parse_steamid_input};

#[derive(Default)]
pub(super) struct Social {
    pub open: bool,
    input: Option<Entity<InputState>>,
    confirm: Option<(SocialAction, String)>,
    busy: bool,
    result: Option<SharedString>,
}

impl FriendsDialog {
    pub(super) fn toggle_social(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) {
            return;
        }
        self.social.open = !self.social.open;
        self.social.confirm = None;
        self.info = false;
        self.focus.focus(w, cx);
        if self.social.open {
            let id = self
                .chat
                .as_ref()
                .map(|c| c.friend.to_string())
                .unwrap_or_default();
            self.social.input = Some(cx.new(|cx| {
                let mut input =
                    InputState::new(w, cx).placeholder(t("manage.steam.api.steamid_placeholder"));
                input.set_value(id, w, cx);
                input
            }));
        } else {
            self.social.input = None;
        }
        cx.notify();
    }

    fn prepare_friend(&mut self, remove: bool, cx: &mut Context<Self>) {
        let Some(input) = &self.social.input else {
            return;
        };
        let id = parse_steamid_input(&input.read(cx).value())
            .ok()
            .filter(|id| Some(*id) != self.owners.steam.map(|i| i.0));
        let Some(id) = id else {
            self.social.result = Some(t("manage.steam.api.error_steamid"));
            cx.notify();
            return;
        };
        let friend = self.contact(id);
        if remove != friend.is_some() {
            self.social.result = Some(t("manage.friends.social.changed"));
        } else {
            let name = friend.map_or_else(|| id.to_string(), |f| format!("{} ({id})", f.name));
            self.social.confirm = Some((
                if remove {
                    SocialAction::Remove(id)
                } else {
                    SocialAction::Add(id)
                },
                name,
            ));
            self.social.result = None;
        }
        cx.notify();
    }

    fn run_social(&mut self, action: SocialAction, cx: &mut Context<Self>) {
        if self.sync_accounts(cx) || self.owners.offline || self.social.busy {
            return;
        }
        let (Some(owner), Some(store)) = (self.owners.steam, self.steam.clone()) else {
            return;
        };
        if !matches!(action, SocialAction::Presence(_))
            && self.social.confirm.as_ref().map(|c| c.0) != Some(action)
        {
            return;
        }
        self.social.confirm = None;
        self.social.busy = true;
        self.social.result = None;
        let epoch = self.epoch;
        let task = irori_ui::run(cx, async move { store.social_action(owner, action).await });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            view.update(cx, |this, cx| {
                if this.sync_accounts(cx) || this.epoch != epoch || this.owners.steam != Some(owner)
                {
                    return;
                }
                this.social.busy = false;
                this.social.result = Some(if result.is_err() {
                    t("manage.friends.social.failed")
                } else {
                    match action {
                        SocialAction::Presence(true) => t("manage.friends.online"),
                        SocialAction::Presence(false) => t("manage.friends.social.invisible"),
                        SocialAction::Add(_) | SocialAction::Remove(_) => {
                            if let SocialAction::Remove(id) = action
                                && this.chat.as_ref().is_some_and(|chat| chat.friend == id)
                            {
                                this.chat = None;
                            }
                            this.reload(FriendsSource::Steam, true, cx);
                            t("ui.status.done")
                        }
                    }
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn social_panel(&self, cx: &Context<Self>) -> AnyElement {
        let Some(owner) = self.owners.steam else {
            return div().into_any_element();
        };
        let mut panel = v_flex().w_full().gap_3().p_3().child(
            h_flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .font_semibold()
                        .child(t("manage.friends.social.title")),
                )
                .child(
                    Button::new("social-back")
                        .outline()
                        .rounded_full()
                        .label(t("ui.controller_hint.back"))
                        .on_click(cx.listener(|v, _, w, cx| v.toggle_social(w, cx))),
                ),
        );
        if let Some(status) = inbox::state(cx) {
            for (id, label, on, background) in [
                (
                    "steam-watch",
                    t("manage.friends.social.background"),
                    status.watching(),
                    true,
                ),
                (
                    "steam-notify",
                    t("manage.friends.social.notifications"),
                    status.notifications,
                    false,
                ),
            ] {
                panel = panel.child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().min_w_0().child(label))
                        .child(
                            Button::new(id)
                                .outline()
                                .rounded_full()
                                .selected(on)
                                .label(if on {
                                    t("ui.settings_transfer.value_on")
                                } else {
                                    t("ui.settings_transfer.value_off")
                                })
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    inbox::toggle(owner, background, cx);
                                    cx.notify();
                                })),
                        ),
                );
            }
            if status.failed {
                panel = panel.child(div().text_sm().child(t("manage.friends.social.paused")));
            }
        }
        if !self.steam.as_ref().is_some_and(|s| s.chat_available()) {
            return panel
                .child(t("manage.friends.chat.unavailable"))
                .into_any_element();
        }
        let busy = self.social.busy;
        panel = panel
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("manage.friends.social.presence")),
            )
            .child(
                h_flex().flex_wrap().gap_2().children(
                    [
                        (true, "steam-online", t("manage.friends.online")),
                        (false, "steam-hide", t("manage.friends.social.invisible")),
                    ]
                    .map(|(online, id, label)| {
                        Button::new(id)
                            .outline()
                            .rounded_full()
                            .label(label)
                            .disabled(busy || self.social.confirm.is_some())
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.run_social(SocialAction::Presence(online), cx)
                            }))
                    }),
                ),
            );
        if let Some((action, name)) = &self.social.confirm {
            let action = *action;
            let remove = matches!(action, SocialAction::Remove(_));
            let label = if remove {
                t_args("manage.friends.social.remove", &[("name", name)])
            } else {
                t_args("manage.friends.social.add", &[("name", name)])
            };
            panel = panel.child(label).child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("social-cancel")
                            .ghost()
                            .label(t("manage.downloads.cancel"))
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.social.confirm = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("social-confirm")
                            .rounded_full()
                            .when_else(remove, |b| b.danger(), |b| b.primary())
                            .label(if remove {
                                t("manage.emulators.remove")
                            } else {
                                t("manage.downloads.add.button")
                            })
                            .on_click(cx.listener(move |v, _, _, cx| v.run_social(action, cx))),
                    ),
            );
        } else if let Some(input) = &self.social.input {
            panel = panel.child(Input::new(input)).child(
                h_flex().gap_2().flex_wrap().children(
                    [
                        (false, "social-add", t("manage.downloads.add.button")),
                        (true, "social-remove", t("manage.emulators.remove")),
                    ]
                    .map(|(remove, id, label)| {
                        Button::new(id)
                            .outline()
                            .rounded_full()
                            .label(label)
                            .disabled(busy)
                            .on_click(cx.listener(move |v, _, _, cx| v.prepare_friend(remove, cx)))
                    }),
                ),
            );
        }
        panel
            .when(busy, |d| {
                d.child(gpui_kit::component::spinner::Spinner::new())
            })
            .when_some(self.social.result.clone(), |d, label| d.child(label))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        test_ports::social_fixture,
        ui_tests::{draw, open_root_window, setup},
    };
    #[gpui_kit::test]
    fn confirmation_is_bound_to_target_and_dropped_on_switch(cx: &mut gpui_kit::TestAppContext) {
        setup(cx);
        let dir = tempfile::tempdir().unwrap();
        let (social, port) = social_fixture(dir.path());
        let id = 76_561_197_960_265_730;
        let (mut v, hub) = open_root_window(cx, 960., 600., |w, cx| {
            let mut view = FriendsDialog::new(Some(port), None, None, FriendsSource::All, w, cx);
            view.page = true;
            view.refresh = None;
            let mut friends = social.snapshot.clone();
            friends.list[0].steamid = id;
            view.show(friends, cx);
            view
        });
        draw(&mut v);
        let settings = v.debug_bounds("friends-social").unwrap();
        v.simulate_click(settings.center(), Default::default());
        draw(&mut v);
        v.update(|w,cx|hub.update(cx,|view,cx|{
            assert!(view.social.open);
            view.social.input.as_ref().unwrap().update(cx,|s,cx|s.set_value(id.to_string(),w,cx));
            view.prepare_friend(true,cx);
            assert!(matches!(view.social.confirm,Some((SocialAction::Remove(target),_)) if target==id));
            view.run_social(SocialAction::Remove(id+1),cx);
            assert!(!view.social.busy);
            social.owner.store(99,std::sync::atomic::Ordering::SeqCst);
            view.run_social(SocialAction::Remove(id),cx);
            assert!(view.social.confirm.is_none() && !view.social.busy && !view.social.open);
        }));
    }
}

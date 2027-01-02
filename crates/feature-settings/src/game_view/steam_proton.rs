//! Steam Play choices belong to Steam's per-AppID map, not Irori's Wine prefix.
use super::*;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use irori_ui::i18n::t_args;
use irori_ui::store_ports::steam::CompatTools;

use irori_ui_dialogs::perf::steam_play::Drafts;

#[derive(Default)]
pub(super) struct SteamProton {
    saved: Option<CompatTools>,
    pending: Option<Option<String>>,
    busy: bool,
    failed: bool,
}

impl SteamProton {
    fn missing_build(&self) -> bool {
        self.saved.as_ref().is_some_and(|saved| {
            saved
                .current
                .as_ref()
                .is_some_and(|id| !saved.installed.iter().any(|(key, _)| key == id))
        })
    }

    fn retry_read(&self) -> bool {
        self.failed || (self.pending.is_none() && (self.saved.is_none() || self.missing_build()))
    }

    pub(super) fn blocked(&self) -> bool {
        self.busy || self.pending.is_some() || self.retry_read()
    }

    pub(super) fn pending_choice(&self) -> Option<Option<String>> {
        self.pending.clone()
    }

    pub(super) fn awaiting_confirmation(&self) -> bool {
        !self.busy && !self.failed && self.pending.is_some()
    }
}

fn verified(state: &CompatTools, selected: &Option<String>) -> bool {
    &state.current == selected
}

impl GameSettingsView {
    pub(super) fn clear_proton_pending(&mut self, cx: &mut Context<Self>) {
        cx.default_global::<Drafts>().0.remove(&self.id);
        self.proton.pending = None;
    }

    pub(super) fn official_proton(&self, cx: &Context<Self>) -> bool {
        cfg!(target_os = "linux")
            && self.id.runner == Runner::Steam
            && !self.steam_aurelia_launch(cx)
    }

    pub(super) fn refresh_proton(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.proton.busy || !self.official_proton(cx) {
            return;
        }
        self.proton.pending = cx.default_global::<Drafts>().0.get(&self.id).cloned();
        let Some(store) = crate::stores::steam(cx) else {
            self.proton.failed = true;
            cx.notify();
            return;
        };
        let id = self.id.app_name.to_string();
        self.proton.busy = true;
        self.proton.failed = false;
        cx.notify();
        let task = irori_ui::run(cx, async move { store.compat_tools(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let p = &mut this.proton;
                p.busy = false;
                match result {
                    Ok(state) => {
                        let resolved = p.pending.as_ref().is_some_and(|v| verified(&state, v));
                        p.saved = Some(state);
                        p.failed = false;
                        if resolved {
                            cx.default_global::<Drafts>().0.remove(&this.id);
                            p.pending = None
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error,"Steam Play read failed");
                        p.failed = true;
                    }
                }
                cx.notify()
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn render_proton(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.proton;
        let mut card = v_flex()
            .w_full()
            .gap_2()
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary);
        let mut actions = h_flex().flex_wrap().gap_2();
        if let Some(s) = &p.saved {
            let choices: Vec<_> =
                std::iter::once((None, t("settings.proton.steam_default").to_string()))
                    .chain(
                        s.installed
                            .iter()
                            .map(|(id, label)| (Some(id.clone()), label.clone())),
                    )
                    .collect();
            let name = |key: &Option<String>| {
                choices
                    .iter()
                    .find(|(id, _)| id == key)
                    .map(|(_, label)| label.clone())
                    .unwrap_or_else(|| {
                        t_args(
                            "settings.wine.build_missing",
                            &[("name", key.as_deref().unwrap_or_default())],
                        )
                        .to_string()
                    })
            };
            let current = p.pending.as_ref().unwrap_or(&s.current).clone();
            let view = cx.entity().downgrade();
            let label = name(&current);
            let mut heading = v_flex().gap_1().child(t("settings.proton.title"));
            {
                heading = heading.child(muted(
                    t_args("settings.proton.saved", &[("name", &name(&s.current))]),
                    cx,
                ));
            }
            let picker = Button::new("proton-choice")
                .outline()
                .rounded_lg()
                .w_full()
                .h(rems(2.5))
                .label(label)
                .dropdown_caret(true);
            let picker = if p.busy || p.failed {
                picker.into_any_element()
            } else {
                picker
                    .dropdown_menu(move |mut menu, _, _| {
                        for (id, label) in &choices {
                            let id = id.clone();
                            let v = view.clone();
                            menu = menu.item(
                                PopupMenuItem::new(label.clone())
                                    .checked(current == id)
                                    .on_click(move |_, _, cx| {
                                        v.update(cx, |this, cx| {
                                            let p = &mut this.proton;
                                            if p.busy {
                                                return;
                                            }
                                            p.pending = p
                                                .saved
                                                .as_ref()
                                                .is_some_and(|s| s.current != id)
                                                .then(|| id.clone());
                                            let drafts = &mut cx.default_global::<Drafts>().0;
                                            if let Some(choice) = &p.pending {
                                                drafts.insert(this.id.clone(), choice.clone());
                                            } else {
                                                drafts.remove(&this.id);
                                            }
                                            cx.notify();
                                        })
                                        .ok();
                                    }),
                            );
                        }
                        menu
                    })
                    .into_any_element()
            };
            card = card.child(v_flex().w_full().gap_3().child(heading).child(picker));
        }
        if p.busy {
            card = card.child(t("settings.common.loading"))
        } else {
            if p.failed {
                card = card.child(t("settings.proton.failed"))
            }
            if p.pending.is_some() {
                actions = actions.child(
                    Button::new("steam-proton-cancel")
                        .ghost()
                        .rounded_full()
                        .label(t("settings.common.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_proton_pending(cx);
                            cx.notify();
                        })),
                );
            }
            if p.retry_read() {
                actions = actions.child(
                    Button::new("steam-proton-save")
                        .primary()
                        .rounded_full()
                        .label(t("settings.common.retry"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.refresh_proton(window, cx)),
                        ),
                );
            }
        }
        if !p.busy && (p.retry_read() || p.pending.is_some()) {
            card = card.child(actions);
        }
        card.into_any_element()
    }
}

#[cfg(test)]
mod tests;

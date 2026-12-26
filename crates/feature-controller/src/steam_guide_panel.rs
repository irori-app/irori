//! Big Screen toggle for Steam's Guide/Home button focus and global overlay.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, WindowExt as _};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window, div,
};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, PillTone, close_modal_button, modal_footer,
    open_modal_shell,
};
use irori_ui::i18n::t;
use irori_ui::settings_widgets::{RowState, field_row};
use irori_ui::store_ports::steam::{SteamGuideOverlayState, SteamRunning};
use irori_ui::theme::UiColors;

pub(crate) struct SteamGuideOverlayPanel {
    state: SteamGuideOverlayState,
    loading: bool,
    saving: bool,
    error: Option<SharedString>,
}

impl SteamGuideOverlayPanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            state: SteamGuideOverlayState::default(),
            loading: true,
            saving: false,
            error: None,
        };
        this.refresh(window, cx);
        this
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(steam) = irori_ui::store_ports::steam_port(cx) else {
            self.loading = false;
            return;
        };
        let task = irori_ui::run(cx, async move { steam.guide_overlay_state().await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            drop(this.update(cx, |this, cx| {
                this.loading = false;
                match res {
                    Ok(s) => {
                        this.state = s;
                        this.error = None;
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            }));
        })
        .detach();
    }

    fn request_toggle(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.loading || !self.state.available {
            return;
        }
        let Some(steam) = irori_ui::store_ports::steam_port(cx) else {
            return;
        };
        self.saving = true;
        self.error = None;
        cx.notify();
        let task = irori_ui::run(cx, async move { steam.guide_overlay_state().await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            drop(this.update_in(cx, |this, w, cx| match res {
                Ok(state) => {
                    this.state = state;
                    if !this.state.available || this.state.steam_running {
                        this.saving = false;
                        cx.notify();
                        if this.state.available {
                            this.open_close_confirm(next, w, cx);
                        }
                    } else {
                        this.apply_change(next, false, w, cx);
                    }
                }
                Err(e) => {
                    this.saving = false;
                    this.error = Some(format!("{e:#}").into());
                    cx.notify();
                }
            }));
        })
        .detach();
    }

    fn open_close_confirm(&self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (can_close, weak) = (self.state.can_close_steam, cx.entity().downgrade());
        let spec = ModalShellSpec {
            icon: Some((IconName::TriangleAlert, PillTone::Warning)),
            ..ModalShellSpec::new(t("settings.steam_launch.close.title_short"), 32.0)
        };
        let body = Rc::new(move |_: &mut Window, cx: &mut gpui_kit::App| {
            let msg = if can_close {
                t("settings.big_screen.steam_guide_overlay.close_body")
            } else {
                t("settings.steam_launch.session")
            };
            div()
                .text_sm()
                .text_color(UiColors::of(cx).muted)
                .child(msg)
                .into_any_element()
        });
        let footer = Rc::new(move |_: &mut Window, cx: &mut gpui_kit::App| {
            let mut actions: Vec<AnyElement> = vec![close_modal_button(
                "steam-guide-close-cancel",
                t("settings.common.cancel"),
            )];
            if can_close {
                let weak_c = weak.clone();
                actions.push(
                    CapsuleBtn::danger(
                        "steam-guide-close-confirm",
                        t("settings.steam_launch.close.confirm_short"),
                    )
                    .md()
                    .btn_icon(IconName::Check)
                    .on_press(move |_, w, cx| {
                        w.close_dialog(cx);
                        let weak_a = weak_c.clone();
                        w.defer(cx, move |w, cx| {
                            drop(
                                weak_a.update(cx, |this, cx| this.apply_change(next, true, w, cx)),
                            );
                        });
                    })
                    .into_any_element(),
                );
            }
            modal_footer(None, actions, cx)
        });
        open_modal_shell(spec, body, Some(footer), window, cx);
    }

    fn apply_change(
        &mut self,
        next: bool,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(steam) = irori_ui::store_ports::steam_port(cx) else {
            self.saving = false;
            return;
        };
        self.saving = true;
        self.error = None;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            if close {
                steam.close_steam().await?;
            }
            steam.set_guide_overlay_disabled(next).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            drop(this.update_in(cx, |this, w, cx| {
                this.saving = false;
                match res {
                    Ok(accounts) => {
                        this.state.disabled = next;
                        this.state.accounts = accounts;
                        this.state.steam_running = false;
                        this.error = None;
                        let msg = if next {
                            t("settings.big_screen.steam_guide_overlay.saved_off")
                        } else {
                            t("settings.big_screen.steam_guide_overlay.saved_on")
                        };
                        w.push_notification(Notification::success(msg), cx);
                    }
                    Err(e) if e.downcast_ref::<SteamRunning>().is_some() && !close => {
                        this.state.steam_running = true;
                        this.open_close_confirm(next, w, cx);
                    }
                    Err(e) => {
                        let msg = format!("{e:#}");
                        this.error = Some(msg.clone().into());
                        w.push_notification(
                            Notification::error(msg).title(t("settings.steam_launch.save_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            }));
        })
        .detach();
    }
}

impl Render for SteamGuideOverlayPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let in_game_mode = irori_core::platform::in_steam_game_mode();
        let help = if self.loading {
            t("settings.common.loading")
        } else if in_game_mode {
            t("settings.steam_launch.session")
        } else if !self.state.available {
            t("settings.big_screen.steam_guide_overlay.unavailable")
        } else {
            t("settings.big_screen.steam_guide_overlay.help")
        };
        let row = RowState {
            label: t("settings.big_screen.steam_guide_overlay.label"),
            help,
            error: self.error.clone(),
            ..Default::default()
        };
        let switch = Switch::new("steam-guide-overlay-toggle")
            .checked(self.state.disabled)
            .disabled(self.loading || self.saving || in_game_mode || !self.state.available)
            .accessibility_label(t("settings.big_screen.steam_guide_overlay.label"))
            .on_change(cx.listener(|this, on: &bool, w, cx| this.request_toggle(*on, w, cx)));
        field_row(row, switch.into_any_element(), cx)
    }
}

#[cfg(test)]
mod tests;

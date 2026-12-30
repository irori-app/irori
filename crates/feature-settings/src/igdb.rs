//! The IGDB panel of Media & metadata: the user's Twitch application
//! (client ID and secret), checked with Twitch before it is saved, and
//! forgetting it.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div,
};
use irori_extras::igdb::{ACCOUNT_GUIDE, Credentials};
use irori_services::IgdbStatus;
use irori_ui::components::{CapsuleBtn, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_inset;
use irori_ui::{backend, models};

use crate::launch_programs::CapsuleBtnExt as _;
use crate::user_actions::{make_input, subscribe_editor_inputs};
use crate::widgets::{capsule_input_shell, muted};

pub(crate) struct IgdbPanel {
    client_id: Entity<InputState>,
    client_secret: Entity<InputState>,
    status: Option<IgdbStatus>,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl IgdbPanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client_id = make_input(String::new(), t("settings.igdb.client_id"), window, cx);
        let client_secret = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.igdb.client_secret"))
                .masked(true)
        });
        let settings = models(cx).settings.clone();
        let mut subscriptions = subscribe_editor_inputs(
            &[&client_id, &client_secret],
            window,
            cx,
            Self::save,
            |_| true,
        );
        subscriptions.push(cx.observe(&settings, |this, _, cx| this.refresh(cx)));
        let mut this = Self {
            client_id,
            client_secret,
            status: None,
            saving: false,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    pub(super) fn connected(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.client_id.is_some())
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task =
            irori_ui::state::run_infallible(cx, async move { b.metadata.igdb_status().await });
        cx.spawn(async move |this, cx| {
            let status = task.await;
            let _ = this.update(cx, |this, cx| {
                this.status = status;
                cx.notify();
            });
        })
        .detach();
    }

    fn can_save(&self, cx: &App) -> bool {
        !self.saving
            && !self.client_id.read(cx).value().trim().is_empty()
            && !self.client_secret.read(cx).value().trim().is_empty()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(credentials) = Credentials::new(
            &self.client_id.read(cx).value(),
            &self.client_secret.read(cx).value(),
        ) {
            self.set(Some(credentials), window, cx);
        }
    }

    fn set(
        &mut self,
        credentials: Option<Credentials>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        self.saving = true;
        cx.notify();
        let (saving, b) = (credentials.is_some(), backend(cx));
        let task = irori_ui::run(cx, async move {
            b.metadata.set_igdb_credentials(credentials).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(()) => {
                        backend(cx).settings.update_app(|app| app.igdb = saving);
                        this.client_id
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.client_secret
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        if saving {
                            window.push_notification(
                                Notification::success(t("settings.igdb.saved")),
                                cx,
                            );
                        }
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("settings.igdb.save_failed")),
                        cx,
                    ),
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    fn render_application(&self, status: &IgdbStatus, cx: &mut Context<Self>) -> AnyElement {
        match &status.client_id {
            Some(id) => h_flex()
                .gap_2()
                .items_center()
                .child(Pill::tonal(t("settings.igdb.connected"), PillTone::Success))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .child(t_args("settings.igdb.saved_as", &[("id", id)])),
                )
                .child(
                    CapsuleBtn::ghost("igdb-forget", t("settings.igdb.forget"))
                        .off(self.saving)
                        .on_press(cx.listener(|this, _, window, cx| this.set(None, window, cx))),
                )
                .into_any_element(),
            None => h_flex()
                .gap_2()
                .flex_wrap()
                .items_center()
                .child(
                    capsule_input_shell(cx)
                        .flex_1()
                        .min_w_32()
                        .child(Input::new(&self.client_id).appearance(false)),
                )
                .child(
                    capsule_input_shell(cx).flex_1().min_w_32().child(
                        Input::new(&self.client_secret)
                            .appearance(false)
                            .mask_toggle(),
                    ),
                )
                .child(
                    CapsuleBtn::primary("igdb-save", t("settings.igdb.save"))
                        .btn_icon(IconName::Check)
                        .busy(self.saving)
                        .off(!self.can_save(cx))
                        .on_press(cx.listener(|this, _, window, cx| this.save(window, cx))),
                )
                .into_any_element(),
        }
    }
}

impl Render for IgdbPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let box_panel = surface_inset(cx).flex().flex_col().w_full().p_3().gap_2();
        let Some(status) = self.status.clone() else {
            return box_panel.child(muted(t("settings.igdb.looking"), cx));
        };
        box_panel
            .when(status.client_id.is_none(), |body| {
                body.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .child(Pill::tonal(t("settings.igdb.needs_key"), PillTone::Warning))
                        .child(
                            CapsuleBtn::ghost("igdb-guide", t("settings.igdb.open_guide"))
                                .xs()
                                .btn_icon(IconName::ExternalLink)
                                .on_press(|_, _, cx| cx.open_url(ACCOUNT_GUIDE)),
                        ),
                )
            })
            .child(self.render_application(&status, cx))
            .when(status.client_id.is_some() && !status.enabled, |body| {
                body.child(muted(t("settings.igdb.off_hint"), cx))
            })
    }
}

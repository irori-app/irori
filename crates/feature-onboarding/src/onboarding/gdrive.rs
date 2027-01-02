//! Optional Google Drive sync step in first-run desktop onboarding.
//!
//! Shown right before the summary step only when Google Drive OAuth credentials
//! are configured for this build (or via user BYOK settings).

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, rems,
};
use irori_core::cmd_spec::CancellationToken;
use irori_services_backups::BackupsServiceExt as _;
use irori_services_backups::sync::configure_gdrive_saves;
use irori_settings_schema::{CopyMode, SyncMode};
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _, GoogleMark, google_sign_in_button};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::common::{notify_error, notify_success};

use super::{OnboardingView, inset_bg, success_dot_pill};

impl OnboardingView {
    pub(super) fn start_gdrive_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gdrive_signing_in.is_some() || !self.gdrive_oauth_configured {
            return;
        }
        let cancel = CancellationToken::new();
        self.gdrive_sign_in_seq = self.gdrive_sign_in_seq.wrapping_add(1);
        let (seq, task_cancel, b) = (self.gdrive_sign_in_seq, cancel.clone(), backend(cx));
        self.gdrive_signing_in = Some(cancel.clone());
        cx.notify();
        let task = irori_ui::run(cx, async move { b.sign_in_gdrive(task_cancel).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                if this.gdrive_sign_in_seq == seq {
                    this.gdrive_signing_in = None;
                }
                match result {
                    Ok(email) => {
                        this.gdrive_account = Some(email);
                        notify_success(t("manage.onboarding.gdrive.signed_in"), w, cx);
                    }
                    Err(_) if cancel.is_cancelled() => {}
                    Err(err) => {
                        notify_error(t("manage.onboarding.gdrive.sign_in_failed"), &err, w, cx);
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("OnboardingView closed during Google Drive sign-in: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn reopen_gdrive_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gdrive_signing_in.is_none() {
            return;
        }
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || b2.reopen_gdrive_sign_in_browser())
                .await?
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |_, w, cx| {
                if let Err(err) = result {
                    notify_error(t("manage.onboarding.gdrive.sign_in_failed"), &err, w, cx);
                }
            }) {
                tracing::debug!("OnboardingView closed during Google Drive browser reopen: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn cancel_gdrive_sign_in(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.gdrive_signing_in.take() {
            cancel.cancel();
            cx.notify();
        }
    }

    pub(super) fn sign_out_gdrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gdrive_signing_out {
            return;
        }
        self.gdrive_signing_out = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || b2.sign_out_gdrive()).await?
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                this.gdrive_signing_out = false;
                match result {
                    Ok(()) => {
                        this.gdrive_account = None;
                        this.gdrive_saves = false;
                        this.gdrive_screenshots = false;
                    }
                    Err(err) => {
                        notify_error(t("manage.onboarding.gdrive.sign_out_failed"), &err, w, cx);
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("OnboardingView closed during Google Drive sign-out: {e:#}");
            }
        })
        .detach();
    }

    /// Persist Google Drive sync mode and chosen copy preferences when leaving
    /// the Google Drive onboarding step while signed in.
    pub(crate) fn commit_gdrive_step(&mut self, cx: &mut Context<Self>) {
        if self.gdrive_account.is_none() {
            return;
        }
        let saves = if self.gdrive_saves {
            CopyMode::Automatic
        } else {
            CopyMode::Off
        };
        let screenshots = self.gdrive_screenshots;
        let b = backend(cx);
        b.settings.update_app(|s| {
            s.sync.mode = SyncMode::GoogleDrive;
            s.sync.copies.backups = CopyMode::Automatic;
            s.sync.copies.screenshots = if screenshots {
                CopyMode::Automatic
            } else {
                CopyMode::Off
            };
        });
        let setup = configure_gdrive_saves(&b, saves);
        irori_ui::run(cx, async move {
            setup.await;
            if b.is_isolated() || b.settings.app().sync.mode != SyncMode::GoogleDrive {
                return Ok(());
            }
            if let Err(e) = b.sync_now().await {
                tracing::warn!("onboarding Google Drive sync failed: {e:#}");
            }
            if let Err(e) = b.send_cloud_copies(None).await {
                tracing::warn!("onboarding Google Drive cloud copies failed: {e:#}");
            }
            Ok(())
        })
        .detach();
    }

    pub(super) fn probe_startup(
        &self,
        default_path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let probe = irori_ui::run(cx, async move {
            let statuses = b.engine_statuses().await;
            let installed_engines = statuses.iter().filter(|s| s.is_installed()).count();
            let rom_systems = b.rom_sources().await.1.add.len();
            let b_drives = b.clone();
            let (drives, gdrive_configured, gdrive_account) = b
                .spawn_blocking(move || {
                    let drives = super::folder::probe_drives(default_path);
                    let configured = b_drives.gdrive_oauth_configured();
                    let account = configured.then(|| b_drives.gdrive_account()).flatten();
                    (drives, configured, account)
                })
                .await
                .unwrap_or_default();
            Ok((
                rom_systems,
                installed_engines,
                drives,
                gdrive_configured,
                gdrive_account,
            ))
        });
        cx.spawn_in(window, async move |this, cx| {
            let (rom_systems, installed_engines, drives, gdrive_configured, gdrive_account) =
                probe.await.unwrap_or_default();
            if let Err(e) = this.update(cx, |this, cx| {
                this.rom_systems = rom_systems;
                this.installed_engines = installed_engines;
                this.drives = drives;
                if this.ix == 0 {
                    this.gdrive_oauth_configured = gdrive_configured;
                }
                if this.gdrive_account.is_none() {
                    this.gdrive_account = gdrive_account;
                }
                cx.notify();
            }) {
                tracing::debug!("onboarding view dropped before startup probe finished: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn gdrive_summary_value(&self, cx: &Context<Self>) -> (SharedString, bool) {
        let Some(email) = &self.gdrive_account else {
            return (t("manage.onboarding.done.summary_gdrive_local"), true);
        };
        let mut active = vec![t("manage.onboarding.gdrive.item_backups").to_string()];
        if self.gdrive_saves && backend(cx).settings.app().sync.copies.saves == CopyMode::Automatic
        {
            active.push(t("manage.onboarding.gdrive.item_saves").to_string());
        }
        if self.gdrive_screenshots {
            active.push(t("manage.onboarding.gdrive.item_screenshots").to_string());
        }
        (
            t_args(
                "manage.onboarding.done.summary_gdrive_connected",
                &[("email", email), ("items", &active.join(", "))],
            ),
            false,
        )
    }

    pub(super) fn render_gdrive(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let radius = cx.theme().radius;
        let panel_bg = inset_bg(cx);
        let step_num = (self.ix + 1).to_string();
        let step_total = self.steps().len().to_string();
        let step_badge = t_args(
            "manage.onboarding.gdrive.step_badge",
            &[("current", &step_num), ("total", &step_total)],
        );

        let left_actions: AnyElement = if self.gdrive_signing_in.is_some() {
            v_flex()
                .w_full()
                .gap_2p5()
                .debug_selector(|| "onboarding-gdrive-waiting".into())
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Icon::new(IconName::ExternalLink)
                                .small()
                                .flex_shrink_0()
                                .text_color(c.muted),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(c.muted)
                                .child(t("manage.onboarding.gdrive.waiting")),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .child(
                            CapsuleBtn::outline(
                                "onboarding-gdrive-reopen",
                                t("manage.onboarding.gdrive.reopen_browser"),
                            )
                            .debug("onboarding-gdrive-reopen")
                            .btn_icon(IconName::ExternalLink)
                            .on_press(
                                cx.listener(|this, _, w, cx| this.reopen_gdrive_browser(w, cx)),
                            ),
                        )
                        .child(
                            CapsuleBtn::ghost(
                                "onboarding-gdrive-cancel",
                                t("manage.onboarding.gdrive.cancel"),
                            )
                            .debug("onboarding-gdrive-cancel")
                            .btn_icon(IconName::X)
                            .on_press(cx.listener(|this, _, _, cx| this.cancel_gdrive_sign_in(cx))),
                        ),
                )
                .into_any_element()
        } else if let Some(email) = &self.gdrive_account {
            h_flex()
                .w_full()
                .gap_2()
                .flex_wrap()
                .items_center()
                .justify_between()
                .px_3p5()
                .py_2p5()
                .rounded(radius)
                .bg(panel_bg)
                .border_1()
                .border_color(c.hairline)
                .debug_selector(|| "onboarding-gdrive-connected".into())
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(GoogleMark::new(rems(1.05)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_semibold()
                                .child(SharedString::from(email.clone())),
                        ),
                )
                .child(
                    CapsuleBtn::ghost(
                        "onboarding-gdrive-sign-out",
                        t("manage.onboarding.gdrive.sign_out"),
                    )
                    .debug("onboarding-gdrive-sign-out")
                    .btn_icon(IconName::LogOut)
                    .busy(self.gdrive_signing_out)
                    .on_press(cx.listener(|this, _, w, cx| this.sign_out_gdrive(w, cx))),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_2p5()
                .items_start()
                .debug_selector(|| "onboarding-gdrive-signed-out".into())
                .child(google_sign_in_button(
                    "onboarding-gdrive-sign-in",
                    "onboarding-gdrive-sign-in",
                    t("manage.onboarding.gdrive.continue_google"),
                    false,
                    false,
                    cx.listener(|this, _, w, cx| this.start_gdrive_sign_in(w, cx)),
                    cx,
                ))
                .child(
                    CapsuleBtn::ghost(
                        "onboarding-gdrive-skip",
                        t("manage.onboarding.gdrive.skip_now"),
                    )
                    .debug("onboarding-gdrive-skip")
                    .on_press(cx.listener(|this, _, _, cx| this.next(cx))),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("manage.onboarding.gdrive.privacy_note")),
                )
                .into_any_element()
        };

        let left_col = v_flex()
            .flex_1()
            .min_w(rems(18.))
            .gap_3p5()
            .justify_between()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(GoogleMark::new(rems(1.35)))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.muted)
                                    .child(step_badge),
                            ),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_bold()
                            .child(t("manage.onboarding.gdrive.title")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(c.muted)
                            .child(t("manage.onboarding.gdrive.desc")),
                    ),
            )
            .child(left_actions);

        let right_col = if self.gdrive_account.is_some() {
            self.render_gdrive_live_controls(radius, panel_bg, c, cx)
        } else {
            self.render_gdrive_preview(radius, panel_bg, c)
        };

        h_flex()
            .w_full()
            .flex_wrap()
            .gap_5()
            .items_stretch()
            .debug_selector(|| "onboarding-gdrive-step".into())
            .child(left_col)
            .child(right_col)
            .into_any_element()
    }

    fn render_gdrive_preview(
        &self,
        radius: gpui_kit::Pixels,
        panel_bg: gpui_kit::Hsla,
        c: UiColors,
    ) -> AnyElement {
        let preview_row = |label: SharedString, tag: SharedString| {
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_2()
                .items_center()
                .justify_between()
                .border_t_1()
                .border_color(c.hairline)
                .child(div().flex_1().min_w_0().truncate().text_sm().child(label))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(c.muted)
                        .child(tag),
                )
        };

        v_flex()
            .flex_1()
            .min_w(rems(18.))
            .rounded(radius)
            .border_1()
            .border_color(c.hairline)
            .bg(panel_bg)
            .overflow_hidden()
            .debug_selector(|| "onboarding-gdrive-preview".into())
            .child(
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("manage.onboarding.gdrive.preview_title")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("manage.onboarding.gdrive.preview_sub")),
                    ),
            )
            .child(preview_row(
                t("manage.onboarding.gdrive.item_backups"),
                t("manage.onboarding.gdrive.tag_default"),
            ))
            .child(preview_row(
                t("manage.onboarding.gdrive.item_saves"),
                t("manage.onboarding.gdrive.tag_optional"),
            ))
            .child(preview_row(
                t("manage.onboarding.gdrive.item_screenshots"),
                t("manage.onboarding.gdrive.tag_optional"),
            ))
            .into_any_element()
    }

    fn render_gdrive_live_controls(
        &self,
        radius: gpui_kit::Pixels,
        panel_bg: gpui_kit::Hsla,
        c: UiColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let backups_row = h_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_2()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(c.hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_medium()
                    .child(t("manage.onboarding.gdrive.item_backups")),
            )
            .child(success_dot_pill(
                t("manage.onboarding.gdrive.tag_active"),
                panel_bg,
                cx,
            ));

        type ToggleCb = Box<dyn Fn(&mut OnboardingView, &bool, &mut Context<OnboardingView>)>;
        let switch_row =
            |id: &'static str, label: SharedString, checked: bool, on_change: ToggleCb| {
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .debug_selector(move || id.into())
                            .child(
                                Switch::new(id)
                                    .checked(checked)
                                    .accessibility_label(label)
                                    .on_change(cx.listener(move |this, val: &bool, _, cx| {
                                        on_change(this, val, cx);
                                        cx.notify();
                                    })),
                            ),
                    )
            };

        v_flex()
            .flex_1()
            .min_w(rems(18.))
            .rounded(radius)
            .border_1()
            .border_color(c.hairline)
            .bg(panel_bg)
            .overflow_hidden()
            .debug_selector(|| "onboarding-gdrive-controls".into())
            .child(
                div()
                    .w_full()
                    .px_4()
                    .py_3()
                    .text_sm()
                    .font_semibold()
                    .child(t("manage.onboarding.gdrive.controls_title")),
            )
            .child(backups_row)
            .child(switch_row(
                "onboarding-gdrive-saves",
                t("manage.onboarding.gdrive.item_saves"),
                self.gdrive_saves,
                Box::new(|this, val, _| this.gdrive_saves = *val),
            ))
            .child(switch_row(
                "onboarding-gdrive-screenshots",
                t("manage.onboarding.gdrive.item_screenshots"),
                self.gdrive_screenshots,
                Box::new(|this, val, _| this.gdrive_screenshots = *val),
            ))
            .into_any_element()
    }
}

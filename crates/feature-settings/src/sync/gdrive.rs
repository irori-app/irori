//! Native Google Drive sync UI and async OAuth handlers for [`SyncPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::process::CancellationToken;
use irori_services_backups::{BackupsServiceExt as _, GDriveOAuthApp};
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _};
use irori_ui::i18n::{t, t_args};
use irori_ui::{BackendTask, UiColors, backend};

use crate::widgets::{
    ConfirmDialogSpec, capsule_input_shell, disclosure_row, label_with_tooltip, muted,
    open_confirm_dialog,
};

use super::SyncPanel;

struct GDriveSnapshot {
    account: Option<String>,
    has_builtin: bool,
    custom_client_id: Option<String>,
}

/// Google Drive sync UI state owned by [`SyncPanel`]. Cancels any active OAuth
/// sign-in token when dropped.
pub(crate) struct GDriveState {
    pub(crate) folder: Entity<InputState>,
    pub(crate) client_id: Entity<InputState>,
    pub(crate) client_secret: Entity<InputState>,
    pub(crate) loaded: bool,
    pub(crate) account: Option<String>,
    pub(crate) has_builtin: bool,
    pub(crate) has_custom: bool,
    pub(crate) custom_client_id: Option<String>,
    pub(crate) byok_expanded: Option<bool>,
    pub(crate) signing_in: Option<CancellationToken>,
    sign_in_seq: u64,
    pub(crate) load_gen: u64,
    pub(crate) saving_oauth: bool,
    pub(crate) signing_out: bool,
}

impl Drop for GDriveState {
    fn drop(&mut self) {
        if let Some(cancel) = self.signing_in.take() {
            cancel.cancel();
        }
    }
}

impl GDriveState {
    pub(super) fn new(
        initial_folder: &str,
        window: &mut Window,
        cx: &mut Context<SyncPanel>,
    ) -> (Self, Vec<Subscription>) {
        let mut mk = |ph: SharedString, val: &str, masked: bool, cx: &mut Context<SyncPanel>| {
            let val = val.to_string();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(ph)
                    .default_value(val)
                    .masked(masked)
            })
        };
        let folder = mk(
            t("settings.sync.gdrive_folder_placeholder"),
            initial_folder,
            false,
            cx,
        );
        let client_id = mk(t("settings.sync.gdrive_client_id"), "", false, cx);
        let client_secret = mk(t("settings.sync.gdrive_client_secret"), "", true, cx);
        let subs = vec![
            cx.subscribe_in(&folder, window, |this, _, ev: &InputEvent, w, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.commit_gdrive_folder(w, cx);
                }
            }),
            cx.subscribe_in(&client_id, window, |this, _, ev: &InputEvent, w, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.save_gdrive_oauth(w, cx);
                } else if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&client_secret, window, |this, _, ev: &InputEvent, w, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.save_gdrive_oauth(w, cx);
                }
            }),
        ];
        let state = Self {
            folder,
            client_id,
            client_secret,
            loaded: false,
            account: None,
            has_builtin: false,
            has_custom: false,
            custom_client_id: None,
            byok_expanded: None,
            signing_in: None,
            sign_in_seq: 0,
            load_gen: 0,
            saving_oauth: false,
            signing_out: false,
        };
        (state, subs)
    }

    pub(super) fn bump_load_gen(&mut self) -> u64 {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.load_gen
    }

    pub(super) fn has_active_work(&self) -> bool {
        self.signing_in.is_some() || self.saving_oauth || self.signing_out
    }

    pub(crate) fn oauth_configured(&self) -> bool {
        self.has_builtin || self.has_custom
    }

    pub(crate) fn is_byok_expanded(&self) -> bool {
        self.byok_expanded
            .unwrap_or(self.loaded && !self.has_builtin && !self.has_custom)
    }

    pub(super) fn retranslate_inputs(&mut self, window: &mut Window, cx: &mut Context<SyncPanel>) {
        for (input, ph) in [
            (&self.folder, t("settings.sync.gdrive_folder_placeholder")),
            (&self.client_id, t("settings.sync.gdrive_client_id")),
            (&self.client_secret, t("settings.sync.gdrive_client_secret")),
        ] {
            input.update(cx, |s, cx| s.set_placeholder(ph, window, cx));
        }
    }
}

fn input_box(state: &Entity<InputState>, id: &'static str, label: SharedString, cx: &App) -> Div {
    let input = Input::new(state).id(id).appearance(false);
    capsule_input_shell(cx).child(input.aria_label(label).w_full())
}

fn flex_input(state: &Entity<InputState>, id: &'static str, label: SharedString, cx: &App) -> Div {
    input_box(state, id, label, cx).flex_1().min_w_40()
}

fn error_toast(title: SharedString, err: anyhow::Error, w: &mut Window, cx: &mut App) {
    w.push_notification(Notification::error(format!("{err:#}")).title(title), cx);
}

fn status_row(icon: IconName, color: Hsla, text: SharedString, subtle: bool, c: UiColors) -> Div {
    let ic = Icon::new(icon).small().flex_shrink_0().text_color(color);
    let label = div().flex_1().min_w_0().truncate().child(text);
    let label = if subtle {
        label.text_xs().text_color(c.muted)
    } else {
        label.text_sm().font_medium()
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(ic)
        .child(label)
}

fn action_row(left: impl IntoElement, right: impl IntoElement) -> Div {
    h_flex()
        .w_full()
        .gap_2()
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(left)
        .child(div().flex_shrink_0().child(right))
}

impl SyncPanel {
    fn finish_gdrive<T: Send + 'static>(
        &self,
        task: BackendTask<T>,
        label: &'static str,
        on_done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let value = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                on_done(this, value, w, cx);
                cx.notify();
            }) {
                tracing::debug!("SyncPanel closed during Google Drive {label}: {e:#}");
            }
        })
        .detach();
    }

    /// Load Google Drive account and OAuth configuration off the UI thread.
    pub(super) fn load_gdrive_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (gen_id, b) = (self.gdrive.bump_load_gen(), backend(cx));
        let task = irori_ui::state::run_infallible(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || GDriveSnapshot {
                account: b2.gdrive_account(),
                has_builtin: b2.gdrive_has_builtin_oauth(),
                custom_client_id: b2.gdrive_custom_client_id(),
            })
            .await
            .ok()
        });
        self.finish_gdrive(
            task,
            "load",
            move |this, snap, w, cx| {
                let Some(snap) = snap.flatten().filter(|_| this.gdrive.load_gen == gen_id) else {
                    return;
                };
                this.gdrive.loaded = true;
                this.gdrive.account = snap.account;
                this.gdrive.has_builtin = snap.has_builtin;
                this.gdrive.has_custom = snap.custom_client_id.is_some();
                this.gdrive.custom_client_id = snap.custom_client_id.clone();
                if this.gdrive.client_id.read(cx).value().trim().is_empty()
                    && let Some(cid) = snap.custom_client_id
                {
                    this.gdrive
                        .client_id
                        .update(cx, |s, cx| s.set_value(cid, w, cx));
                }
                if this.gdrive.account.is_some() {
                    this.refresh(cx);
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn commit_gdrive_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.gdrive.folder.read(cx).value().trim().to_string();
        let b = backend(cx);
        if b.settings.app().sync.gdrive_folder == folder {
            return;
        }
        b.settings.update_app(|s| s.sync.gdrive_folder = folder);
        if self.gdrive.account.is_some() {
            self.sync_now(false, window, cx);
        }
    }

    pub(super) fn start_gdrive_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gdrive.signing_in.is_some() || !self.gdrive.oauth_configured() {
            return;
        }
        self.commit_texts(cx);
        let cancel = CancellationToken::new();
        self.gdrive.sign_in_seq = self.gdrive.sign_in_seq.wrapping_add(1);
        let (seq, task_cancel, b) = (self.gdrive.sign_in_seq, cancel.clone(), backend(cx));
        self.gdrive.signing_in = Some(cancel.clone());
        cx.notify();
        let task = irori_ui::run(cx, async move { b.sign_in_gdrive(task_cancel).await });
        self.finish_gdrive(
            task,
            "sign-in",
            move |this, result, w, cx| {
                if this.gdrive.sign_in_seq == seq {
                    this.gdrive.signing_in = None;
                }
                match result {
                    Ok(email) => {
                        this.gdrive.bump_load_gen();
                        this.gdrive.account = Some(email);
                        let ok = Notification::success(t("settings.sync.gdrive_signed_in"));
                        w.push_notification(ok, cx);
                        this.measure_copies(cx);
                        this.sync_now(false, w, cx);
                    }
                    Err(_) if cancel.is_cancelled() => {}
                    Err(e) => error_toast(t("settings.sync.gdrive_sign_in_failed"), e, w, cx),
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn cancel_gdrive_sign_in(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.gdrive.signing_in.take() {
            cancel.cancel();
            cx.notify();
        }
    }

    pub(crate) fn confirm_sign_out_gdrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let spec = ConfirmDialogSpec {
            id_prefix: "sync-gdrive-sign-out",
            icon: IconName::LogOut,
            title: t("settings.sync.gdrive_sign_out_title"),
            description: t("settings.sync.gdrive_sign_out_description"),
            confirm_label: t("settings.sync.gdrive_sign_out"),
            danger: true,
        };
        open_confirm_dialog(
            spec,
            move |w, cx| {
                if let Err(e) = weak.update(cx, |this, cx| this.sign_out_gdrive(w, cx)) {
                    tracing::debug!("SyncPanel closed before Google Drive sign-out: {e:#}");
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn sign_out_gdrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gdrive.signing_out {
            return;
        }
        self.gdrive.signing_out = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || b2.sign_out_gdrive()).await?
        });
        self.finish_gdrive(
            task,
            "sign-out",
            |this, result, w, cx| {
                this.gdrive.signing_out = false;
                match result {
                    Ok(()) => {
                        this.gdrive.bump_load_gen();
                        this.gdrive.account = None;
                    }
                    Err(e) => error_toast(t("settings.sync.gdrive_sign_out_failed"), e, w, cx),
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn save_gdrive_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let client_id = self.gdrive.client_id.read(cx).value().trim().to_string();
        if client_id.is_empty() {
            return;
        }
        let secret = self.gdrive.client_secret.read(cx).value();
        let app = GDriveOAuthApp {
            client_id,
            client_secret: secret.trim().to_string(),
        };
        self.update_gdrive_oauth(Some(app), window, cx);
    }

    pub(crate) fn clear_gdrive_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_gdrive_oauth(None, window, cx);
    }

    fn update_gdrive_oauth(
        &mut self,
        app: Option<GDriveOAuthApp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gdrive.saving_oauth {
            return;
        }
        self.gdrive.saving_oauth = true;
        cx.notify();
        let (saved_id, b) = (app.as_ref().map(|a| a.client_id.clone()), backend(cx));
        let task = irori_ui::run(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || b2.set_gdrive_oauth_app(app))
                .await?
        });
        self.finish_gdrive(
            task,
            "oauth-update",
            move |this, result, w, cx| {
                this.gdrive.saving_oauth = false;
                match result {
                    Ok(()) => {
                        this.gdrive.bump_load_gen();
                        this.gdrive
                            .client_secret
                            .update(cx, |s, cx| s.set_value("", w, cx));
                        let msg = if let Some(cid) = saved_id {
                            this.gdrive.has_custom = true;
                            this.gdrive.custom_client_id = Some(cid);
                            this.gdrive.byok_expanded = Some(false);
                            t("settings.sync.gdrive_oauth_saved")
                        } else {
                            this.gdrive.has_custom = false;
                            this.gdrive.custom_client_id = None;
                            this.gdrive
                                .client_id
                                .update(cx, |s, cx| s.set_value("", w, cx));
                            this.gdrive.byok_expanded = None;
                            t("settings.sync.gdrive_oauth_cleared")
                        };
                        w.push_notification(Notification::success(msg), cx);
                    }
                    Err(e) => error_toast(t("settings.sync.gdrive_oauth_failed"), e, w, cx),
                }
            },
            window,
            cx,
        );
    }

    /// Render the Google Drive connection section and collapsible BYOK OAuth disclosure.
    pub(super) fn render_gdrive(&self, c: UiColors, cx: &Context<Self>) -> AnyElement {
        let tip = |id, text| Some((SharedString::new_static(id), text));
        let account = if let Some(email) = &self.gdrive.account {
            let label = t("settings.sync.gdrive_folder_label");
            let status_txt = t_args("settings.sync.gdrive_signed_in_as", &[("email", email)]);
            let status = status_row(IconName::CircleCheck, c.success_fg, status_txt, false, c);
            let sign_out =
                CapsuleBtn::ghost("sync-gdrive-sign-out", t("settings.sync.gdrive_sign_out"))
                    .btn_icon(IconName::LogOut)
                    .busy(self.gdrive.signing_out)
                    .on_press(cx.listener(|this, _, w, cx| this.confirm_sign_out_gdrive(w, cx)));
            let folder =
                input_box(&self.gdrive.folder, "sync-gdrive-folder", label.clone(), cx).w_full();
            let folder_lbl = label_with_tooltip(
                label,
                tip(
                    "sync-gdrive-folder-hint",
                    t("settings.sync.gdrive_folder_hint"),
                ),
                c.muted,
            );
            v_flex()
                .w_full()
                .gap_2p5()
                .debug_selector(|| "sync-gdrive-signed-in".into())
                .child(action_row(status, sign_out))
                .child(v_flex().w_full().gap_1().child(folder_lbl).child(folder))
                .into_any_element()
        } else {
            let row = if self.gdrive.signing_in.is_some() {
                let wait_txt = t("settings.sync.gdrive_waiting_browser");
                let waiting = status_row(IconName::ExternalLink, c.muted, wait_txt, true, c);
                let cancel = CapsuleBtn::outline("sync-gdrive-cancel", t("settings.common.cancel"))
                    .btn_icon(IconName::X)
                    .on_press(cx.listener(|this, _, _, cx| this.cancel_gdrive_sign_in(cx)));
                action_row(waiting, cancel).debug_selector(|| "sync-gdrive-waiting".into())
            } else {
                let sign_in =
                    CapsuleBtn::primary("sync-gdrive-sign-in", t("settings.sync.gdrive_sign_in"))
                        .btn_icon(IconName::LogIn)
                        .off(!self.gdrive.oauth_configured())
                        .on_press(cx.listener(|this, _, w, cx| this.start_gdrive_sign_in(w, cx)));
                let acct_lbl = label_with_tooltip(
                    t("settings.sync.gdrive_account_label"),
                    tip("sync-gdrive-hint", t("settings.sync.gdrive_hint")),
                    c.muted,
                );
                action_row(acct_lbl, sign_in)
            };
            div()
                .w_full()
                .debug_selector(|| "sync-gdrive-signed-out".into())
                .child(row)
                .into_any_element()
        };
        v_flex()
            .w_full()
            .child(div().w_full().px_4().py_3().child(account))
            .child(self.render_gdrive_byok(c, cx))
            .into_any_element()
    }

    fn render_gdrive_byok(&self, c: UiColors, cx: &Context<Self>) -> AnyElement {
        let expanded = self.gdrive.is_byok_expanded();
        let summary = match (
            self.gdrive.has_custom,
            self.gdrive.loaded && !self.gdrive.has_builtin,
        ) {
            (true, _) => Some(t("settings.sync.gdrive_oauth_custom_active")),
            (false, true) => Some(t("settings.sync.gdrive_oauth_needed")),
            _ => None,
        };
        let disc = disclosure_row(
            "sync-gdrive-byok-disclosure",
            Some(IconName::KeyRound),
            t("settings.sync.gdrive_oauth_title"),
            summary,
            expanded,
            cx,
            cx.listener(|this, _, _, cx| {
                this.gdrive.byok_expanded = Some(!this.gdrive.is_byok_expanded());
                cx.notify();
            }),
        );
        let mut col = v_flex()
            .w_full()
            .border_t_1()
            .border_color(c.hairline)
            .child(
                div()
                    .w_full()
                    .debug_selector(|| "sync-gdrive-byok-disclosure".into())
                    .child(disc),
            );
        if expanded {
            let id_empty = self.gdrive.client_id.read(cx).value().trim().is_empty();
            let save = CapsuleBtn::outline("sync-gdrive-oauth-save", t("settings.common.save"))
                .btn_icon(IconName::Check)
                .busy(self.gdrive.saving_oauth)
                .off(id_empty)
                .on_press(cx.listener(|this, _, w, cx| this.save_gdrive_oauth(w, cx)));
            let buttons = h_flex()
                .gap_1p5()
                .items_center()
                .flex_shrink_0()
                .child(save)
                .when(self.gdrive.has_custom, |row| {
                    let clear =
                        CapsuleBtn::ghost("sync-gdrive-oauth-clear", t("settings.sync.clear"))
                            .off(self.gdrive.saving_oauth)
                            .on_press(cx.listener(|this, _, w, cx| this.clear_gdrive_oauth(w, cx)));
                    row.child(clear)
                });
            let (id_lbl, sec_lbl) = (
                t("settings.sync.gdrive_client_id"),
                t("settings.sync.gdrive_client_secret"),
            );
            let id_in = flex_input(&self.gdrive.client_id, "sync-gdrive-client-id", id_lbl, cx);
            let sec_in = flex_input(
                &self.gdrive.client_secret,
                "sync-gdrive-client-secret",
                sec_lbl,
                cx,
            );
            let mut fields = v_flex()
                .w_full()
                .px_4()
                .pb_3()
                .pt_1()
                .gap_2()
                .debug_selector(|| "sync-gdrive-byok-fields".into());
            if !self.gdrive.oauth_configured() {
                fields = fields.child(muted(t("settings.sync.gdrive_oauth_help"), cx));
            }
            let row = h_flex().w_full().gap_2().flex_wrap().items_center();
            col = col.child(fields.child(row.child(id_in).child(sec_in).child(buttons)));
        }
        col.into_any_element()
    }
}

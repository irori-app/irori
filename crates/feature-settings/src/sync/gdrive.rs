//! Native Google Drive sync state, async OAuth handlers, and thin UI binding
//! for [`SyncPanel`]. Presentational widgets live in `irori_ui::components::gdrive_sync`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::{CancellationToken, util::format_bytes};
use irori_services::Backend;
use irori_services_backups::sync::copies::CopyKind;
use irori_services_backups::{BackupsServiceExt as _, GDriveOAuthApp};
use irori_settings_schema::{CopyMode, CopyPrefs, SyncMode};
use irori_ui::components::gdrive_sync::{
    GDriveAdvancedProps, GDriveCopyOption, GDriveExpiredProps, GDrivePostLoginPickerProps,
    PostLoginCopyPicker, gdrive_advanced_section, gdrive_expired_row, gdrive_post_login_picker,
    gdrive_signed_in_row, gdrive_signed_out_row, gdrive_waiting_row,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{BackendTask, UiColors, backend};

use crate::widgets::{ConfirmDialogSpec, open_confirm_dialog};

use super::{SyncPanel, SyncPanelEvent};

struct GDriveSnapshot {
    account: Option<String>,
    has_builtin: bool,
    custom_client_id: Option<String>,
}

/// Google Drive sync UI state owned by [`SyncPanel`].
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
    pub(super) preparing_saves: Option<CopyMode>,
    save_setup_seq: u64,
    pub(crate) post_login_picker: Option<PostLoginCopyPicker>,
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
        let mut mk = |ph, val: &str, masked, cx: &mut Context<SyncPanel>| {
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
            preparing_saves: None,
            save_setup_seq: 0,
            post_login_picker: None,
        };
        (state, subs)
    }

    pub(super) fn bump_load_gen(&mut self) -> u64 {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.load_gen
    }

    pub(super) fn has_active_work(&self) -> bool {
        self.signing_in.is_some()
            || self.saving_oauth
            || self.signing_out
            || self.preparing_saves.is_some()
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

fn error_toast(title: SharedString, err: anyhow::Error, w: &mut Window, cx: &mut gpui_kit::App) {
    w.push_notification(Notification::error(format!("{err:#}")).title(title), cx);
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

    pub(super) fn run_gdrive_blocking<T: Send + 'static>(
        &self,
        label: &'static str,
        work: impl FnOnce(Backend) -> anyhow::Result<T> + Send + 'static,
        on_done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || work(b2)).await?
        });
        self.finish_gdrive(task, label, on_done, window, cx);
    }

    pub(super) fn load_gdrive_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gen_id = self.gdrive.bump_load_gen();
        self.run_gdrive_blocking(
            "load",
            |b| {
                Ok(GDriveSnapshot {
                    account: b.gdrive_account(),
                    has_builtin: b.gdrive_has_builtin_oauth(),
                    custom_client_id: b.gdrive_custom_client_id(),
                })
            },
            move |this, snap, w, cx| {
                let Some(snap) = snap.ok().filter(|_| this.gdrive.load_gen == gen_id) else {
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

    pub(crate) fn on_gdrive_signed_in(
        &mut self,
        email: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.gdrive.bump_load_gen();
        self.gdrive.account = Some(email);
        if let Some(last) = &mut self.status.last
            && last.session_expired
        {
            last.session_expired = false;
            last.error = None;
        }
        window.push_notification(
            Notification::success(t("settings.sync.gdrive_signed_in")),
            cx,
        );
        self.measure_copies(cx);
        let copies = backend(cx).settings.app().sync.copies.clone();
        if copies == CopyPrefs::default() {
            self.gdrive.post_login_picker = Some(PostLoginCopyPicker::default());
        } else {
            self.gdrive.post_login_picker = None;
            if copies.saves != CopyMode::Off && matches!(self.ludusavi.info(cx), Some(None)) {
                self.setup_gdrive_saves(copies.saves, false, window, cx);
            }
            self.sync_now(false, window, cx);
        }
        cx.notify();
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
                    Ok(email) => this.on_gdrive_signed_in(email, w, cx),
                    Err(_) if cancel.is_cancelled() => {}
                    Err(e) => error_toast(t("settings.sync.gdrive_sign_in_failed"), e, w, cx),
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn reopen_gdrive_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gdrive.signing_in.is_none() {
            return;
        }
        self.run_gdrive_blocking(
            "reopen-browser",
            |b| b.reopen_gdrive_sign_in_browser(),
            |_, res, w, cx| {
                if let Err(e) = res {
                    error_toast(t("settings.sync.gdrive_sign_in_failed"), e, w, cx);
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

    pub(super) fn setup_gdrive_saves(
        &mut self,
        mode: CopyMode,
        send_after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gdrive.preparing_saves == Some(mode) {
            return;
        }
        let b = backend(cx);
        let setup = irori_services_backups::sync::configure_gdrive_saves(&b, mode);
        self.gdrive.save_setup_seq = self.gdrive.save_setup_seq.wrapping_add(1);
        let seq = self.gdrive.save_setup_seq;
        self.gdrive.preparing_saves = (mode != CopyMode::Off).then_some(mode);
        cx.notify();
        let task = irori_ui::state::run_infallible(cx, setup);
        self.finish_gdrive(
            task,
            "save setup",
            move |this, result, window, cx| {
                if seq != this.gdrive.save_setup_seq {
                    return;
                }
                this.gdrive.preparing_saves = None;
                if result == Some(true) {
                    cx.emit(SyncPanelEvent::LudusaviReady);
                    this.measure_copies(cx);
                }
                let prefs = &b.settings.app().sync;
                if send_after
                    && prefs.mode == SyncMode::GoogleDrive
                    && this.can_sync(cx)
                    && prefs.copies != CopyPrefs::default()
                {
                    this.send_copies(window, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn apply_post_login_copies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.gdrive.post_login_picker.take() else {
            return;
        };
        let mode = |on| {
            if on {
                CopyMode::Automatic
            } else {
                CopyMode::Off
            }
        };
        backend(cx).settings.update_app(|s| {
            s.sync.copies.backups = mode(p.backups);
            s.sync.copies.screenshots = mode(p.screenshots);
        });
        self.setup_gdrive_saves(mode(p.saves), true, window, cx);
        self.sync_now(!p.saves, window, cx);
    }

    pub(crate) fn dismiss_post_login_copies(&mut self, cx: &mut Context<Self>) {
        if self.gdrive.post_login_picker.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn confirm_sign_out_gdrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "sync-gdrive-sign-out",
                icon: IconName::LogOut,
                title: t("settings.sync.gdrive_sign_out_title"),
                description: t("settings.sync.gdrive_sign_out_description"),
                confirm_label: t("settings.sync.gdrive_sign_out"),
                danger: true,
            },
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
        self.run_gdrive_blocking(
            "sign-out",
            |b| b.sign_out_gdrive(),
            |this, res, w, cx| {
                this.gdrive.signing_out = false;
                match res {
                    Ok(()) => {
                        this.gdrive.bump_load_gen();
                        this.gdrive.account = None;
                        this.gdrive.post_login_picker = None;
                    }
                    Err(e) => error_toast(t("settings.sync.gdrive_sign_out_failed"), e, w, cx),
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn save_gdrive_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_string();
        let client_id = value(&self.gdrive.client_id);
        if client_id.is_empty() {
            return;
        }
        let client_secret = value(&self.gdrive.client_secret);
        self.update_gdrive_oauth(
            Some(GDriveOAuthApp {
                client_id,
                client_secret,
            }),
            window,
            cx,
        );
    }

    pub(crate) fn clear_gdrive_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_gdrive_oauth(None, window, cx);
    }

    pub(crate) fn import_gdrive_oauth_file(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gdrive.saving_oauth {
            return;
        }
        self.gdrive.saving_oauth = true;
        cx.notify();
        self.run_gdrive_blocking(
            "import-json",
            move |b| b.import_gdrive_oauth_json_file(&path),
            |this, res, w, cx| {
                this.gdrive.saving_oauth = false;
                match res {
                    Ok(cid) => this.apply_oauth_saved(Some(cid), w, cx),
                    Err(e) => error_toast(t("settings.sync.gdrive_import_json_failed"), e, w, cx),
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn pick_gdrive_oauth_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_path(
            true,
            t("settings.sync.gdrive_import_json"),
            |this, path, w, cx| this.import_gdrive_oauth_file(path, w, cx),
            window,
            cx,
        );
    }

    fn apply_oauth_saved(
        &mut self,
        saved_id: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.gdrive.bump_load_gen();
        self.gdrive
            .client_secret
            .update(cx, |s, cx| s.set_value("", w, cx));
        self.gdrive.has_custom = saved_id.is_some();
        self.gdrive.byok_expanded = self.gdrive.has_custom.then_some(false);
        self.gdrive.custom_client_id = saved_id.clone();
        let msg = if self.gdrive.has_custom {
            t("settings.sync.gdrive_oauth_saved")
        } else {
            t("settings.sync.gdrive_oauth_cleared")
        };
        let next_id = saved_id.unwrap_or_default();
        self.gdrive
            .client_id
            .update(cx, |s, cx| s.set_value(next_id, w, cx));
        w.push_notification(Notification::success(msg), cx);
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
        let saved_id = app.as_ref().map(|a| a.client_id.clone());
        self.run_gdrive_blocking(
            "oauth-update",
            move |b| b.set_gdrive_oauth_app(app),
            move |this, res, w, cx| {
                this.gdrive.saving_oauth = false;
                match res {
                    Ok(()) => this.apply_oauth_saved(saved_id, w, cx),
                    Err(e) => error_toast(t("settings.sync.gdrive_oauth_failed"), e, w, cx),
                }
            },
            window,
            cx,
        );
    }

    fn copy_size_label(&self, kind: CopyKind) -> Option<SharedString> {
        let s = self.sizes.as_ref()?.iter().find(|s| s.kind == kind)?;
        Some(if s.files == 0 {
            t("settings.sync.copies.size_empty")
        } else {
            format_bytes(s.bytes).into()
        })
    }

    pub(super) fn render_gdrive(&self, c: UiColors, cx: &Context<Self>) -> AnyElement {
        let expired = self.is_gdrive_session_expired();
        let account = if self.gdrive.signing_in.is_some() {
            gdrive_waiting_row(
                t("settings.sync.gdrive_waiting_browser"),
                t("settings.sync.gdrive_reopen_browser"),
                t("settings.common.cancel"),
                cx.listener(|this, _, w, cx| this.reopen_gdrive_browser(w, cx)),
                cx.listener(|this, _, _, cx| this.cancel_gdrive_sign_in(cx)),
                cx,
            )
        } else if let Some(email) = &self.gdrive.account {
            if expired {
                gdrive_expired_row(
                    GDriveExpiredProps {
                        expired_label: t("settings.sync.gdrive_session_expired"),
                        reconnect_label: t("settings.sync.gdrive_sign_in_again"),
                        sign_out_label: t("settings.sync.gdrive_sign_out"),
                        warn_fg: c.warn_fg,
                        oauth_configured: self.gdrive.oauth_configured(),
                        signing_out: self.gdrive.signing_out,
                        on_reconnect: Box::new(
                            cx.listener(|this, _, w, cx| this.start_gdrive_sign_in(w, cx)),
                        ),
                        on_sign_out: Box::new(
                            cx.listener(|this, _, w, cx| this.confirm_sign_out_gdrive(w, cx)),
                        ),
                    },
                    cx,
                )
            } else {
                gdrive_signed_in_row(
                    t_args("settings.sync.gdrive_signed_in_as", &[("email", email)]),
                    t("settings.sync.gdrive_sign_out"),
                    self.gdrive.signing_out,
                    cx.listener(|this, _, w, cx| this.confirm_sign_out_gdrive(w, cx)),
                    cx,
                )
            }
        } else {
            gdrive_signed_out_row(
                t("settings.sync.gdrive_account_label"),
                t("settings.sync.gdrive_hint"),
                t("settings.sync.gdrive_continue"),
                self.gdrive.oauth_configured(),
                cx.listener(|this, _, w, cx| this.start_gdrive_sign_in(w, cx)),
                cx,
            )
        };

        let mut col = v_flex()
            .w_full()
            .child(div().w_full().px_4().py_3().child(account));
        if self.gdrive.account.is_some()
            && !expired
            && let Some(picker) = self.gdrive.post_login_picker
        {
            let items = [
                (
                    "sync-gdrive-pick-backups",
                    CopyKind::Backups,
                    "settings.sync.gdrive_pick_backups",
                    picker.backups,
                ),
                (
                    "sync-gdrive-pick-saves",
                    CopyKind::Saves,
                    "settings.sync.gdrive_pick_saves",
                    picker.saves,
                ),
                (
                    "sync-gdrive-pick-screenshots",
                    CopyKind::Screenshots,
                    "settings.sync.gdrive_pick_screenshots",
                    picker.screenshots,
                ),
            ]
            .into_iter()
            .map(|(id, kind, key, checked)| GDriveCopyOption {
                id,
                label: t(key),
                size_badge: self.copy_size_label(kind),
                checked,
                on_toggle: Box::new(cx.listener(move |this, on: &bool, _, cx| {
                    if let Some(p) = &mut this.gdrive.post_login_picker {
                        match kind {
                            CopyKind::Backups => p.backups = *on,
                            CopyKind::Saves => p.saves = *on,
                            CopyKind::Screenshots => p.screenshots = *on,
                        }
                        cx.notify();
                    }
                })),
            })
            .collect();
            col = col.child(gdrive_post_login_picker(
                GDrivePostLoginPickerProps {
                    title: t("settings.sync.gdrive_first_sync_title"),
                    items,
                    quota_note: t("settings.sync.gdrive_quota_note"),
                    apply_label: t("settings.sync.gdrive_apply_and_sync"),
                    skip_label: t("settings.sync.gdrive_not_now"),
                    on_apply: Box::new(
                        cx.listener(|this, _, w, cx| this.apply_post_login_copies(w, cx)),
                    ),
                    on_skip: Box::new(
                        cx.listener(|this, _, _, cx| this.dismiss_post_login_copies(cx)),
                    ),
                },
                cx,
            ));
        }

        let summary = match (
            self.gdrive.has_custom,
            self.gdrive.loaded && !self.gdrive.has_builtin,
        ) {
            (true, _) => Some(t("settings.sync.gdrive_oauth_custom_active")),
            (false, true) => Some(t("settings.sync.gdrive_oauth_needed")),
            _ => None,
        };
        let adv = gdrive_advanced_section(
            GDriveAdvancedProps {
                title: t("settings.sync.gdrive_advanced_title"),
                summary,
                expanded: self.gdrive.is_byok_expanded(),
                folder_label: t("settings.sync.gdrive_folder_label"),
                folder_hint: t("settings.sync.gdrive_folder_hint"),
                folder: &self.gdrive.folder,
                client_id_label: t("settings.sync.gdrive_client_id"),
                client_id: &self.gdrive.client_id,
                client_secret_label: t("settings.sync.gdrive_client_secret"),
                client_secret: &self.gdrive.client_secret,
                oauth_help: (!self.gdrive.oauth_configured())
                    .then(|| t("settings.sync.gdrive_oauth_help")),
                import_json_label: t("settings.sync.gdrive_import_json"),
                save_label: t("settings.common.save"),
                clear_label: t("settings.sync.clear"),
                id_empty: self.gdrive.client_id.read(cx).value().trim().is_empty(),
                saving_oauth: self.gdrive.saving_oauth,
                has_custom: self.gdrive.has_custom,
                on_toggle: Box::new(cx.listener(|this, _, _, cx| {
                    this.gdrive.byok_expanded = Some(!this.gdrive.is_byok_expanded());
                    cx.notify();
                })),
                on_import_json: Box::new(
                    cx.listener(|this, _, w, cx| this.pick_gdrive_oauth_json(w, cx)),
                ),
                on_save: Box::new(cx.listener(|this, _, w, cx| this.save_gdrive_oauth(w, cx))),
                on_clear: Box::new(cx.listener(|this, _, w, cx| this.clear_gdrive_oauth(w, cx))),
            },
            cx,
        );
        col.child(adv).into_any_element()
    }
}

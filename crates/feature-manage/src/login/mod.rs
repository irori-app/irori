//! Store login.
//!
//! The store's sign-in page opens in Irori's sign-in window (`window`), a
//! process of its own that reports what the login returned, so signing in needs
//! nothing copied. When that window can't open, or on request, the page opens
//! in the default browser instead: the dialog shows the store's (English)
//! instructions on what to copy, accepts the pasted code or address, and
//! watches the clipboard, signing in as soon as the user copies something
//! matching the store's capture pattern.
//!
//! A Microsoft account ([`LoginFlow::MicrosoftAccount`]) signs in only in the
//! window, whose CloudExperienceHost mode the page needs. When the store
//! answers with [`LoginApproval`], the window opens again at Microsoft's
//! approval page and its result goes to the store's login once more.

mod capture;
pub(crate) mod steam;
pub(crate) mod window;

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window, div,
};
use irori_core::{LoginFlow, Paths, Runner};
use irori_settings_schema::DynStore;
use irori_ui::backend;
use irori_ui::components::{ModalShellSpec, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use regex::Regex;

use crate::store_profile::Pending;
use capture::{ClipboardWatcher, compile_capture};
use irori_core::cmd_spec::CancellationToken;
use window::WindowOutcome;

use crate::common::{capsule_input, notify_success};

/// How often the clipboard is checked while the dialog is open.
const CLIPBOARD_POLL: Duration = Duration::from_millis(700);

/// How many approval pages one Microsoft sign-in may ask for before the
/// dialog gives up (Microsoft asks for one).
const MAX_APPROVALS: u8 = 3;

/// Where the Microsoft sign-in window keeps the session's cookies between the
/// sign-in and its approval page. Emptied when a sign-in starts and when the
/// dialog closes.
fn microsoft_profile() -> std::path::PathBuf {
    Paths::get().cache.join("microsoft-sign-in")
}

/// The account the dialog signs in to: the store's, except for the other
/// launchers, whose only account is the Xbox one (their launchers keep
/// their own).
fn login_name(runner: &Runner, cx: &App) -> SharedString {
    match runner {
        Runner::Launchers => "Xbox".into(),
        Runner::Extension(_) => crate::accounts::model::store_display_name(runner, cx),
        _ => runner.store_name().to_string().into(),
    }
}

/// Open the login dialog for `runner`. On success the dialog closes, a
/// notification names the account, and the library refreshes. Stores with
/// several accounts sign in a new one when none is free.
pub fn open_login_dialog(runner: Runner, window: &mut Window, cx: &mut App) {
    open_account_login_dialog(runner, None, window, cx);
}

/// Open the login dialog for the account in `slot` (to log in to it again),
/// or for another account when `slot` is `None`.
pub fn open_account_login_dialog(
    runner: Runner,
    slot: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    open_login_dialog_with(runner, slot, false, window, cx);
}

/// Open the Battle.net login dialog explicitly in Login Services (auto-login)
/// mode so the user can capture an `ST` token immediately after opting in,
/// without racing async `SettingsModel` propagation.
pub(crate) fn open_battlenet_services_login_dialog(
    slot: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    open_login_dialog_with(Runner::BattleNet, slot, true, window, cx);
}

fn open_login_dialog_with(
    runner: Runner,
    slot: Option<String>,
    force_battlenet_services: bool,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let adding = slot.is_none()
        && irori_ui::models(cx)
            .accounts
            .read(cx)
            .accounts(&runner)
            .iter()
            .any(|a| a.signed_in);
    let dialog = cx.new(|cx| {
        LoginDialog::new(
            runner.clone(),
            slot,
            adding,
            force_battlenet_services,
            window,
            cx,
        )
    });
    let focus = dialog.read(cx).input.focus_handle(cx);
    focus.focus(window, cx);
    let width = if runner == Runner::Steam { 36. } else { 34. };
    let store_label = login_name(&runner, cx);
    let title = if adding {
        t_args("manage.login.add_title", &[("store", store_label.as_ref())])
    } else {
        t_args("manage.login.title", &[("store", store_label.as_ref())])
    };
    let on_close = dialog.clone();
    open_modal_shell(
        ModalShellSpec {
            on_close: Some(Rc::new(move |_, cx| {
                on_close.update(cx, |d, cx| d.close(cx));
            })),
            ..ModalShellSpec::new(title, width)
        },
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

enum FlowState {
    Loading,
    Ready {
        url: String,
        instructions: String,
        capture: Option<Regex>,
    },
    /// Irori draws the store's own sign-in (Steam).
    InApp(Entity<steam::SteamSignInView>),
    /// A Microsoft account: Microsoft's page at `url` in the sign-in window's
    /// CloudExperienceHost mode. There is no browser fallback.
    Microsoft {
        url: String,
    },
    /// Sign-in cannot start; `title` (when set) heads the message.
    Unavailable {
        title: Option<SharedString>,
        message: SharedString,
    },
}

impl FlowState {
    fn unavailable(message: impl Into<SharedString>) -> Self {
        FlowState::Unavailable {
            title: None,
            message: message.into(),
        }
    }
}

/// The sign-in window's part of the dialog.
enum SignInWindow {
    /// Not used: the browser flow is shown.
    None,
    /// Open; cancelling the token closes it.
    Open {
        cancel: CancellationToken,
        _task: Task<()>,
    },
    /// The user closed it before signing in.
    Closed,
}

/// Content of the login dialog. Owns the sign-in window or the clipboard watch,
/// which end when the dialog closes.
pub(crate) struct LoginDialog {
    runner: Runner,
    /// The account to log in to again; `None` for a new one.
    slot: Option<String>,
    /// Other accounts of the store are signed in: this adds one more.
    adding: bool,
    store: Option<DynStore>,
    flow: FlowState,
    input: Entity<InputState>,
    window: SignInWindow,
    /// Why the browser is used although the user didn't ask for it.
    fallback: Option<SharedString>,
    watcher: ClipboardWatcher,
    submitting: bool,
    error: Option<SharedString>,
    poll: Option<Task<()>>,
    /// Force `--battlenet-services` mode for Battle.net sign-ins launched from
    /// the opt-in toggle or "Authorize auto-login" action, or after a
    /// `LoginApproval` checkpoint response.
    force_battlenet_services: bool,
    /// The approval/checkpoint page Microsoft or Battle.net asked for; the
    /// window shows it instead of the sign-in page until the sign-in finishes
    /// or starts over.
    approval: Option<String>,
    /// Approval pages shown for this sign-in.
    approvals: u8,
    _load: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl LoginDialog {
    fn new(
        runner: Runner,
        slot: Option<String>,
        adding: bool,
        force_battlenet_services: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("manage.login.input_placeholder")));
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit_input(window, cx),
                InputEvent::Change => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            }),
        ];
        let initial = cx.read_from_clipboard().and_then(|c| c.text());
        let store = backend(cx).store(&runner);
        let mut this = Self {
            runner,
            slot: slot.clone(),
            adding,
            store: store.clone(),
            flow: FlowState::Loading,
            input,
            window: SignInWindow::None,
            fallback: None,
            watcher: ClipboardWatcher::new(initial.as_deref()),
            submitting: false,
            error: None,
            poll: None,
            force_battlenet_services,
            approval: None,
            approvals: 0,
            _load: None,
            _subscriptions: subscriptions,
        };
        match store {
            None => {
                let store_label = login_name(&this.runner, cx);
                this.flow = FlowState::unavailable(t_args(
                    "manage.login.not_in_build",
                    &[("store", store_label.as_ref())],
                ));
            }
            Some(store) => {
                // `login_flow` may do blocking work (Amazon generates its sign-in
                // request), so it runs on the backend's blocking pool.
                let handle =
                    backend(cx).spawn_blocking(move || store.account_login_flow(slot.as_deref()));
                this._load = Some(cx.spawn_in(window, async move |this, cx| {
                    let flow = handle.await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        match flow {
                            Ok(flow) => this.set_flow(flow, window, cx),
                            Err(e) => {
                                this.flow = FlowState::Unavailable {
                                    title: Some(t("manage.login.prepare_failed")),
                                    message: format!("{e:#}").into(),
                                }
                            }
                        }
                        cx.notify();
                    });
                }));
            }
        }
        this
    }

    fn set_flow(&mut self, flow: LoginFlow, window: &mut Window, cx: &mut Context<Self>) {
        match flow {
            LoginFlow::None => {
                let store_label = login_name(&self.runner, cx);
                self.flow = FlowState::unavailable(t_args(
                    "manage.login.no_account",
                    &[("store", store_label.as_ref())],
                ));
            }
            LoginFlow::InApp if self.runner == Runner::Steam => {
                let view = cx.new(|cx| steam::SteamSignInView::new(window, cx));
                self._subscriptions.push(cx.subscribe_in(
                    &view,
                    window,
                    |this, _, signed_in: &steam::SteamSignedIn, window, cx| {
                        this.submit(signed_in.0.clone(), None, window, cx)
                    },
                ));
                self.flow = FlowState::InApp(view);
            }
            LoginFlow::InApp => {
                let store_label = login_name(&self.runner, cx);
                self.flow = FlowState::unavailable(t_args(
                    "manage.login.not_in_build",
                    &[("store", store_label.as_ref())],
                ));
            }
            LoginFlow::MicrosoftAccount { url } => {
                if window::helper().is_none() {
                    // The page needs the window's host bridge: a browser
                    // can't sign in to it.
                    tracing::warn!("No sign-in window (irori-sign-in is not installed)");
                    let store_label = login_name(&self.runner, cx);
                    self.flow = FlowState::Unavailable {
                        title: Some(t("manage.login.microsoft.no_window_title")),
                        message: t_args(
                            "manage.login.microsoft.no_window",
                            &[("store", store_label.as_ref())],
                        ),
                    };
                    return;
                }
                self.flow = FlowState::Microsoft { url };
                self.open_window(window, cx);
            }
            LoginFlow::Browser {
                url,
                capture,
                instructions,
            } => {
                if url.is_empty() {
                    // The store explains why sign-in is unavailable in its instructions.
                    self.flow = FlowState::unavailable(instructions);
                    return;
                }
                let (url, capture, instructions) = if self.runner == Runner::BattleNet {
                    window::resolve_battlenet_flow(
                        self.force_battlenet_services,
                        url,
                        capture,
                        instructions,
                    )
                } else {
                    (url, capture, instructions)
                };
                let capture = compile_capture(&capture);
                if let Some(ext_id) = extension_manifest_id(&self.runner) {
                    let valid_url = backend(cx)
                        .ext_host
                        .validate_extension_sign_in_url(ext_id, &url);
                    if capture.is_none() || valid_url.is_err() {
                        if let Err(err) = valid_url {
                            tracing::warn!(
                                ext_id = %ext_id,
                                "rejected unsafe extension sign-in URL: {err:#}"
                            );
                        }
                        let store_label = login_name(&self.runner, cx);
                        self.flow = FlowState::unavailable(t_args(
                            "manage.login.not_in_build",
                            &[("store", store_label.as_ref())],
                        ));
                        return;
                    }
                }
                // The sign-in window can only finish by itself with a pattern to
                // recognise the result by.
                let use_window = capture.is_some();
                self.flow = FlowState::Ready {
                    url,
                    instructions,
                    capture,
                };
                if use_window {
                    self.open_window(window, cx);
                } else {
                    self.use_browser(window, cx);
                }
            }
        }
    }

    /// Guidance shown inside the sign-in window and login dialog for stores
    /// that require an extra click after authenticating (such as itch.io's API
    /// keys page or PlayStation's sign-in-then-cookie flow).
    pub(super) fn window_hint(&self) -> Option<SharedString> {
        match self.runner {
            Runner::Itch => Some(t("manage.login.window.itch_hint")),
            Runner::Psn => Some(t("manage.login.window.psn_hint")),
            _ => None,
        }
    }

    /// Open the sign-in window; its result signs in and closing it offers the
    /// choice again. A failure falls back to the browser, except for a
    /// Microsoft account, which can only sign in in the window.
    fn open_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cancel = CancellationToken::new();
        let store_label = login_name(&self.runner, cx);
        let title = t_args("manage.login.title", &[("store", store_label.as_ref())]).to_string();
        let hint = self.window_hint().map(|s| s.to_string());
        let mut pending = None;
        let task = match &self.flow {
            FlowState::Ready {
                url,
                capture: Some(re),
                ..
            } => {
                let (start_url, capture_url, after_sign_in) = match self.runner {
                    Runner::Psn => (
                        "https://www.playstation.com/".to_string(),
                        None,
                        Some((url.clone(), t("manage.login.window.psn_finish").to_string())),
                    ),
                    Runner::Itch => (
                        url.clone(),
                        Some(url.clone()),
                        Some((
                            url.clone(),
                            t("manage.login.window.itch_api_keys").to_string(),
                        )),
                    ),
                    _ => (url.clone(), None, None),
                };
                let pattern = re.as_str().to_string();
                let Some(helper) = window::helper() else {
                    tracing::warn!(
                        "No sign-in window (irori-sign-in is not installed), using the browser"
                    );
                    self.fallback = Some(t("manage.login.window.missing"));
                    self.use_browser(window, cx);
                    return;
                };
                if let Some(ext_id) = extension_manifest_id(&self.runner) {
                    let (allow_hosts, ext_capture_url) = match backend(cx)
                        .ext_host
                        .validate_extension_sign_in_url(ext_id, url)
                    {
                        Ok(validated) => validated,
                        Err(err) => {
                            tracing::warn!(ext_id = %ext_id, "blocked extension sign-in window: {err:#}");
                            self.error = Some(format!("{err:#}").into());
                            cx.notify();
                            return;
                        }
                    };
                    irori_ui::run(
                        cx,
                        window::sign_in_extension(
                            helper,
                            backend(cx).clone(),
                            window::SignInRequest {
                                url: start_url,
                                capture: pattern,
                                capture_url: Some(ext_capture_url.clone()),
                                title,
                                hint,
                                after_sign_in: None,
                            },
                            allow_hosts,
                            ext_capture_url,
                            cancel.clone(),
                        ),
                    )
                } else if self.runner == Runner::GameJolt {
                    irori_ui::run(
                        cx,
                        window::sign_in_gamejolt(helper, url.clone(), title, cancel.clone()),
                    )
                } else if self.runner == Runner::BattleNet {
                    let services = self.use_battlenet_services(cx);
                    let target_url = if services {
                        window::battlenet_services_url(self.approval.as_deref(), url)
                            .map(str::to_string)
                    } else {
                        Some(url.clone())
                    };
                    irori_ui::run(
                        cx,
                        window::sign_in_battlenet(
                            helper,
                            services,
                            target_url,
                            title,
                            cancel.clone(),
                        ),
                    )
                } else {
                    pending = Pending::begin(backend(cx), &self.runner);
                    irori_ui::run(
                        cx,
                        window::sign_in(
                            helper,
                            window::SignInRequest {
                                url: start_url,
                                capture: pattern,
                                capture_url,
                                title,
                                hint,
                                after_sign_in,
                            },
                            pending.clone(),
                            cancel.clone(),
                        ),
                    )
                }
            }
            FlowState::Microsoft { url } => {
                let Some(helper) = window::helper() else {
                    return;
                };
                // A new sign-in starts from an empty session; the approval page
                // continues the sign-in's.
                let fresh = self.approval.is_none();
                let url = self.approval.clone().unwrap_or_else(|| url.clone());
                let profile = microsoft_profile();
                let cancel = cancel.clone();
                irori_ui::run(cx, async move {
                    if fresh {
                        remove_profile(&profile).await;
                    }
                    window::sign_in_microsoft(helper, url, title, profile, cancel).await
                })
            }
            _ => return,
        };
        self.close_window();
        self.fallback = None;
        self.error = None;
        let task = cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !matches!(this.window, SignInWindow::Open { .. }) {
                    return;
                }
                match outcome {
                    Ok(WindowOutcome::SignedIn(text)) => {
                        this.window = SignInWindow::Closed;
                        this.submit(text, pending, window, cx);
                    }
                    Ok(WindowOutcome::Closed) => this.window = SignInWindow::Closed,
                    Err(e) if matches!(this.flow, FlowState::Microsoft { .. }) => {
                        tracing::warn!("Sign-in window failed: {e:#}");
                        this.window = SignInWindow::Closed;
                        this.error = Some(format!("{e:#}").into());
                    }
                    Err(e) => {
                        tracing::warn!("Sign-in window unavailable, using the browser: {e:#}");
                        this.fallback = Some(t("manage.login.window.failed"));
                        this.use_browser(window, cx);
                    }
                }
                cx.notify();
            });
        });
        self.window = SignInWindow::Open {
            cancel,
            _task: task,
        };
        cx.notify();
    }

    /// Close the sign-in window if it is open.
    fn close_window(&mut self) {
        if let SignInWindow::Open { cancel, .. } =
            std::mem::replace(&mut self.window, SignInWindow::None)
        {
            cancel.cancel();
        }
    }

    /// Show the browser flow: open the page in the browser and watch the clipboard.
    fn use_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_window();
        let FlowState::Ready { url, capture, .. } = &self.flow else {
            return;
        };
        let target = window::browser_target_url(self.approval.as_deref(), url).to_string();
        if let Some(ext_id) = extension_manifest_id(&self.runner)
            && let Err(err) = backend(cx)
                .ext_host
                .validate_extension_sign_in_url(ext_id, &target)
        {
            tracing::warn!(ext_id = %ext_id, "blocked extension browser sign-in URL: {err:#}");
            self.error = Some(format!("{err:#}").into());
            cx.notify();
            return;
        }
        cx.open_url(&target);
        if capture.is_some() {
            self.start_watching(window, cx);
        }
        cx.notify();
    }

    /// The dialog closed: close the sign-in window, stop watching the
    /// clipboard and drop a Microsoft sign-in's session.
    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        self.close_window();
        if let FlowState::InApp(view) = &self.flow {
            view.update(cx, |v, _| v.close_window());
        }
        self.stop_watching();
        if matches!(self.flow, FlowState::Microsoft { .. }) {
            let profile = microsoft_profile();
            std::thread::spawn(move || {
                if let Err(e) = irori_core_io::fs_guard::remove_dir_all(&profile)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!("Could not remove {}: {e}", profile.display());
                }
            });
        }
    }

    fn start_watching(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.poll = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(CLIPBOARD_POLL).await;
                let alive = this.update_in(cx, |this, window, cx| this.poll_clipboard(window, cx));
                if alive.is_err() {
                    break;
                }
            }
        }));
    }

    /// Stop the clipboard watch (the dialog closed).
    pub(crate) fn stop_watching(&mut self) {
        self.poll = None;
    }

    fn poll_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let FlowState::Ready {
            capture: Some(re), ..
        } = &self.flow
        else {
            return;
        };
        let text = cx.read_from_clipboard().and_then(|c| c.text());
        if let Some(secret) = self.watcher.observe(re, text.as_deref()) {
            self.submit(secret, None, window, cx);
        }
    }

    fn submit_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() || self.submitting {
            return;
        }
        self.submit(text, None, window, cx);
    }

    fn submit(
        &mut self,
        text: String,
        pending: Option<std::sync::Arc<Pending>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.store.clone() else {
            return;
        };
        self.submitting = true;
        self.error = None;
        cx.notify();
        let runner = self.runner.clone();
        let slot = self.slot.clone();
        let b = irori_ui::backend(cx);
        let task_runner = runner.clone();
        let task = irori_ui::run(cx, async move {
            let user = store.account_login(slot.as_deref(), &text).await?;
            if let Some(profile) = pending {
                profile.bind(user.account_id.clone()).await;
            }
            if let Err(e) = b.sync_store_playtime_for(&task_runner).await {
                tracing::warn!(
                    "syncing {} playtime after sign-in: {e:#}",
                    task_runner.store_name()
                );
            }
            Ok(user)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.submitting = false;
                match result {
                    Ok(user) => {
                        this.close(cx);
                        window.close_dialog(cx);
                        irori_ui::backend(cx).forget_expired_login(&runner);
                        let name = user.display_name.trim();
                        let store = login_name(&runner, cx);
                        let message = if name.is_empty() {
                            t_args("manage.login.signed_in", &[("store", store.as_ref())])
                        } else {
                            t_args(
                                "manage.login.signed_in_as",
                                &[("store", store.as_ref()), ("name", name)],
                            )
                        };
                        notify_success(message, window, cx);
                        irori_ui::models::refresh_library(false, cx);
                    }
                    Err(e) => {
                        if this.ask_for_approval(&e, window, cx) {
                            cx.notify();
                            return;
                        }
                        // The next window starts the sign-in over.
                        this.approval = None;
                        this.approvals = 0;
                        this.error = Some(format!("{e:#}").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Manifest id passed to `ext_host.validate_extension_sign_in_url`: strips the
/// `"ext."` runner prefix via [`Runner::extension_id`], falling back to the raw
/// inner string so malformed `Runner::Extension` values still hit validation.
fn extension_manifest_id(runner: &Runner) -> Option<&str> {
    match runner {
        Runner::Extension(raw) => Some(runner.extension_id().unwrap_or(raw.as_ref())),
        _ => None,
    }
}

mod approval;
use approval::remove_profile;
mod render;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_manifest_id_strips_ext_prefix_without_bypassing() {
        assert_eq!(
            extension_manifest_id(&Runner::Extension("ext.humble".into())),
            Some("humble")
        );
        assert_eq!(
            extension_manifest_id(&Runner::Extension("humble".into())),
            Some("humble")
        );
        assert_eq!(extension_manifest_id(&Runner::Steam), None);
    }
}

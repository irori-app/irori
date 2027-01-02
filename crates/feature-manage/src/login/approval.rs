//! Approval-checkpoint, link fallback, and session-cleanup helpers for [`LoginDialog`].

use gpui_kit::{App, ClipboardItem, Context, Window};
use irori_core::{LoginApproval, Runner};
use irori_ui::i18n::t;

use super::{
    FlowState, LoginDialog, LoginDialogOptions, MAX_APPROVALS, OnSignedIn, compile_capture,
    login_name, open_login_dialog_with, window,
};

/// Open the Battle.net login dialog explicitly in Login Services (auto-login)
/// mode so the user can capture an `ST` token immediately after opting in,
/// without racing async `SettingsModel` propagation.
pub(crate) fn open_battlenet_services_login_dialog(
    slot: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    open_login_dialog_with(
        Runner::BattleNet,
        slot,
        LoginDialogOptions {
            force_battlenet_services: true,
            ..Default::default()
        },
        window,
        cx,
    );
}

/// Open the Battle.net login dialog in Login Services mode (optionally starting
/// directly on a `LoginApproval` checkpoint URL) and run `on_signed_in` once
/// authorization succeeds (used for 1-click Play retry).
pub fn open_battlenet_services_login_dialog_then(
    slot: Option<String>,
    approval_url: Option<String>,
    on_signed_in: Option<OnSignedIn>,
    window: &mut Window,
    cx: &mut App,
) {
    open_login_dialog_with(
        Runner::BattleNet,
        slot,
        LoginDialogOptions {
            force_battlenet_services: true,
            approval_url,
            on_signed_in,
        },
        window,
        cx,
    );
}

impl LoginDialog {
    pub(super) fn use_battlenet_services(&self, cx: &App) -> bool {
        self.runner == Runner::BattleNet
            && (self.force_battlenet_services
                || self.battlenet_enable_autologin
                || irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .battlenet_services)
    }

    pub(super) fn show_battlenet_autologin_opt_in(&self, cx: &App) -> bool {
        self.runner == Runner::BattleNet
            && self.approval.is_none()
            && matches!(self.flow, FlowState::Ready { .. })
            && !irori_ui::models(cx)
                .settings
                .read(cx)
                .app
                .battlenet_services
            && (!self.force_battlenet_services || self.battlenet_enable_autologin)
    }

    pub(super) fn set_battlenet_enable_autologin(
        &mut self,
        enable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.battlenet_enable_autologin == enable || self.submitting {
            return;
        }
        self.battlenet_enable_autologin = enable;
        self.force_battlenet_services = enable;
        if let Some((base_url, base_cap, base_inst)) = self.base_battlenet_flow.clone() {
            let (next_url, next_cap, next_inst) =
                window::resolve_battlenet_flow(enable, base_url, base_cap, base_inst);
            self.flow = FlowState::Ready {
                url: next_url,
                instructions: next_inst,
                capture: compile_capture(&next_cap),
            };
        }
        if matches!(self.window, super::SignInWindow::Open { .. }) {
            self.open_window(window, cx);
        } else {
            cx.notify();
        }
    }

    /// Microsoft or Battle.net asked to approve the sign-in (or complete a
    /// security checkpoint): show its page in the window. False when `error` is
    /// something else or approvals keep coming.
    pub(super) fn ask_for_approval(
        &mut self,
        error: &anyhow::Error,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(approval) = LoginApproval::of(error) else {
            return false;
        };
        let supports_approval =
            matches!(self.flow, FlowState::Microsoft { .. }) || self.runner == Runner::BattleNet;
        if !supports_approval {
            return false;
        }
        if self.approvals >= MAX_APPROVALS {
            tracing::warn!(
                "{} asked for approval {MAX_APPROVALS} times; giving up",
                login_name(&self.runner, cx)
            );
            self.approval = None;
            self.approvals = 0;
            self.error = Some(if self.runner == Runner::BattleNet {
                t("manage.login.battlenet.approval_loop")
            } else {
                t("manage.login.microsoft.approval_loop")
            });
            return true;
        }
        if self.runner == Runner::BattleNet {
            self.force_battlenet_services = true;
            if let FlowState::Ready {
                url,
                instructions,
                capture,
            } = &mut self.flow
            {
                let (next_url, next_cap, next_inst) = window::resolve_battlenet_flow(
                    true,
                    url.clone(),
                    capture
                        .as_ref()
                        .map(|r| r.as_str().to_string())
                        .unwrap_or_default(),
                    instructions.clone(),
                );
                *url = next_url;
                *instructions = next_inst;
                *capture = compile_capture(&next_cap);
            }
        }
        self.approvals += 1;
        self.approval = Some(approval.url.clone());
        self.open_window(window, cx);
        true
    }

    pub(super) fn copy_link(&mut self, cx: &mut Context<Self>) {
        if let FlowState::Ready { url, .. } = &self.flow {
            let target = window::browser_target_url(self.approval.as_deref(), url).to_string();
            self.watcher.ignore(&target);
            cx.write_to_clipboard(ClipboardItem::new_string(target));
        }
    }

    pub(super) fn reopen(&mut self, cx: &mut Context<Self>) {
        if let FlowState::Ready { url, .. } = &self.flow {
            let target = window::browser_target_url(self.approval.as_deref(), url).to_string();
            cx.open_url(&target);
        }
    }
}

/// Empty the Microsoft sign-in's session folder.
pub(super) async fn remove_profile(profile: &std::path::Path) {
    if let Err(e) = irori_core_io::fs_guard::remove_dir_all_async(profile).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("Could not remove {}: {e}", profile.display());
    }
}

/// Manifest id passed to `ext_host.validate_extension_sign_in_url`: strips the
/// `"ext."` runner prefix via [`Runner::extension_id`], falling back to the raw
/// inner string so malformed `Runner::Extension` values still hit validation.
pub(super) fn extension_manifest_id(runner: &Runner) -> Option<&str> {
    match runner {
        Runner::Extension(raw) => Some(runner.extension_id().unwrap_or(raw.as_ref())),
        _ => None,
    }
}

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

//! Approval-checkpoint, link fallback, and session-cleanup helpers for [`LoginDialog`].

use gpui_kit::{App, ClipboardItem, Context, Window};
use irori_core::{LoginApproval, Runner};
use irori_ui::i18n::t;

use super::{FlowState, LoginDialog, MAX_APPROVALS, compile_capture, login_name, window};

impl LoginDialog {
    pub(super) fn use_battlenet_services(&self, cx: &App) -> bool {
        self.runner == Runner::BattleNet
            && (self.force_battlenet_services
                || irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .battlenet_services)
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
        self.start_window_sign_in(window, cx);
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

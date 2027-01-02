//! Battle.net 1-click launch recovery (auto-login consent, security checkpoints,
//! and expired tokens) plus Lutris/Bottles/Faugus Battle.net prefix adoption.

use std::path::Path;

use gpui_kit::{App, Window};
use irori_core::GameId;
use irori_services::{Backend, LaunchParams};

/// Resolve Battle.net-specific launch errors with 1-click recovery modals and
/// automatic relaunch once authorization finishes.
#[cfg(feature = "store-battlenet")]
pub(crate) fn resolve_launch_error(
    id: &GameId,
    params: LaunchParams,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    use std::rc::Rc;

    use gpui_kit::assets::IconName;
    use irori_core::Runner;
    use irori_ui::components::{ConfirmModalSpec, open_confirm_modal};
    use irori_ui::i18n::{t, t_args};

    if id.runner != Runner::BattleNet {
        return false;
    }
    let retry_id = id.clone();
    let retry_params = params;
    let make_retry = move || -> irori_manage::OnSignedIn {
        let id = retry_id.clone();
        let params = retry_params.clone();
        Rc::new(move |window, cx| {
            irori_game::ops::play_with(&id, params.clone(), window, cx).detach();
        })
    };
    let slot = preferred_slot(cx);

    if let Some(req) = irori_battlenet::AutoLoginRequired::from_error(error) {
        let body = if req.services_enabled {
            t("shell.battlenet.autologin.reauth_body")
        } else {
            t("shell.battlenet.autologin.body")
        };
        let spec = ConfirmModalSpec::new(
            "battlenet-autologin-consent",
            IconName::KeyRound,
            t_args("shell.battlenet.autologin.title", &[("title", &req.title)]),
            body,
            t("shell.battlenet.autologin.cancel"),
            t("shell.battlenet.autologin.confirm"),
        );
        let retry = make_retry();
        open_confirm_modal(
            spec,
            Rc::new(move |window, cx| {
                irori_ui::backend(cx)
                    .settings
                    .update_app(|s| s.battlenet_services = true);
                irori_manage::open_battlenet_services_login_dialog_then(
                    slot.clone(),
                    None,
                    Some(retry.clone()),
                    window,
                    cx,
                );
            }),
            window,
            cx,
        );
        return true;
    }

    if let Some(approval) = irori_core::LoginApproval::of(error) {
        irori_manage::open_battlenet_services_login_dialog_then(
            slot,
            Some(approval.url.clone()),
            Some(make_retry()),
            window,
            cx,
        );
        return true;
    }

    if irori_core::SessionExpired::of(error).is_some() {
        irori_manage::open_battlenet_services_login_dialog_then(
            slot,
            None,
            Some(make_retry()),
            window,
            cx,
        );
        return true;
    }
    false
}

#[cfg(not(feature = "store-battlenet"))]
pub(crate) fn resolve_launch_error(
    _id: &GameId,
    _params: LaunchParams,
    _error: &anyhow::Error,
    _window: &mut Window,
    _cx: &mut App,
) -> bool {
    false
}

#[cfg(feature = "store-battlenet")]
fn preferred_slot(cx: &App) -> Option<String> {
    let accounts = irori_ui::models(cx)
        .accounts
        .read(cx)
        .accounts(&irori_core::Runner::BattleNet);
    let default_id = irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .store_default_accounts
        .get(irori_core::Runner::BattleNet.id())
        .map(String::as_str);
    default_id
        .and_then(|id| {
            accounts
                .iter()
                .find(|a| a.signed_in && a.account_id == id)
                .map(|a| a.slot.clone())
        })
        .or_else(|| {
            accounts
                .iter()
                .find(|a| a.signed_in)
                .map(|a| a.slot.clone())
        })
}

/// When Lutris, Bottles, or Faugus points to a `Battle.net.exe` launcher inside
/// a prefix with a Battle.net Agent database and native Battle.net is enabled,
/// adopt its installed games directly into native Battle.net instead of adding
/// a duplicate sideload shortcut.
#[cfg(feature = "store-battlenet")]
pub(crate) async fn try_adopt_lutris_prefix(
    backend: &Backend,
    kind: &irori_extras::lutris_import::ImportKind,
) -> Option<usize> {
    let irori_extras::lutris_import::ImportKind::Windows { exe, prefix, .. } = kind else {
        return None;
    };
    if !backend.settings.app().battlenet {
        return None;
    }
    let prefix = prefix.as_deref()?;
    if !is_battlenet_client_exe(exe) {
        return None;
    }
    let bnet = crate::stores::BATTLENET.get()?;
    match bnet.main().adopt_prefix(prefix).await {
        Ok(count) if count > 0 => Some(count),
        Ok(_) => None,
        Err(e) => {
            tracing::warn!(
                "adopting Battle.net prefix {} during launcher import: {e:#}",
                prefix.display()
            );
            None
        }
    }
}

#[cfg(not(feature = "store-battlenet"))]
pub(crate) async fn try_adopt_lutris_prefix(
    _backend: &Backend,
    _kind: &irori_extras::lutris_import::ImportKind,
) -> Option<usize> {
    None
}

#[cfg(feature = "store-battlenet")]
fn is_battlenet_client_exe(exe: &Path) -> bool {
    exe.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("Battle.net.exe")
                || name.eq_ignore_ascii_case("Battle.net Launcher.exe")
        })
}

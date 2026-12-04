//! Persistent, deduplicated top-right crash notification toast with 1-click
//! dependency installation or recovery, replacing the intrusive full-sheet
//! pop-up on `GameExited { crashed: true }`.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, SharedString, Window};
use irori_core::GameId;
use irori_services::troubleshoot::{Detail, Diagnosis, Fix, LaunchHint};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

/// Marker type for deduplicating crash toasts per game via `Notification::id_with`.
struct CrashToastId;

fn toast_summary(diag: &Diagnosis, exit_code: Option<i32>) -> SharedString {
    if let Some(first) = diag.findings.first() {
        match (&first.hint, first.detail.as_ref()) {
            (LaunchHint::MissingLibrary, Some(Detail::Libraries { dlls, .. }))
            | (LaunchHint::MissingLibrary, Some(Detail::ProgramLibraries { dlls }))
                if !dlls.is_empty() =>
            {
                return t_args(
                    "shell.crash_toast.missing_deps",
                    &[("deps", &dlls.join(", "))],
                );
            }
            (LaunchHint::DotNet, _) => return t("shell.crash_toast.dotnet"),
            (LaunchHint::WineserverMismatch, _) => return t("shell.crash_toast.wineserver"),
            (LaunchHint::Direct3D12 | LaunchHint::Wined3d, _) => {
                return t("shell.crash_toast.graphics");
            }
            (LaunchHint::AntiCheat, _) => return t("shell.crash_toast.anticheat"),
            _ => {}
        }
    }
    match exit_code {
        Some(code) => t_args(
            "shell.crash_toast.unknown_code",
            &[("code", &code.to_string())],
        ),
        None => t("shell.crash_toast.unknown"),
    }
}

fn toast_action_label(fix: &Fix) -> SharedString {
    match fix {
        Fix::Winetricks(verbs) => t_args(
            "shell.crash_toast.action_install_retry",
            &[("verbs", &verbs.join(", "))],
        ),
        Fix::ApplyGamingProfile => t("shell.crash_toast.action_gaming_profile"),
        Fix::EnableDxvk => t("shell.crash_toast.action_dxvk"),
        Fix::EnableVkd3d => t("shell.crash_toast.action_vkd3d"),
        Fix::UseFsync => t("shell.crash_toast.action_fsync"),
        Fix::StopWineserver => t("shell.crash_toast.action_wineserver"),
        Fix::AntiCheatRuntimes => t("shell.crash_toast.action_anticheat"),
        Fix::SteamRuntime => t("shell.crash_toast.action_steam_runtime"),
        Fix::ClearTargetExe => t("shell.crash_toast.action_clear_target"),
        Fix::OpenRedistUrl { label, .. } => {
            t_args("shell.crash_toast.action_redist", &[("name", label)])
        }
        _ => t("shell.crash_toast.action_troubleshoot"),
    }
}

/// Diagnose a crashed session off the UI thread, remember the diagnosis for the
/// game page's fallback pill, and push a persistent top-right toast.
pub(crate) fn notify_crash(id: GameId, exit_code: Option<i32>, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let title = b
        .game(&id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let diag_id = id.clone();
    let task = irori_ui::run(cx, async move {
        b.troubleshoot_launch(&diag_id, exit_code).await
    });
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let diag = task.await.unwrap_or_default();
        let _ = handle.update(cx, |_, window, cx| {
            let b = backend(cx);
            b.record_crash_diagnosis(&id, diag.clone());
            push_toast(id, title, exit_code, diag, window, cx);
        });
    })
    .detach();
}

fn push_toast(
    id: GameId,
    title: String,
    exit_code: Option<i32>,
    diag: Diagnosis,
    window: &mut Window,
    cx: &mut App,
) {
    let heading = t_args("shell.crash_toast.title", &[("title", &title)]);
    let body = toast_summary(&diag, exit_code);
    let primary_fix = diag.primary_auto_fix().cloned();
    let action_label = primary_fix
        .as_ref()
        .map(toast_action_label)
        .unwrap_or_else(|| t("shell.crash_toast.action_troubleshoot"));
    let log_id = id.clone();
    let act_id = id.clone();
    let key = SharedString::from(id.key());

    let note = Notification::error(body)
        .title(heading)
        .id1::<CrashToastId>(key)
        .autohide(false)
        .on_click(move |_, window, cx| {
            irori_game::open_log_sheet(log_id.clone(), window, cx);
        })
        .action(move |_, _, _| {
            let act_id = act_id.clone();
            let fix = primary_fix.clone();
            Button::new("crash-toast-action")
                .primary()
                .xsmall()
                .label(action_label.clone())
                .on_click(move |_, window, cx| {
                    let handle = window.window_handle();
                    let act_id = act_id.clone();
                    let fix = fix.clone();
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            run_toast_action(act_id, fix, window, cx);
                        });
                    });
                })
        });

    window.push_notification(note, cx);
}

fn run_toast_action(id: GameId, fix: Option<Fix>, window: &mut Window, cx: &mut App) {
    let Some(fix) = fix else {
        irori_game::open_troubleshooter(id, window, cx);
        return;
    };
    let b = backend(cx);
    b.mark_fix_tried(&id, &fix);
    match fix {
        Fix::ClearTargetExe => {
            b.settings.set_game_value(&id, "targetExe", None);
            b.clear_crash_diagnosis(&id);
            irori_ui::hooks::play_game(id, window, cx);
        }
        Fix::AntiCheatRuntimes => {
            for key in ["eacRuntime", "battlEyeRuntime"] {
                b.settings
                    .set_game_value(&id, key, Some(serde_json::Value::Bool(true)));
            }
            b.clear_crash_diagnosis(&id);
            irori_ui::hooks::play_game(id, window, cx);
        }
        Fix::SteamRuntime => {
            b.settings.set_game_value(
                &id,
                "steamRuntime",
                Some(serde_json::Value::String("umu-scout".into())),
            );
            b.clear_crash_diagnosis(&id);
            irori_ui::hooks::play_game(id, window, cx);
        }
        Fix::EnableDxvk | Fix::EnableVkd3d | Fix::UseFsync => {
            let pairs: &[(&str, bool)] = match fix {
                Fix::EnableDxvk => &[("autoInstallDxvk", true)],
                Fix::EnableVkd3d => &[("autoInstallVkd3d", true)],
                _ => &[("enableEsync", false), ("enableFsync", true)],
            };
            for (k, v) in pairs {
                b.settings
                    .set_game_value(&id, k, Some(serde_json::Value::Bool(*v)));
            }
            b.clear_crash_diagnosis(&id);
            irori_ui::hooks::play_game(id, window, cx);
        }
        Fix::OpenRedistUrl { url, .. } => {
            if let Some(valid) = irori_ui::web_url(url) {
                cx.open_url(&valid);
            }
        }
        Fix::StopWineserver => {
            let gid = id.clone();
            let task = irori_ui::run(cx, async move { b.stop_prefix_wineserver(&gid).await });
            let handle = window.window_handle();
            cx.spawn(async move |cx| {
                let res = task.await;
                let _ = handle.update(cx, |_, window, cx| match res {
                    Ok(()) => {
                        backend(cx).clear_crash_diagnosis(&id);
                        irori_ui::hooks::play_game(id, window, cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("shell.crash_toast.fix_failed")),
                        cx,
                    ),
                });
            })
            .detach();
        }
        Fix::ApplyGamingProfile => {
            let gid = id.clone();
            let task = irori_ui::run(cx, async move {
                let report = b
                    .apply_prefix_profile(
                        &gid,
                        irori_core::prefix_profiles::PROFILE_GAMING_ID,
                        irori_core::process::CancellationToken::new(),
                    )
                    .await?;
                if report.has_failures() && report.installed_count() == 0 {
                    anyhow::bail!(
                        "Failed to install Gaming profile components: {}",
                        report.failed_verbs().join(", ")
                    );
                }
                Ok(())
            });
            let handle = window.window_handle();
            cx.spawn(async move |cx| {
                let res = task.await;
                let _ = handle.update(cx, |_, window, cx| match res {
                    Ok(()) => {
                        backend(cx).clear_crash_diagnosis(&id);
                        irori_ui::hooks::play_game(id, window, cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("shell.crash_toast.fix_failed")),
                        cx,
                    ),
                });
            })
            .detach();
        }
        Fix::Winetricks(verbs) => {
            let verb_list: Vec<String> = verbs.iter().map(|v| (*v).to_string()).collect();
            let gid = id.clone();
            let task = irori_ui::run(
                cx,
                async move { b.install_prefix_verbs(&gid, verb_list).await },
            );
            let handle = window.window_handle();
            cx.spawn(async move |cx| {
                let res = task.await;
                let _ = handle.update(cx, |_, window, cx| match res {
                    Ok(()) => {
                        backend(cx).clear_crash_diagnosis(&id);
                        irori_ui::hooks::play_game(id, window, cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("shell.crash_toast.fix_failed")),
                        cx,
                    ),
                });
            })
            .detach();
        }
        _ => irori_game::open_troubleshooter(id, window, cx),
    }
}

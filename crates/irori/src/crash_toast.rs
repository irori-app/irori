//! Persistent, deduplicated top-right crash notification toast with 1-click
//! dependency installation or recovery, delegating diagnosis formatting and
//! execution to [`irori_ui::fix`].

use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, SharedString, Window};
use irori_core::GameId;
use irori_services::troubleshoot::Diagnosis;
use irori_ui::backend;
use irori_ui::fix::{CardAction, card_action, card_action_label, diagnosis_headline, run_fix};
use irori_ui::i18n::{t, t_args};

/// Marker type for deduplicating crash toasts per game via `Notification::id_with`.
struct CrashToastId;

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
    let body = if !diag.findings.is_empty() {
        diagnosis_headline(&diag)
    } else if let Some(code) = exit_code {
        t_args("ui.diagnostics.exit_code", &[("code", &code.to_string())])
    } else {
        t("shell.crash_toast.unknown")
    };
    let action = card_action(&diag, None, &[]);
    let action_label =
        card_action_label(&action).unwrap_or_else(|| t("shell.crash_toast.action_troubleshoot"));
    let log_id = id.clone();
    let act_id = id.clone();
    let key = SharedString::from(id.key());

    let note = Notification::error(body)
        .title(heading)
        .id1::<CrashToastId>(key)
        .autohide(false)
        .on_click(move |_, window, cx| {
            irori_game::open_diagnostics(log_id.clone(), window, cx);
        })
        .action(move |_, _, _| {
            let act_id = act_id.clone();
            let action = action.clone();
            Button::new("crash-toast-action")
                .primary()
                .xsmall()
                .label(action_label.clone())
                .on_click(move |_, window, cx| {
                    let handle = window.window_handle();
                    let act_id = act_id.clone();
                    let action = action.clone();
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            run_toast_action(act_id, action, window, cx);
                        });
                    });
                })
        });

    window.push_notification(note, cx);
}

fn run_toast_action(id: GameId, action: CardAction, window: &mut Window, cx: &mut App) {
    if action.is_none() {
        irori_game::open_diagnostics(id, window, cx);
        return;
    }
    let task = run_fix(id, action, window, cx);
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            let _ = handle.update(cx, |_, window, cx| {
                window.push_notification(
                    Notification::error(format!("{e:#}")).title(t("shell.crash_toast.fix_failed")),
                    cx,
                );
            });
        }
    })
    .detach();
}

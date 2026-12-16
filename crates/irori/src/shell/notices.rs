//! Startup and backend notice helpers for [`super::AppShell`].

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, InteractiveElement as _, Window};
use irori_core::NoticeLevel;
use irori_ui::i18n::t;
use irori_ui::nav::{self, Route};
use irori_ui::toast::Toast;

use super::keyring_notice::{apply_logins_locked_action, is_logins_locked};

/// Names the notice of a countdown to sleeping or powering off, so it can be
/// taken away when the countdown ends.
pub(super) struct PowerCountdownNote;
struct LastCrashNote;

pub(super) type OpenCrashSheet = std::rc::Rc<dyn Fn(std::path::PathBuf, &mut Window, &mut App)>;

/// Build the startup crash-report toast. `Notification::on_click` already
/// dismisses the toast inside its entity update, so callers must not invoke
/// `window.remove_notification` there (re-entrant read of `Notification`), and
/// the action button must stop propagation so the sheet opens once.
pub(super) fn last_crash_notification(
    path: std::path::PathBuf,
    open_sheet: OpenCrashSheet,
    cx: &App,
) -> Notification {
    let click_path = path.clone();
    let click_open = open_sheet.clone();
    let action_path = path;
    Toast::warning(t("shell.notice.crashed_last_time_message"))
        .title(t("shell.notice.crashed_last_time"))
        .id::<LastCrashNote>()
        .autohide(false)
        .on_click(move |_, window, cx| {
            click_open(click_path.clone(), window, cx);
        })
        .action(move |_, _, cx| {
            let action_path = action_path.clone();
            let action_open = open_sheet.clone();
            Button::new("crash-review-report")
                .small()
                .primary()
                .label(t("shell.notice.crashed_review_action"))
                .debug_selector(|| "crash-review-report".into())
                .on_click(cx.listener(move |note, _, window, cx| {
                    cx.stop_propagation();
                    action_open(action_path.clone(), window, cx);
                    note.dismiss(window, cx);
                }))
        })
        .build(cx)
}

/// Convert a backend [`irori_core::Notice`] into a styled in-app toast with
/// contextual navigation and quick-action capsule buttons.
pub(super) fn build_notice_toast(n: &irori_core::Notice, cx: &App) -> Notification {
    let (title, message) = irori_ui::system_notify::notice_text(n);
    let mut note = match n.level {
        NoticeLevel::Info => Toast::info(title.clone()),
        NoticeLevel::Success => Toast::success(title.clone()),
        NoticeLevel::Warning => Toast::warning(title.clone()),
        NoticeLevel::Error => Toast::error(title.clone()),
    };
    if let Some(msg) = message {
        note = note.title(title).message(msg);
    }
    if let Some(route) = irori_ui::system_notify::notice_route(n) {
        let is_alert = irori_ui::system_notify::is_deals_price_alert(n);
        note = note.on_click(move |_, _, cx| {
            if is_alert {
                irori_ui::deals_steam_hooks::open_deals_wishlist(cx);
            }
            nav::navigate(route.clone(), cx);
        });
    }
    if n.github_token_action {
        note = note.action(|_, _, cx| {
            Button::new("notice-github-add-token")
                .small()
                .outline()
                .label(t("shell.notice.add_github_token"))
                .on_click(cx.listener(|note, _, window, cx| {
                    cx.stop_propagation();
                    nav::navigate(Route::Settings("field:githubApiToken".into()), cx);
                    note.dismiss(window, cx);
                }))
        });
    }
    if n.aurelia_login_action {
        note = note.action(|_, _, cx| {
            Button::new("notice-aurelia-login")
                .small()
                .primary()
                .label(t("shell.notice.aurelia_login_action"))
                .on_click(cx.listener(|note, _, window, cx| {
                    cx.stop_propagation();
                    irori_ui::hooks::open_aurelia_login(window, cx);
                    note.dismiss(window, cx);
                }))
        });
    }
    if !cfg!(windows) && has_wine_rollback_shortcut(n) {
        note = note.action(|_, _, cx| {
            Button::new("component-rollback-shortcut")
                .small()
                .outline()
                .label(t("shell.notice.manage_rollback"))
                .on_click(cx.listener(|note, _, window, cx| {
                    cx.stop_propagation();
                    nav::navigate(Route::WineManager, cx);
                    note.dismiss(window, cx);
                }))
        });
    } else if n.title_key == Some("shell.notice.installed")
        && let Some(game_id) = n.game.clone()
        && game_id.runner.manages_installs()
        && game_id.runner != irori_core::Runner::Emulation
        && irori_ui::backend(cx)
            .game(&game_id)
            .is_some_and(|g| g.installed_platform() == Some(irori_core::InstallPlatform::Windows))
    {
        note = note
            .id::<irori_game::ops::GamePrepareNotice>()
            .action(move |_, _, cx| {
                let id = game_id.clone();
                Button::new("installed-prepare-shortcut")
                    .small()
                    .outline()
                    .label(t("shell.notice.prepare"))
                    .on_click(cx.listener(move |note, _, window, cx| {
                        cx.stop_propagation();
                        irori_game::ops::prepare_game(&id, window, cx).detach();
                        note.dismiss(window, cx);
                    }))
            });
    }
    if is_logins_locked(n) {
        note = apply_logins_locked_action(note);
    }
    if is_power_countdown(n) {
        // Stays until the countdown ends or is cancelled, with the
        // way to cancel it right there.
        note = note
            .id::<PowerCountdownNote>()
            .autohide(false)
            .on_click(|_, _, cx| nav::navigate(Route::Downloads, cx))
            .action(|_, _, cx| {
                Button::new("power-countdown-keep-on")
                    .small()
                    .primary()
                    .label(t("shell.notice.keep_on"))
                    .on_click(cx.listener(|note, _, window, cx| {
                        cx.stop_propagation();
                        irori_manage::keep_on(cx);
                        note.dismiss(window, cx);
                    }))
            });
    }
    note.build(cx)
}

/// The notice the backend raises when a finished queue starts counting down
/// (not the ones saying the computer was left on).
pub(super) fn is_power_countdown(n: &irori_core::Notice) -> bool {
    n.title_key == Some(irori_services::DOWNLOADS_FINISHED_NOTICE)
        && matches!(
            n.message_key,
            Some("shell.notice.sleep_soon" | "shell.notice.power_off_soon")
        )
}

/// Whether `n` reports an in-place Wine/Proton component update that saved a
/// rollback build, so the toast can offer a direct shortcut to Wine Manager.
pub(super) fn has_wine_rollback_shortcut(n: &irori_core::Notice) -> bool {
    n.title_key == Some("shell.notice.component_updated")
        && n.args
            .iter()
            .any(|(k, v)| *k == irori_services::COMPONENT_ROLLBACK_ARG && !v.is_empty())
}

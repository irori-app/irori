//! Startup and backend notice helpers for [`super::AppShell`].

use std::rc::Rc;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, InteractiveElement as _, SharedString, Window};
use irori_core::NoticeLevel;
use irori_ui::i18n::{t, t_args};
use irori_ui::nav::{self, Route};
use irori_ui::toast::Toast;

use super::keyring_notice::{apply_logins_locked_action, is_logins_locked};

/// Names the notice of a countdown to sleeping or powering off, so it can be
/// taken away when the countdown ends.
pub(super) struct PowerCountdownNote;
struct LastCrashNote;
struct TrialRecoveredNote;

pub(super) type OpenCrashSheet = Rc<dyn Fn(std::path::PathBuf, &mut Window, &mut App)>;

/// Attach a small capsule action button that stops click propagation, runs
/// `on_click`, and dismisses the notification.
pub(crate) fn with_dismiss_action(
    toast: Toast,
    id: &'static str,
    label: SharedString,
    primary: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Toast {
    let on_click = Rc::new(on_click);
    toast.action(move |_, _, cx| {
        let on_click = on_click.clone();
        let btn = Button::new(id)
            .small()
            .label(label.clone())
            .debug_selector(move || id.to_string());
        let btn = if primary {
            btn.primary()
        } else {
            btn.outline()
        };
        btn.on_click(cx.listener(move |note, _, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
            note.dismiss(window, cx);
        }))
    })
}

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
    let toast = Toast::warning(t("shell.notice.crashed_last_time_message"))
        .title(t("shell.notice.crashed_last_time"))
        .id::<LastCrashNote>()
        .autohide(false)
        .on_click(move |_, window, cx| click_open(click_path.clone(), window, cx));
    with_dismiss_action(
        toast,
        "crash-review-report",
        t("shell.notice.crashed_review_action"),
        true,
        move |window, cx| open_sheet(path.clone(), window, cx),
    )
    .build(cx)
}

/// Friendly non-destructive startup notice when `BootGuard` recovered from a
/// crash during a pack trial while keeping installed packs and extensions intact.
pub(super) fn trial_recovery_notification(pack_id: &str, cx: &App) -> Notification {
    let toast = Toast::warning(t_args(
        "shell.notice.trial_recovered_body",
        &[("pack", pack_id)],
    ))
    .title(t("shell.notice.trial_recovered_title"))
    .id::<TrialRecoveredNote>()
    .autohide(false);
    with_dismiss_action(
        toast,
        "trial-recovered-open-appearance",
        t("shell.notice.trial_recovered_action"),
        false,
        |_, cx| {
            crate::sidebar::clear_active_addon_page(cx);
            nav::navigate(Route::Settings("appearance".into()), cx);
        },
    )
    .build(cx)
}

// Only file completions share both the action and its destination. Never
// fold away a game-specific shortcut, a decision, or an error.
fn history_success(n: &irori_core::Notice) -> bool {
    matches!(n.level, NoticeLevel::Success)
        && n.title_key == Some("manage.downloads.history.done")
        && n.game.is_none()
        && n.account.is_none()
        && !n.github_token_action
        && !n.aurelia_login_action
}

pub(super) fn batch_notices(pending: Vec<irori_core::Notice>) -> Vec<irori_core::Notice> {
    let count = pending.iter().filter(|n| history_success(n)).count();
    if count < 2 {
        return pending;
    }
    let mut emitted = false;
    pending
        .into_iter()
        .filter_map(|mut n| {
            if !history_success(&n) {
                return Some(n);
            }
            if emitted {
                return None;
            }
            emitted = true;
            n.message = Some(format!(
                "{} · {count}",
                t("shell.notice.downloads_finished")
            ));
            Some(n)
        })
        .collect()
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
    if history_success(n) {
        note = with_dismiss_action(
            note,
            "completed-links-history",
            t("manage.downloads.history.title"),
            false,
            |_, cx| nav::navigate(Route::Downloads, cx),
        );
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
        note = with_dismiss_action(
            note,
            "notice-github-add-token",
            t("shell.notice.add_github_token"),
            false,
            |_, cx| nav::navigate(Route::Settings("field:githubApiToken".into()), cx),
        );
    }
    if n.aurelia_login_action {
        note = with_dismiss_action(
            note,
            "notice-aurelia-login",
            t("shell.notice.aurelia_login_action"),
            true,
            irori_ui::hooks::open_aurelia_login,
        );
    }
    if !cfg!(windows) && has_wine_rollback_shortcut(n) {
        note = with_dismiss_action(
            note,
            "component-rollback-shortcut",
            t("shell.notice.manage_rollback"),
            false,
            |_, cx| nav::navigate(Route::WineManager, cx),
        );
    } else if n.title_key == Some("shell.notice.installed")
        && let Some(game_id) = n.game.clone()
        && irori_ui::backend(cx).game(&game_id).is_some_and(|g| {
            offers_installed_prepare_shortcut(
                game_id.runner.clone(),
                g.installed_platform(),
                irori_core::HostPlatform::current(),
            )
        })
    {
        note = with_dismiss_action(
            note.id::<irori_game::ops::GamePrepareNotice>(),
            "installed-prepare-shortcut",
            t("shell.notice.prepare"),
            false,
            move |window, cx| irori_game::ops::prepare_game(&game_id, window, cx).detach(),
        );
    }
    if is_logins_locked(n) {
        note = apply_logins_locked_action(note);
    }
    if is_power_countdown(n) {
        note = with_dismiss_action(
            note.id::<PowerCountdownNote>()
                .autohide(false)
                .on_click(|_, _, cx| nav::navigate(Route::Downloads, cx)),
            "power-countdown-keep-on",
            t("shell.notice.keep_on"),
            true,
            |_, cx| irori_downloads::keep_on(cx),
        );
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

/// Whether the post-install toast for `runner` / `platform` on `host` should
/// offer the `Prepare` shortcut (Wine prefix setup on non-Windows hosts, or
/// native store prerequisites on Windows).
pub(super) fn offers_installed_prepare_shortcut(
    runner: irori_core::Runner,
    platform: Option<irori_core::InstallPlatform>,
    host: irori_core::HostPlatform,
) -> bool {
    runner.manages_installs()
        && runner != irori_core::Runner::Emulation
        && platform == Some(irori_core::InstallPlatform::Windows)
        && (host.needs_wine(irori_core::InstallPlatform::Windows) || runner.has_store_prepare())
}

#[test]
fn only_shared_history_completions_can_collapse() {
    use irori_core::{Notice, NoticeLevel};
    let make = |level| Notice::new(level, "file").keys("manage.downloads.history.done", None, &[]);
    let mut pending = (0..5)
        .map(|_| make(NoticeLevel::Success))
        .collect::<Vec<_>>();
    pending.push(make(NoticeLevel::Error));
    pending.push(make(NoticeLevel::Warning));
    let mut special = make(NoticeLevel::Success);
    special.github_token_action = true;
    pending.push(special);
    let batch = batch_notices(pending);
    assert_eq!(batch.len(), 4);
    assert_eq!(batch.iter().filter(|n| history_success(n)).count(), 1);
    assert!(batch[3].github_token_action);
}

/// Ordinary toasts have no consumer behind a game. Keep the newest eight
/// without scheduling a timer or delaying a prompt that needs attention.
#[derive(Default)]
pub(super) struct HeldNotices(std::collections::VecDeque<(std::time::Instant, irori_core::Notice)>);
impl HeldNotices {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(super) fn route(
        &mut self,
        pending: Vec<irori_core::Notice>,
        hold: bool,
        now: std::time::Instant,
    ) -> Vec<irori_core::Notice> {
        self.0
            .retain(|(at, _)| now.saturating_duration_since(*at).as_secs() < 300);
        if !hold {
            return self.0.drain(..).map(|(_, n)| n).chain(pending).collect();
        }
        let mut ready = Vec::new();
        for n in pending {
            if matches!(n.level, NoticeLevel::Warning | NoticeLevel::Error)
                || n.account.is_some()
                || n.github_token_action
                || n.aurelia_login_action
                || is_power_countdown(&n)
                || has_wine_rollback_shortcut(&n)
            {
                ready.push(n);
                continue;
            }
            self.0.retain(|(_, old)| old != &n);
            if self.0.len() >= 8 {
                self.0.pop_front();
            }
            self.0.push_back((now, n));
        }
        ready
    }
}

#[test]
fn deferred_toasts_keep_errors_immediate_and_expire_without_a_timer() {
    use irori_core::Notice;
    let mut q = HeldNotices::default();
    let now = std::time::Instant::now();
    let done = Notice::new(NoticeLevel::Success, "ready");
    let fail = Notice::new(NoticeLevel::Error, "login");
    assert_eq!(
        q.route(vec![done.clone(), done.clone(), fail.clone()], true, now),
        [fail]
    );
    assert_eq!(q.route(vec![], false, now), std::slice::from_ref(&done));
    q.route(vec![done], true, now);
    assert!(
        q.route(vec![], false, now + std::time::Duration::from_secs(301))
            .is_empty()
    );
}

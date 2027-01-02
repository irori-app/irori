//! Live translator & configuration control commands forwarded to the running
//! Irori instance (`--set-language`, `--reload-settings`) and shared helpers
//! for the Command Palette / Quick Launcher.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use gpui_kit::{App, Global};
use irori_core::{Notice, NoticeLevel};
use irori_services::Backend;
use irori_ui::i18n::{LANGUAGES, language, resolve_locale, set_language};
use irori_ui::models::models;

use crate::cli::{Cli, LanguageRequest, parse_language_request};
use crate::instance::{self, Waiter};

/// Maximum time a CLI caller waits for the running instance to apply a
/// control command (`--set-language` / `--reload-settings`).
const CONTROL_TIMEOUT: Duration = Duration::from_secs(5);

/// In-memory history of the active and previously used interface languages so
/// `toggle` flips cleanly between two languages without persisting extra keys
/// to `settings.json`.
struct LanguageHistory {
    current: &'static str,
    previous: Option<&'static str>,
}

impl Global for LanguageHistory {}

impl LanguageHistory {
    fn record(&mut self, next: &'static str) -> bool {
        if self.current == next {
            return false;
        }
        self.previous = Some(self.current);
        self.current = next;
        true
    }
}

/// Strictly validate `raw` against the 19 shipped interface language codes
/// (`en`, `de`, `pt_BR`, `zh_Hans`, ...), accepting ASCII case and `-`/`_`
/// differences without silently falling back to English.
pub(crate) fn parse_shipped_language(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 16
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphabetic() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    let norm = trimmed.replace('-', "_");
    LANGUAGES
        .iter()
        .find(|l| l.code.eq_ignore_ascii_case(&norm))
        .map(|l| l.code)
}

/// Comma-separated list of supported canonical locale codes for CLI errors.
pub(crate) fn supported_language_codes() -> String {
    LANGUAGES
        .iter()
        .map(|l| l.code)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Native display name of a shipped language code (`"pt_BR"` -> `"Português (Brasil)"`).
pub(crate) fn language_display_name(code: &str) -> &'static str {
    LANGUAGES
        .iter()
        .find(|l| l.code == code)
        .map_or("English", |l| l.native_name)
}

/// Install the language history tracker once models are initialized, keeping
/// `previous` updated across Settings UI, Onboarding, Big Picture, Palette,
/// and CLI changes.
pub(crate) fn install_language_history(backend: &Backend, cx: &mut App) {
    let initial = resolve_locale(&backend.settings.app().ui_language);
    cx.set_global(LanguageHistory {
        current: initial,
        previous: None,
    });
    let settings = models(cx).settings.clone();
    cx.observe(&settings, move |settings, cx| {
        let next = resolve_locale(&settings.read(cx).app.ui_language);
        if cx.has_global::<LanguageHistory>() && cx.global_mut::<LanguageHistory>().record(next) {
            #[cfg(target_os = "macos")]
            crate::actions::sync_macos_menus(cx);
        }
    })
    .detach();
}

/// Pure toggle-target selection: previous language if distinct, else English
/// when currently non-English, else the OS locale if non-English.
fn resolve_toggle_target(
    current: &'static str,
    previous: Option<&'static str>,
    system_locale: Option<&str>,
) -> Option<&'static str> {
    if let Some(prev) = previous
        && prev != current
    {
        return Some(prev);
    }
    if current != "en" {
        return Some("en");
    }
    system_locale.map(resolve_locale).filter(|&sys| sys != "en")
}

/// Resolve the next language for a `toggle` action in the running app.
pub(crate) fn toggle_target(cx: &App) -> Option<&'static str> {
    let (current, previous) = cx
        .try_global::<LanguageHistory>()
        .map(|h| (h.current, h.previous))
        .unwrap_or_else(|| (resolve_locale(&language()), None));
    resolve_toggle_target(current, previous, irori_ui::age_rating::system_locale())
}

/// Validate `--set-language` / `--reload-settings` arguments before IPC and
/// again server-side as defense-in-depth.
pub(crate) fn validate_live_control(cli: &Cli) -> Result<Option<LanguageRequest>> {
    if cli.safe_mode {
        bail!(
            "--safe-mode cannot be combined with --set-language or --reload-settings; quit Irori first and restart with --safe-mode"
        );
    }
    if cli.wait {
        bail!("--wait cannot be combined with --set-language or --reload-settings");
    }
    cli.set_language
        .as_deref()
        .map(parse_language_request)
        .transpose()
}

/// Execute a running-instance control CLI invocation (`--set-language` /
/// `--reload-settings`). Never launches a new GUI window.
pub(crate) fn run_cli(cli: &Cli, args: &[String]) -> i32 {
    if let Err(err) = validate_live_control(cli) {
        eprintln!("irori: {err:#}");
        return 2;
    }
    let stream = match instance::forward_waiting(args) {
        Ok(Some(stream)) => stream,
        Ok(None) => {
            eprintln!("irori: Irori isn't running");
            return 1;
        }
        Err(err) => {
            eprintln!("irori: {err:#}");
            return 1;
        }
    };
    match instance::read_outcome_timeout(stream, CONTROL_TIMEOUT) {
        Ok(()) => 0,
        Err(msg) => {
            eprintln!("irori: {msg}");
            1
        }
    }
}

fn finish_waiter(waiter: Option<Arc<Waiter>>, err: Option<&str>) {
    if let Some(w) = waiter {
        w.finish(err);
    }
}

fn record_and_apply_language(code: &'static str, cx: &mut App) {
    if cx.has_global::<LanguageHistory>() {
        cx.global_mut::<LanguageHistory>().record(code);
    }
    set_language(code);
    #[cfg(target_os = "macos")]
    crate::actions::sync_macos_menus(cx);
    cx.refresh_windows();
}

fn apply_settings_live(cx: &mut App) {
    let app = irori_ui::backend(cx).settings.app();
    let target = resolve_locale(&app.ui_language);
    if cx.has_global::<LanguageHistory>() {
        cx.global_mut::<LanguageHistory>().record(target);
    }
    set_language(&app.ui_language);
    irori_ui::theme::apply(&app.ui, None, cx);
    #[cfg(target_os = "macos")]
    crate::actions::sync_macos_menus(cx);
    cx.refresh_windows();
}

fn resolve_language_request(
    req: LanguageRequest,
    cx: &App,
) -> std::result::Result<&'static str, String> {
    let current = resolve_locale(&irori_ui::backend(cx).settings.app().ui_language);
    match req {
        LanguageRequest::Set(code) => Ok(code),
        LanguageRequest::System => Ok(irori_ui::age_rating::system_locale()
            .map(resolve_locale)
            .unwrap_or("en")),
        LanguageRequest::Toggle => toggle_target(cx).ok_or_else(|| {
            "no previous language to toggle to; switch languages once or pass --set-language en,<code>"
                .to_string()
        }),
        LanguageRequest::TogglePair(a, b) => Ok(if current == a { b } else { a }),
    }
}

/// Handle a forwarded `--reload-settings` / `--set-language` command inside
/// the running instance without stealing focus or opening the main window.
pub(crate) fn serve(cli: &Cli, waiter: Option<Arc<Waiter>>, cx: &mut App) {
    let lang_req = match validate_live_control(cli) {
        Ok(req) => req,
        Err(err) => {
            finish_waiter(waiter, Some(&format!("{err:#}")));
            return;
        }
    };
    let reload = cli.reload_settings;
    let backend = irori_ui::backend(cx);
    cx.spawn(async move |cx| {
        if reload {
            let settings = backend.settings.clone();
            let res = backend
                .spawn_blocking(move || settings.reload_app())
                .await
                .map_err(|e| anyhow::anyhow!("settings reload task failed: {e}"))
                .and_then(|inner| inner);
            match res {
                Ok(_) => {
                    cx.update(apply_settings_live);
                }
                Err(err) => {
                    tracing::warn!("reloading settings.json failed: {err:#}");
                    finish_waiter(waiter, Some(&format!("{err:#}")));
                    return;
                }
            }
        }
        if let Some(req) = lang_req {
            let resolved = cx.update(|cx| resolve_language_request(req, cx));
            let target = match resolved {
                Ok(code) => code,
                Err(msg) => {
                    finish_waiter(waiter, Some(&msg));
                    return;
                }
            };
            let current = backend.settings.app().ui_language.clone();
            if current != target {
                let settings = backend.settings.clone();
                if let Err(err) = backend
                    .spawn_blocking(move || {
                        settings.update_app(|s| s.ui_language = target.to_string());
                    })
                    .await
                {
                    tracing::warn!("updating uiLanguage failed: {err}");
                    finish_waiter(waiter, Some(&format!("failed to update language: {err}")));
                    return;
                }
            }
            cx.update(|cx| record_and_apply_language(target, cx));
        }
        finish_waiter(waiter, None);
    })
    .detach();
}

/// Apply a language chosen in the Command Palette or Quick Launcher, updating
/// all open windows immediately and persisting `uiLanguage` off the UI thread.
pub(crate) fn apply_language_choice(code: &'static str, cx: &mut App) {
    let b = irori_ui::backend(cx);
    record_and_apply_language(code, cx);
    let setter = b.clone();
    drop(b.spawn_blocking(move || {
        setter
            .settings
            .update_app(|s| s.ui_language = code.to_string());
    }));
}

/// Flip to the previous/alternate language from the Command Palette.
pub(crate) fn toggle_language_choice(cx: &mut App) {
    if let Some(code) = toggle_target(cx) {
        apply_language_choice(code, cx);
    }
}

/// Reload `settings.json` from the Command Palette or Quick Launcher and emit
/// a localized toast notice reporting success or the exact parse/IO failure.
pub(crate) fn reload_settings_from_ui(cx: &mut App) {
    let backend = irori_ui::backend(cx);
    let task = irori_ui::run(cx, {
        let b = backend.clone();
        async move {
            let settings = b.settings.clone();
            b.spawn_blocking(move || settings.reload_app())
                .await
                .map_err(|e| anyhow::anyhow!("settings reload task failed: {e}"))?
        }
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(_) => {
                apply_settings_live(cx);
                backend
                    .bus
                    .notice(Notice::new(NoticeLevel::Success, "Settings reloaded").keys(
                        "shell.notice.settings_reloaded",
                        None,
                        &[],
                    ));
            }
            Err(err) => {
                tracing::warn!("reloading settings.json failed: {err:#}");
                backend.bus.notice(
                    Notice::new(NoticeLevel::Error, "Couldn’t reload settings")
                        .keys("shell.notice.settings_reload_failed", None, &[])
                        .message(format!("{err:#}")),
                );
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_shipped_language_validates_strictly_without_silent_fallback() {
        for lang in LANGUAGES {
            assert_eq!(parse_shipped_language(lang.code), Some(lang.code));
        }
        assert_eq!(parse_shipped_language("pt-br"), Some("pt_BR"));
        assert_eq!(parse_shipped_language("PT_BR"), Some("pt_BR"));
        assert_eq!(parse_shipped_language("zh-hans"), Some("zh_Hans"));
        assert_eq!(parse_shipped_language("zh-HANT"), Some("zh_Hant"));
        assert_eq!(parse_shipped_language(" DE "), Some("de"));

        for bad in [
            "",
            "   ",
            "xx",
            "en_US",
            "pt_XX",
            "../en",
            "en\0",
            "en\nde",
            "aaaaaaaaaaaaaaaaa",
            "english",
        ] {
            assert_eq!(parse_shipped_language(bad), None, "must reject {bad:?}");
        }
    }

    #[test]
    fn resolve_toggle_target_follows_history_then_english_then_system() {
        // Explicit previous language always wins when different from current.
        assert_eq!(
            resolve_toggle_target("en", Some("it"), Some("de-DE")),
            Some("it")
        );
        assert_eq!(
            resolve_toggle_target("it", Some("en"), Some("de-DE")),
            Some("en")
        );
        // Non-English with no history toggles to English.
        assert_eq!(
            resolve_toggle_target("pt_BR", None, Some("en-US")),
            Some("en")
        );
        // English with no history falls back to non-English system locale.
        assert_eq!(
            resolve_toggle_target("en", None, Some("pt-BR")),
            Some("pt_BR")
        );
        assert_eq!(
            resolve_toggle_target("en", Some("en"), Some("ja-JP")),
            Some("ja")
        );
        // English with no history and English/missing system locale returns None.
        assert_eq!(resolve_toggle_target("en", None, Some("en-US")), None);
        assert_eq!(resolve_toggle_target("en", None, None), None);
    }

    #[test]
    fn language_history_records_only_real_switches() {
        let mut h = LanguageHistory {
            current: "it",
            previous: None,
        };
        assert!(!h.record("it"));
        assert_eq!(h.previous, None);
        assert!(h.record("en"));
        assert_eq!(h.current, "en");
        assert_eq!(h.previous, Some("it"));
        assert!(h.record("it"));
        assert_eq!(h.current, "it");
        assert_eq!(h.previous, Some("en"));
    }
}

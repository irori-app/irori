//! Shared WebView context and initial page-load helpers for sign-in and store
//! windows.
//!
//! On Windows, `wry::WebViewBuilder::new()` passes an empty `userDataFolder`
//! to WebView2, which defaults to `<exe_dir>\<exe_name>.WebView2` even when
//! `with_incognito(true)` is set. Installations under read-only folders such as
//! `Program Files` fail or stall there, and concurrent helper processes collide
//! on the same default directory. Providing a writable per-user directory under
//! `%LOCALAPPDATA%\Irori\webview-<scope>` (falling back to `%TEMP%`) avoids
//! both failures while keeping ephemeral windows in InPrivate mode.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use wry::{WebContext, WebViewBuilder};

/// Compute the writable WebView2 data directory for an ephemeral window scope.
pub(crate) fn ephemeral_data_dir_from(
    local_app_data: Option<&OsStr>,
    temp_dir: &Path,
    scope: &str,
) -> PathBuf {
    let leaf = format!("webview-{scope}");
    if let Some(base) = local_app_data.filter(|value| !value.is_empty()) {
        return PathBuf::from(base).join("Irori").join(leaf);
    }
    temp_dir.join("irori").join(leaf)
}

/// Ensure `primary` exists as a writable directory, falling back to `fallback`
/// if creating `primary` fails.
pub(crate) fn ensure_writable_dir(primary: PathBuf, fallback: PathBuf) -> PathBuf {
    match std::fs::create_dir_all(&primary) {
        Ok(()) => primary,
        Err(err) => {
            eprintln!(
                "irori-sign-in: could not create WebView directory {}: {err}",
                primary.display()
            );
            if let Err(fb_err) = std::fs::create_dir_all(&fallback) {
                eprintln!(
                    "irori-sign-in: could not create fallback WebView directory {}: {fb_err}",
                    fallback.display()
                );
            }
            fallback
        }
    }
}

fn writable_data_dir(scope: &str) -> PathBuf {
    let temp = std::env::temp_dir();
    let local_app_data = std::env::var_os("LOCALAPPDATA");
    let primary = ephemeral_data_dir_from(local_app_data.as_deref(), &temp, scope);
    let fallback = ephemeral_data_dir_from(None, &temp, scope);
    ensure_writable_dir(primary, fallback)
}

/// Resolve the data folder for a profile-backed window (`--store` or
/// `--microsoft-account`): macOS uses named data stores (`None`), Windows
/// always receives a writable folder so WebView2 never writes beside the
/// executable, and Linux preserves the caller's optional profile folder.
pub(crate) fn resolve_profile_dir(
    profile: Option<PathBuf>,
    scope: &str,
    is_macos: bool,
    is_windows: bool,
) -> Option<PathBuf> {
    if is_macos {
        return None;
    }
    if is_windows {
        return Some(profile.unwrap_or_else(|| writable_data_dir(scope)));
    }
    profile
}

/// Resolve the data folder for `--store` using the current target platform.
pub(crate) fn store_profile_dir(profile: Option<PathBuf>) -> Option<PathBuf> {
    resolve_profile_dir(
        profile,
        "store",
        cfg!(target_os = "macos"),
        cfg!(target_os = "windows"),
    )
}

/// Build an ephemeral `WebContext` on Windows so `with_incognito(true)` stores
/// WebView2 runtime state in a writable per-user directory instead of next to
/// the executable. Returns `None` on Linux and macOS where ephemeral sessions
/// do not require a disk directory beside the binary.
pub(crate) fn ephemeral_web_context(scope: &str) -> Option<WebContext> {
    if cfg!(target_os = "windows") {
        Some(WebContext::new(Some(writable_data_dir(scope))))
    } else {
        None
    }
}

/// Create an incognito [`WebViewBuilder`] bound to `context` when present.
pub(crate) fn incognito_builder(context: &mut Option<WebContext>) -> WebViewBuilder<'_> {
    match context.as_mut() {
        Some(ctx) => WebViewBuilder::new_with_web_context(ctx).with_incognito(true),
        None => WebViewBuilder::new().with_incognito(true),
    }
}

/// Environment variable controlling WebKitGTK's DMA-BUF renderer on Linux.
#[cfg(any(target_os = "linux", test))]
pub(crate) const WEBKIT_DMABUF_ENV: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";

/// Whether WebKitGTK hardware acceleration should be disabled on Linux.
/// Defaults to `true` so sign-in and store windows render reliably via
/// Cairo/SHM across X11/Wayland/Flatpak/NVIDIA stacks; setting
/// `WEBKIT_DISABLE_DMABUF_RENDERER=0` (or `false`) opts back into GPU
/// compositing for debugging.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn should_disable_webkit_gpu_from(dmabuf_env: Option<&OsStr>) -> bool {
    let Some(raw) = dmabuf_env else {
        return true;
    };
    let Some(text) = raw.to_str() else {
        return true;
    };
    let trimmed = text.trim();
    !trimmed.eq("0") && !trimmed.eq_ignore_ascii_case("false")
}

/// Evaluate [`should_disable_webkit_gpu_from`] against the live process
/// environment.
#[cfg(target_os = "linux")]
pub(crate) fn should_disable_webkit_gpu() -> bool {
    should_disable_webkit_gpu_from(std::env::var_os(WEBKIT_DMABUF_ENV).as_deref())
}

/// Strip userinfo, query parameters, and fragments from a URL before logging it
/// to `stderr`, so OAuth codes, `ST` tokens, or session parameters never leak
/// into logs.
pub(crate) fn redact_url_for_log(address: &str) -> String {
    let trimmed = address.trim();
    let without_frag = trimmed
        .split_once('#')
        .map_or(trimmed, |(before, _)| before);
    let without_query = without_frag
        .split_once('?')
        .map_or(without_frag, |(before, _)| before);
    let Some((scheme, rest)) = without_query.split_once("://") else {
        return without_query.to_string();
    };
    let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if path.is_empty() {
        if rest.ends_with('/') {
            format!("{scheme}://{host}/")
        } else {
            format!("{scheme}://{host}")
        }
    } else {
        format!("{scheme}://{host}/{path}")
    }
}

/// Print a fatal sign-in window diagnostic to `stderr` and exit with status 1
/// so Irori falls back to the system browser (or displays the failure reason
/// with a reopen action for Microsoft sign-in).
pub(crate) fn fatal_exit(message: &str) {
    eprintln!("irori-sign-in: {message}");
    std::process::exit(1);
}

/// Build a sign-in WebView attached to `window`, applying Linux WebKitGTK
/// rendering hardening and fatal load/WebProcess guards.
#[cfg(target_os = "linux")]
pub(crate) use crate::linux::build_sign_in_webview;

/// Build a sign-in WebView attached to `window` on macOS and Windows.
#[cfg(not(target_os = "linux"))]
pub(crate) fn build_sign_in_webview<F>(
    builder: WebViewBuilder<'_>,
    window: &tao::window::Window,
    _scope: &'static str,
    _on_fatal: F,
) -> anyhow::Result<wry::WebView>
where
    F: Fn(&str) + 'static,
{
    Ok(builder.build(window)?)
}

/// Whether `address` is a normal web page (`http://` or `https://`).
pub(crate) fn is_http_url(address: &str) -> bool {
    let lower = address.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// Whether `address` is an engine-internal navigation error page (WebView2 /
/// Chromium `chrome-error://`, Edge `edge-error://`, or WebKit/Gecko
/// `about:neterror`).
pub(crate) fn is_error_page(address: &str) -> bool {
    let lower = address.trim().to_ascii_lowercase();
    lower.starts_with("chrome-error://")
        || lower.starts_with("edge-error://")
        || lower.starts_with("about:neterror")
}

/// Whether an initial sign-in page load failed before any HTTP(S) page ever
/// finished loading, in which case the sign-in window should exit non-zero so
/// Irori falls back to the user's default browser.
pub(crate) fn initial_load_failed(loaded_any_http: bool, address: &str) -> bool {
    !loaded_any_http && is_error_page(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_local_app_data_then_temp_dir_for_ephemeral_context() {
        let temp = Path::new("/tmp/test-temp");
        assert_eq!(
            ephemeral_data_dir_from(Some(OsStr::new("/local/app")), temp, "sign-in"),
            PathBuf::from("/local/app/Irori/webview-sign-in")
        );
        assert_eq!(
            ephemeral_data_dir_from(Some(OsStr::new("")), temp, "steam"),
            PathBuf::from("/tmp/test-temp/irori/webview-steam")
        );
        assert_eq!(
            ephemeral_data_dir_from(None, temp, "gamejolt"),
            PathBuf::from("/tmp/test-temp/irori/webview-gamejolt")
        );
    }

    #[test]
    fn ensure_writable_dir_falls_back_when_primary_cannot_be_created() {
        let base = std::env::temp_dir().join(format!(
            "irori-signin-ctx-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&base).expect("create test temp dir");
        let blocker = base.join("file-blocker");
        std::fs::write(&blocker, b"x").expect("write blocker file");
        let impossible_primary = blocker.join("nested");
        let fallback = base.join("fallback-dir");

        let chosen = ensure_writable_dir(impossible_primary, fallback.clone());
        assert_eq!(chosen, fallback);
        assert!(fallback.is_dir());

        let _ = std::fs::remove_dir(&fallback);
        let _ = std::fs::remove_file(&blocker);
        let _ = std::fs::remove_dir(&base);
    }

    #[test]
    fn resolve_profile_dir_always_supplies_writable_dir_on_windows() {
        assert_eq!(
            resolve_profile_dir(Some(PathBuf::from("/p")), "store", true, false),
            None
        );
        assert_eq!(
            resolve_profile_dir(Some(PathBuf::from("/p")), "store", false, false),
            Some(PathBuf::from("/p"))
        );
        assert_eq!(resolve_profile_dir(None, "store", false, false), None);
        assert_eq!(
            resolve_profile_dir(Some(PathBuf::from("/p")), "store", false, true),
            Some(PathBuf::from("/p"))
        );
        let win_default = resolve_profile_dir(None, "store", false, true);
        assert!(
            win_default
                .as_ref()
                .is_some_and(|p| p.ends_with("webview-store"))
        );
    }

    #[test]
    fn detects_initial_navigation_error_pages_without_aborting_after_http_load() {
        assert!(is_http_url("https://auth.gog.com/auth"));
        assert!(is_http_url("http://127.0.0.1:8080/callback"));
        assert!(!is_http_url("about:blank"));
        assert!(!is_http_url("chrome-error://chromewebdata/"));

        assert!(is_error_page("chrome-error://chromewebdata/"));
        assert!(is_error_page("EDGE-ERROR://edgewebdata/"));
        assert!(is_error_page("about:neterror?e=dnsNotFound"));
        assert!(!is_error_page("https://auth.gog.com/auth"));

        assert!(initial_load_failed(false, "chrome-error://chromewebdata/"));
        assert!(!initial_load_failed(true, "chrome-error://chromewebdata/"));
        assert!(!initial_load_failed(false, "https://auth.gog.com/auth"));
        assert!(!initial_load_failed(false, "about:blank"));
    }

    #[test]
    fn webkit_gpu_disable_defaults_on_and_respects_explicit_opt_out() {
        assert!(should_disable_webkit_gpu_from(None));
        assert!(should_disable_webkit_gpu_from(Some(OsStr::new("1"))));
        assert!(should_disable_webkit_gpu_from(Some(OsStr::new("true"))));
        assert!(should_disable_webkit_gpu_from(Some(OsStr::new(""))));
        assert!(!should_disable_webkit_gpu_from(Some(OsStr::new("0"))));
        assert!(!should_disable_webkit_gpu_from(Some(OsStr::new(" 0 "))));
        assert!(!should_disable_webkit_gpu_from(Some(OsStr::new("false"))));
        assert!(!should_disable_webkit_gpu_from(Some(OsStr::new("FALSE"))));
    }

    #[test]
    fn redacts_query_fragment_and_userinfo_from_logged_urls() {
        assert_eq!(
            redact_url_for_log(
                "https://login.live.com/ppsecure/InlineLogin.srf?id=80604&code=SECRET#frag"
            ),
            "https://login.live.com/ppsecure/InlineLogin.srf"
        );
        assert_eq!(
            redact_url_for_log("https://user:pass@us.account.battle.net/login/?ST=US-secret"),
            "https://us.account.battle.net/login/"
        );
        assert_eq!(
            redact_url_for_log("chrome-error://chromewebdata/"),
            "chrome-error://chromewebdata/"
        );
        assert_eq!(
            redact_url_for_log("about:neterror?e=dnsNotFound"),
            "about:neterror"
        );
        assert_eq!(
            redact_url_for_log("https://example.com"),
            "https://example.com"
        );
    }
}

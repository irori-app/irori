//! Linux WebKitGTK rendering hardening and fatal load/WebProcess guards.
//!
//! WebKitGTK 4.1 (`2.42+`) defaults to GPU-accelerated compositing and DMA-BUF
//! buffer sharing, which can silently leave GTK3 sign-in and store windows
//! solid grey on X11/Wayland/Flatpak/NVIDIA driver combinations. Because `wry`
//! does not attach `web-process-terminated` or `load-failed` handlers, crashes
//! and pre-commit network/TLS failures would otherwise leave an empty window
//! open indefinitely.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result};
use tao::platform::unix::WindowExtUnix as _;
use webkit2gtk::{
    HardwareAccelerationPolicy, LoadEvent, NetworkError, PluginError, PolicyError,
    SettingsExt as _, WebProcessTerminationReason, WebViewExt as _,
};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtUnix as _, WebViewExtUnix as _};

use crate::context;

/// Configure a Linux `webkit2gtk::WebView` to avoid GPU/DMA-BUF compositing
/// failures unless the user explicitly opted in via
/// `WEBKIT_DISABLE_DMABUF_RENDERER=0`.
pub(crate) fn configure_webview(webview: &webkit2gtk::WebView) {
    if !context::should_disable_webkit_gpu() {
        return;
    }
    if let Some(settings) = webkit2gtk::WebViewExt::settings(webview) {
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
    }
}

/// Whether a WebKitGTK `load-failed` error represents a normal redirect,
/// policy-handler interception (for example Battle.net `ST=` capture or a
/// promoted download), or plugin takeover rather than a real load failure.
pub(crate) fn is_benign_load_error(error: &gtk::glib::Error) -> bool {
    error.matches(NetworkError::Cancelled)
        || error.matches(PolicyError::FrameLoadInterruptedByPolicyChange)
        || error.matches(PluginError::WillHandleLoad)
}

/// Whether a `WebKitWebProcess` termination should abort the sign-in window.
pub(crate) fn is_fatal_termination(reason: WebProcessTerminationReason) -> bool {
    !matches!(reason, WebProcessTerminationReason::TerminatedByApi)
}

/// Build a Linux sign-in `WebView` inside `window.default_vbox()`, disable
/// WebKitGTK GPU acceleration by default, and call `on_fatal` if the
/// `WebKitWebProcess` crashes or the initial main-frame HTTP(S) load fails
/// before any HTTP(S) page commits.
pub(crate) fn build_sign_in_webview<F>(
    builder: WebViewBuilder<'_>,
    window: &tao::window::Window,
    scope: &'static str,
    on_fatal: F,
) -> Result<WebView>
where
    F: Fn(&str) + 'static,
{
    let vbox = window
        .default_vbox()
        .context("the sign-in window has no container")?;
    let webview = builder.build_gtk(vbox)?;
    let gtk_wv = webview.webview();
    configure_webview(&gtk_wv);

    let committed_any_http = Arc::new(AtomicBool::new(false));
    let on_fatal = Rc::new(on_fatal);

    let committed_for_load = Arc::clone(&committed_any_http);
    gtk_wv.connect_load_changed(move |wv, load_event| {
        if load_event == LoadEvent::Committed
            && wv.uri().is_some_and(|uri| context::is_http_url(&uri))
        {
            committed_for_load.store(true, Ordering::Release);
        }
    });

    let prefix = if scope.is_empty() {
        String::new()
    } else {
        format!("{scope} ")
    };

    let fatal_for_crash = Rc::clone(&on_fatal);
    let crash_prefix = prefix.clone();
    gtk_wv.connect_web_process_terminated(move |_, reason| {
        if is_fatal_termination(reason) {
            fatal_for_crash(&format!(
                "{crash_prefix}sign-in WebKit process terminated ({reason:?})"
            ));
        }
    });

    let committed_for_fail = Arc::clone(&committed_any_http);
    let fatal_for_fail = Rc::clone(&on_fatal);
    let fail_prefix = prefix.clone();
    gtk_wv.connect_load_failed(move |_, _load_event, failing_uri, error| {
        if is_benign_load_error(error) || committed_for_fail.load(Ordering::Acquire) {
            return false;
        }
        let redacted = context::redact_url_for_log(failing_uri);
        fatal_for_fail(&format!(
            "{fail_prefix}sign-in page failed to load ({redacted}): {error}"
        ));
        true
    });

    let committed_for_tls = Arc::clone(&committed_any_http);
    let fatal_for_tls = Rc::clone(&on_fatal);
    gtk_wv.connect_load_failed_with_tls_errors(move |_, failing_uri, _cert, errors| {
        if committed_for_tls.load(Ordering::Acquire) {
            return false;
        }
        let redacted = context::redact_url_for_log(failing_uri);
        fatal_for_tls(&format!(
            "{prefix}sign-in page failed TLS verification ({redacted}): {errors:?}"
        ));
        true
    });

    Ok(webview)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_benign_and_fatal_webkit_load_errors() {
        let cancelled = gtk::glib::Error::new(NetworkError::Cancelled, "cancelled");
        assert!(is_benign_load_error(&cancelled));

        let interrupted = gtk::glib::Error::new(
            PolicyError::FrameLoadInterruptedByPolicyChange,
            "policy interrupted",
        );
        assert!(is_benign_load_error(&interrupted));

        let plugin = gtk::glib::Error::new(PluginError::WillHandleLoad, "plugin");
        assert!(is_benign_load_error(&plugin));

        let network_failed = gtk::glib::Error::new(NetworkError::Failed, "dns failure");
        assert!(!is_benign_load_error(&network_failed));

        let transport = gtk::glib::Error::new(NetworkError::Transport, "connection reset");
        assert!(!is_benign_load_error(&transport));

        let policy_failed = gtk::glib::Error::new(PolicyError::Failed, "blocked");
        assert!(!is_benign_load_error(&policy_failed));
    }

    #[test]
    fn treats_crashes_and_oom_as_fatal_but_ignores_api_termination() {
        assert!(is_fatal_termination(WebProcessTerminationReason::Crashed));
        assert!(is_fatal_termination(
            WebProcessTerminationReason::ExceededMemoryLimit
        ));
        assert!(!is_fatal_termination(
            WebProcessTerminationReason::TerminatedByApi
        ));
    }
}

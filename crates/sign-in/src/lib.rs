//! `irori-sign-in`: a store's sign-in page in a window of its own.
//!
//! Irori runs login capture in a separate process, either the `irori-sign-in` helper, or (on macOS and Windows, whose
//! web engines come with the system) Irori itself started with
//! [`SIGN_IN_FLAG`] first. The page is watched for what the store's login returns: every address
//! it visits and the text of every page it loads are matched against the
//! `--capture` pattern. The first match is printed to stdout as one JSON line,
//! `{"text": "..."}`, and the window closes. Closing the window without a match
//! exits with status 2.
//!
//! Usage: irori-sign-in --url <url> --capture <regex> [--capture-url <prefix>] [--title <window title>] [--hint <text>]
//!
//! On Linux, `--store-pane` renders into GPUI over private pipes without the
//! login watcher. With [`store::STORE_FLAG`] first it shows a store's website instead; see
//! [`store`]. With [`microsoft::MICROSOFT_ACCOUNT_FLAG`] first it shows the
//! Microsoft account sign-in, which needs a host bridge rather than a
//! capture pattern; see [`microsoft`].

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use regex::Regex;
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use wry::PageLoadEvent;

pub mod battlenet;
mod context;
mod extension_auth;
pub mod gamejolt;
pub mod microsoft;
mod pointer;
pub mod steam;
pub mod store;
#[cfg(target_os = "linux")]
mod store_pane;

use extension_auth::{
    cleanup_extension_data_dir, compile_capture_regex, extension_url_allowed, is_valid_allow_host,
};

/// Prefix on IPC messages carrying page/form text from the injected watcher.
const IPC_PREFIX: &str = "page_text:";

/// Reads the visible text of the page together with visible non-sensitive
/// input/textarea values and `data-clipboard-text` attributes, so modals that
/// reveal an API key inside a form field without navigating (such as itch.io's
/// "View" button) are caught while hidden CSRF/captcha inputs and password
/// fields are excluded.
const PAGE_TEXT: &str = r#"(() => {
  const parts = [];
  if (document.body && document.body.innerText) parts.push(document.body.innerText);
  const ignoredTypes = new Set(["hidden", "password", "checkbox", "radio", "submit", "button", "reset", "image", "file"]);
  for (const el of document.querySelectorAll("input, textarea, [data-clipboard-text]")) {
    if (el.hidden) continue;
    const tag = (el.tagName || "").toUpperCase();
    const type = tag === "INPUT" ? String(el.type || "text").toLowerCase() : "";
    if (type === "hidden" || type === "password") continue;
    const clip = el.getAttribute("data-clipboard-text");
    if (clip) parts.push(clip);
    if (tag === "INPUT" && ignoredTypes.has(type)) continue;
    if (typeof el.value === "string" && el.value) parts.push(el.value);
  }
  return parts.join("\n");
})()"#;

/// How often the page's text is read again, for pages that build their content
/// after loading.
const RECHECK: Duration = Duration::from_secs(1);

/// Exit status when the window was closed without signing in.
const CANCELLED: u8 = 2;

/// The first argument that makes Irori run the sign-in window instead of
/// itself; the rest are this window's arguments.
pub const SIGN_IN_FLAG: &str = "--sign-in-window";

/// What the page reported to the event loop.
#[derive(Debug)]
enum PageEvent {
    /// The page finished loading at `address`; its text is read next.
    Loaded(String),
    /// Text or an address that matched the capture pattern.
    Matched(String),
}

#[derive(Debug, PartialEq, Eq)]
struct Args {
    url: String,
    capture: String,
    capture_url: Option<String>,
    title: String,
    hint: Option<String>,
    after_sign_in: Option<String>,
    after_label: Option<String>,
    extension_auth: bool,
    allow_hosts: Vec<String>,
    data_dir: Option<PathBuf>,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args> {
    let (
        mut url,
        mut capture,
        mut capture_url,
        mut title,
        mut hint,
        mut after_sign_in,
        mut after_label,
        mut extension_auth,
        mut allow_hosts,
        mut data_dir,
    ) = (
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        false,
        Vec::new(),
        None,
    );
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let value = |it: &mut dyn Iterator<Item = String>| {
            it.next().with_context(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--url" => url = Some(value(&mut it)?),
            "--capture" => capture = Some(value(&mut it)?),
            "--capture-url" => {
                let text = value(&mut it)?;
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    capture_url = Some(trimmed.to_string());
                }
            }
            "--title" => title = Some(value(&mut it)?),
            "--hint" => {
                let text = value(&mut it)?;
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    hint = Some(trimmed.to_string());
                }
            }
            "--after-sign-in" => {
                let text = value(&mut it)?;
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    after_sign_in = Some(trimmed.to_string());
                }
            }
            "--after-label" => {
                let text = value(&mut it)?;
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    after_label = Some(trimmed.to_string());
                }
            }
            "--extension-auth" => extension_auth = true,
            "--allow-hosts" => {
                let raw = value(&mut it)?;
                for entry in raw.split(',') {
                    let host = entry.trim().to_ascii_lowercase();
                    if host.is_empty() {
                        continue;
                    }
                    if !is_valid_allow_host(&host) {
                        bail!("invalid host in --allow-hosts: {entry}");
                    }
                    if !allow_hosts.contains(&host) {
                        allow_hosts.push(host);
                    }
                }
            }
            "--data-dir" => {
                let text = value(&mut it)?;
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    data_dir = Some(PathBuf::from(trimmed));
                }
            }
            other => bail!("unknown argument {other}"),
        }
    }
    let url = url.context("--url is required")?;
    let capture = capture.context("--capture is required")?;
    let _compiled = compile_capture_regex(&capture)?;
    if extension_auth {
        if allow_hosts.is_empty() {
            bail!("--allow-hosts is required with --extension-auth");
        }
        let Some(ref cap_url) = capture_url else {
            bail!("--capture-url is required with --extension-auth");
        };
        if !extension_url_allowed(&url, &allow_hosts) {
            bail!("--url host is not in --allow-hosts");
        }
        if !extension_url_allowed(cap_url, &allow_hosts) {
            bail!("--capture-url host is not in --allow-hosts");
        }
    }
    Ok(Args {
        url,
        capture,
        capture_url,
        title: title.unwrap_or_else(|| "Sign in".into()),
        hint,
        after_sign_in,
        after_label,
        extension_auth,
        allow_hosts,
        data_dir,
    })
}

/// Whether `address` is allowed to trigger a capture when `--capture-url` is
/// set. Without a prefix, every page is eligible.
fn capture_allowed_for_url(capture_url: Option<&str>, address: Option<&str>) -> bool {
    let Some(prefix) = capture_url else {
        return true;
    };
    let Some(address) = address else {
        return false;
    };
    let lower_addr = address.to_ascii_lowercase();
    let lower_prefix = prefix.to_ascii_lowercase();
    let Some(rest) = lower_addr.strip_prefix(&lower_prefix) else {
        return false;
    };
    lower_prefix.ends_with('/') || rest.is_empty() || rest.starts_with(['/', '?', '#'])
}

/// Decode a `page_text:` IPC payload sent by the injected watcher.
fn parse_ipc_page_text(payload: &str) -> (Option<String>, String) {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(payload)
        && let Some(text) = value.get("text").and_then(serde_json::Value::as_str)
    {
        let url = value
            .get("url")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        return (url, text.to_string());
    }
    (None, payload.to_string())
}

/// Whether `address` is a Sony PlayStation authentication host visited during sign-in.
fn is_sony_auth_url(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    lower.contains("id.sonyentertainmentnetwork.com/")
        || lower.contains("ca.account.sony.com/api/authz/")
        || lower.contains("my.account.sony.com/")
}

/// Whether `address` indicates PlayStation returned the user to playstation.com
/// after signing in on Sony's authentication pages, so we can automatically load
/// `--after-sign-in` (e.g. `ssocookie`) using the freshly set session cookies.
/// Always disabled in `--extension-auth` mode.
fn should_auto_advance_after_sign_in(
    extension_auth: bool,
    visited_sony_auth: bool,
    address: &str,
    after_sign_in: &str,
) -> bool {
    if extension_auth || !visited_sony_auth {
        return false;
    }
    let lower = address.to_ascii_lowercase();
    let after_lower = after_sign_in.to_ascii_lowercase();
    if lower == after_lower || is_sony_auth_url(&lower) {
        return false;
    }
    (lower.starts_with("https://www.playstation.com/")
        || lower.starts_with("https://store.playstation.com/")
        || lower.starts_with("https://my.playstation.com/"))
        && !lower.contains("/acct/sign-in")
}

fn json_for_script(text: Option<&str>) -> String {
    match text.map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => serde_json::to_string(text)
            .unwrap_or_else(|_| "\"\"".to_string())
            .replace("</", "<\\/"),
        None => "null".to_string(),
    }
}

/// Build the JavaScript injected after page load: installs an optional
/// dismissible top hint banner inside a closed Shadow DOM (so it never leaks
/// into `document.body.innerText` or clashes with page CSS), optionally shows
/// a 1-click button to navigate to `after_sign_in` (or return to `start_url`
/// if the target reports `invalid_grant`), and watches DOM mutations, clicks,
/// and input changes to forward page/form text over IPC.
fn build_page_helper_script(
    hint: Option<&str>,
    start_url: Option<&str>,
    after_sign_in: Option<&str>,
    after_label: Option<&str>,
) -> String {
    let hint_json = json_for_script(hint);
    let start_json = json_for_script(start_url);
    let after_json = json_for_script(after_sign_in);
    let after_label_json = json_for_script(after_label.or(Some("Continue")));
    format!(
        r#"(() => {{
  const hintText = {hint_json};
  const startUrl = {start_json};
  const afterUrl = {after_json};
  const afterLabel = {after_label_json};
  const onAfterUrl = Boolean(afterUrl && location.href.toLowerCase().startsWith(afterUrl.toLowerCase()));
  const onAfterError = Boolean(onAfterUrl && document.body && /invalid_grant/i.test(document.body.innerText || ""));
  const showAction = Boolean(afterUrl && (!onAfterUrl || onAfterError));
  if ((hintText || showAction) && document.body && !document.getElementById("__irori_sign_in_hint")) {{
    const host = document.createElement("div");
    host.id = "__irori_sign_in_hint";
    host.style.cssText = "position:sticky;top:0;left:0;right:0;z-index:2147483647;display:block;width:100%;";
    const shadow = host.attachShadow({{ mode: "closed" }});
    const bar = document.createElement("div");
    bar.style.cssText = "display:flex;align-items:center;justify-content:space-between;gap:12px;padding:10px 14px;background:#1c1c21;color:#f4f4f6;border-bottom:1px solid #35353f;font:13px/1.4 -apple-system,BlinkMacSystemFont,Segoe UI,Roboto,sans-serif;box-shadow:0 2px 8px rgba(0,0,0,0.25);";
    const msg = document.createElement("span");
    msg.style.cssText = "flex:1 1 auto;min-width:0;";
    msg.textContent = hintText || "";
    bar.appendChild(msg);
    if (showAction) {{
      const action = document.createElement("button");
      action.type = "button";
      action.textContent = onAfterError ? "Sign in" : afterLabel;
      action.style.cssText = "background:#f97316;color:#111114;border:none;border-radius:999px;padding:6px 12px;font:600 12px/1.2 -apple-system,BlinkMacSystemFont,Segoe UI,Roboto,sans-serif;cursor:pointer;flex:0 0 auto;";
      action.addEventListener("click", () => {{
        window.location.href = onAfterError && startUrl ? startUrl : afterUrl;
      }});
      bar.appendChild(action);
    }}
    const close = document.createElement("button");
    close.type = "button";
    close.textContent = "×";
    close.setAttribute("aria-label", "Dismiss");
    close.style.cssText = "background:transparent;border:none;color:#b4b4c0;font-size:18px;line-height:1;cursor:pointer;padding:0 4px;flex:0 0 auto;";
    close.addEventListener("click", () => host.remove());
    bar.appendChild(close);
    shadow.appendChild(bar);
    document.body.prepend(host);
  }}
  if (window.__iroriSignInWatcher) return;
  window.__iroriSignInWatcher = true;
  let last = "";
  let timer = null;
  const collect = () => {PAGE_TEXT};
  const notify = () => {{
    const text = collect();
    if (text && text !== last) {{
      last = text;
      try {{ window.ipc.postMessage("{IPC_PREFIX}" + JSON.stringify({{ url: location.href, text }})); }} catch (_) {{}}
    }}
  }};
  const schedule = (delay) => {{
    if (timer !== null) clearTimeout(timer);
    timer = setTimeout(() => {{ timer = null; notify(); }}, delay);
  }};
  notify();
  if (document.body) {{
    const obs = new MutationObserver(() => schedule(60));
    obs.observe(document.body, {{ childList: true, subtree: true, attributes: true, characterData: true }});
  }}
  document.addEventListener("click", () => {{ schedule(60); setTimeout(notify, 350); }}, true);
  document.addEventListener("input", () => schedule(60), true);
}})();"#
    )
}

/// Whether `text` holds what the store's login returns: the pattern's first
/// group matches something non-empty.
fn matches(re: &Regex, text: &str) -> bool {
    re.captures(text)
        .and_then(|c| c.get(1))
        .is_some_and(|m| !m.as_str().trim().is_empty())
}

/// Run the sign-in window with the given arguments (without the program name)
/// and return the exit status. Signing in or closing the window exits the
/// process directly.
pub fn main(args: impl IntoIterator<Item = String>) -> u8 {
    let mut args = args.into_iter().peekable();
    #[cfg(target_os = "linux")]
    if args.peek().is_some_and(|a| a == "--store-pane") {
        args.next();
        return store_pane::main(args);
    }
    if args.peek().is_some_and(|a| a == store::STORE_FLAG) {
        args.next();
        return store::main(args);
    }
    if args
        .peek()
        .is_some_and(|a| a == microsoft::MICROSOFT_ACCOUNT_FLAG)
    {
        args.next();
        return microsoft::main(args);
    }
    if args.peek().is_some_and(|a| a == steam::STEAM_ACCOUNT_FLAG) {
        args.next();
        return steam::main(args);
    }
    if args
        .peek()
        .is_some_and(|a| a == gamejolt::GAMEJOLT_ACCOUNT_FLAG)
    {
        args.next();
        return gamejolt::main(args);
    }
    if args
        .peek()
        .is_some_and(|a| a == battlenet::BATTLENET_ACCOUNT_FLAG)
    {
        args.next();
        return battlenet::main(args);
    }
    if args
        .peek()
        .is_some_and(|a| a == battlenet::BATTLENET_SERVICES_FLAG)
    {
        args.next();
        return battlenet::main_services(args);
    }
    let args = match parse_args(args) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("irori-sign-in: {e:#}");
            return 1;
        }
    };
    let extension_auth = args.extension_auth;
    let cleanup_dir = args.data_dir.clone();
    match run(args) {
        Ok(()) => {
            if let Err(e) = cleanup_extension_data_dir(extension_auth, cleanup_dir.as_deref()) {
                eprintln!("irori-sign-in: {e:#}");
            }
            0
        }
        Err(e) => {
            if let Err(ce) = cleanup_extension_data_dir(extension_auth, cleanup_dir.as_deref()) {
                eprintln!("irori-sign-in: {ce:#}");
            }
            eprintln!("irori-sign-in: {e:#}");
            1
        }
    }
}

fn run(args: Args) -> Result<()> {
    let re = compile_capture_regex(&args.capture)?;
    let event_loop = EventLoopBuilder::<PageEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(&args.title)
        .with_inner_size(LogicalSize::new(520., 760.))
        .with_min_inner_size(LogicalSize::new(380., 480.))
        .with_visible(false)
        .build(&event_loop)
        .context("opening the sign-in window")?;

    let navigated = event_loop.create_proxy();
    let loaded = event_loop.create_proxy();
    let ipc_proxy = event_loop.create_proxy();
    let nav_re = re.clone();
    let ipc_re = re.clone();
    let ipc_capture_url = args.capture_url.clone();
    let nav_capture_url = args.capture_url.clone();
    let load_capture_url = args.capture_url.clone();
    let extension_auth = args.extension_auth;
    let nav_allow_hosts: Option<Arc<[String]>> =
        extension_auth.then(|| Arc::from(args.allow_hosts.as_slice()));
    let popup_allow_hosts = nav_allow_hosts.clone();
    // Only explicitly supplied profiles persist. Ordinary logins remain private.
    let mut web_context = if cfg!(not(target_os = "macos"))
        && let Some(dir) = args.data_dir.clone()
    {
        Some(wry::WebContext::new(Some(dir)))
    } else {
        context::ephemeral_web_context("sign-in")
    };
    let builder = if args.data_dir.is_some() {
        match web_context.as_mut() {
            Some(ctx) => wry::WebViewBuilder::new_with_web_context(ctx),
            None => wry::WebViewBuilder::new(),
        }
    } else {
        context::incognito_builder(&mut web_context)
    };
    #[cfg(target_os = "macos")]
    let builder = context::account_profile(
        builder,
        args.data_dir.as_deref().filter(|_| !extension_auth),
    );
    let builder = builder
        .with_url(&args.url)
        .with_ipc_handler(move |req| {
            if let Some(payload) = req.body().strip_prefix(IPC_PREFIX) {
                let (url, text) = parse_ipc_page_text(payload);
                if capture_allowed_for_url(ipc_capture_url.as_deref(), url.as_deref())
                    && matches(&ipc_re, &text)
                {
                    let _ = ipc_proxy.send_event(PageEvent::Matched(text));
                }
            }
        })
        .with_navigation_handler(move |address| {
            if let Some(hosts) = nav_allow_hosts.as_deref()
                && !matches!(address.as_str(), "about:blank" | "about:srcdoc")
                && !extension_url_allowed(&address, hosts)
            {
                eprintln!("irori-sign-in: blocked navigation to {address}");
                return false;
            }
            if capture_allowed_for_url(nav_capture_url.as_deref(), Some(&address))
                && matches(&nav_re, &address)
            {
                let _ = navigated.send_event(PageEvent::Matched(address));
            }
            true
        })
        .with_on_page_load_handler(move |event, address| {
            if matches!(event, PageLoadEvent::Finished) {
                if capture_allowed_for_url(load_capture_url.as_deref(), Some(&address)) {
                    let _ = loaded.send_event(PageEvent::Matched(address.clone()));
                }
                let _ = loaded.send_event(PageEvent::Loaded(address));
            }
        })
        .with_new_window_req_handler(popups::handler_for(popup_allow_hosts));

    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix as _;
        use wry::WebViewBuilderExtUnix as _;
        let vbox = window
            .default_vbox()
            .context("the sign-in window has no container")?;
        builder.build_gtk(vbox)?
    };
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window)?;
    window.set_visible(true);

    let proxy = event_loop.create_proxy();
    let helper_js = build_page_helper_script(
        args.hint.as_deref(),
        Some(&args.url),
        args.after_sign_in.as_deref(),
        args.after_label.as_deref(),
    );
    let after_sign_in = args.after_sign_in;
    let capture_url = args.capture_url;
    let data_dir = args.data_dir;
    let mut webview = Some(webview);
    let mut current_url: Option<String> = None;
    let mut loaded_any_http = false;
    let mut visited_sony_auth = false;
    let mut auto_advanced = false;
    let mut next_check = Instant::now() + RECHECK;
    event_loop.run(move |event, _, control_flow| {
        let _keep_context = &web_context;
        match event {
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                next_check = Instant::now() + RECHECK;
                if let Some(wv) = webview.as_ref()
                    && capture_allowed_for_url(capture_url.as_deref(), current_url.as_deref())
                {
                    read_page_text(wv, re.clone(), proxy.clone());
                }
            }
            Event::UserEvent(PageEvent::Loaded(address)) => {
                if context::initial_load_failed(loaded_any_http, &address) {
                    eprintln!("irori-sign-in: sign-in page failed to load ({address})");
                    std::process::exit(1);
                }
                if context::is_http_url(&address) {
                    loaded_any_http = true;
                }
                current_url = Some(address.clone());
                if !extension_auth {
                    if is_sony_auth_url(&address) {
                        visited_sony_auth = true;
                    } else if !auto_advanced
                        && let Some(target) = after_sign_in.as_deref()
                        && should_auto_advance_after_sign_in(
                            extension_auth,
                            visited_sony_auth,
                            &address,
                            target,
                        )
                    {
                        auto_advanced = true;
                        if let Some(wv) = webview.as_ref()
                            && let Err(e) = wv.load_url(target)
                        {
                            eprintln!("irori-sign-in: advancing to after-sign-in failed: {e}");
                        }
                        return;
                    }
                }
                if let Some(wv) = webview.as_ref() {
                    if let Err(e) = wv.evaluate_script(&helper_js) {
                        eprintln!("irori-sign-in: injecting helper failed: {e}");
                    }
                    if capture_allowed_for_url(capture_url.as_deref(), Some(&address)) {
                        read_page_text(wv, re.clone(), proxy.clone());
                    }
                }
            }
            Event::UserEvent(PageEvent::Matched(text)) if matches(&re, &text) => {
                let line = serde_json::json!({ "text": text }).to_string();
                let mut out = std::io::stdout().lock();
                let _ = writeln!(out, "{line}");
                let _ = out.flush();
                drop(webview.take());
                if let Err(e) = cleanup_extension_data_dir(extension_auth, data_dir.as_deref()) {
                    eprintln!("irori-sign-in: {e:#}");
                }
                std::process::exit(0);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                drop(webview.take());
                if let Err(e) = cleanup_extension_data_dir(extension_auth, data_dir.as_deref()) {
                    eprintln!("irori-sign-in: {e:#}");
                }
                std::process::exit(i32::from(CANCELLED));
            }
            _ => {}
        }
        let now = Instant::now();
        if next_check <= now {
            next_check = now + RECHECK;
        }
        *control_flow = ControlFlow::WaitUntil(next_check);
    })
}

/// Read the loaded page's text and report it when it matches.
fn read_page_text(webview: &wry::WebView, re: Regex, proxy: EventLoopProxy<PageEvent>) {
    let result = webview.evaluate_script_with_callback(PAGE_TEXT, move |json| {
        let text = serde_json::from_str::<String>(&json).unwrap_or_default();
        if matches(&re, &text) {
            let _ = proxy.send_event(PageEvent::Matched(text));
        }
    });
    if let Err(e) = result {
        eprintln!("irori-sign-in: reading the page failed: {e}");
    }
}

/// Pages the sign-in page opens as new windows, such as "Sign in with Google".
mod popups {
    use std::sync::Arc;

    use wry::{NewWindowFeatures, NewWindowResponse};

    /// Whether a popup targeting `url` is allowed under `allow_hosts`.
    /// Without an allowlist (native store sign-in), popups remain unrestricted.
    /// In `--extension-auth` mode, only `https://` URLs whose exact host is in
    /// `--allow-hosts` may open.
    pub(crate) fn popup_url_allowed(url: &str, allow_hosts: Option<&[String]>) -> bool {
        match allow_hosts {
            None => true,
            Some(hosts) => crate::extension_url_allowed(url, hosts),
        }
    }

    pub fn handler() -> impl Fn(String, NewWindowFeatures) -> NewWindowResponse + Send + Sync {
        handler_for(None)
    }

    /// On Linux each pop-up is a window of its own, related to its opener so the
    /// two can talk, and it closes when the page closes it (`window.close()`).
    #[cfg(target_os = "linux")]
    pub fn handler_for(
        allow_hosts: Option<Arc<[String]>>,
    ) -> impl Fn(String, NewWindowFeatures) -> NewWindowResponse + Send + Sync {
        move |url, features| {
            use gtk::prelude::*;
            use webkit2gtk::{
                NavigationPolicyDecision, NavigationPolicyDecisionExt as _, PolicyDecisionExt as _,
                PolicyDecisionType, ResponsePolicyDecision, ResponsePolicyDecisionExt as _,
                URIRequestExt as _, URIResponseExt as _, WebViewExt as _,
            };

            if !popup_url_allowed(&url, allow_hosts.as_deref()) {
                eprintln!("irori-sign-in: blocked popup to {url}");
                return NewWindowResponse::Deny;
            }
            let view = webkit2gtk::WebView::with_related_view(&features.opener.webview);
            let policy_hosts = allow_hosts.clone();
            view.connect_decide_policy(move |_, decision, policy_type| {
                if let Some(hosts) = policy_hosts.as_deref()
                    && matches!(
                        policy_type,
                        PolicyDecisionType::NavigationAction | PolicyDecisionType::NewWindowAction
                    )
                    && let Some(nav) = decision.dynamic_cast_ref::<NavigationPolicyDecision>()
                {
                    let target = nav
                        .navigation_action()
                        .and_then(|action| action.request())
                        .and_then(|req| req.uri())
                        .map(|u| u.to_string())
                        .unwrap_or_default();
                    if !crate::extension_url_allowed(&target, hosts) {
                        eprintln!("irori-sign-in: blocked popup navigation to {target}");
                        decision.ignore();
                        return true;
                    }
                }
                if policy_type == PolicyDecisionType::Response
                    && let Some(resp) = decision.dynamic_cast_ref::<ResponsePolicyDecision>()
                {
                    let mime = resp
                        .response()
                        .and_then(|r| r.mime_type())
                        .map(|m| m.to_string());
                    let has_filename = resp
                        .response()
                        .and_then(|r| r.suggested_filename())
                        .is_some_and(|n| !n.is_empty());
                    let is_html =
                        matches!(mime.as_deref(), Some("text/html" | "application/xhtml+xml"));
                    if !resp.is_mime_type_supported() || (has_filename && !is_html) {
                        decision.download();
                        return true;
                    }
                }
                false
            });
            let window = gtk::Window::new(gtk::WindowType::Toplevel);
            window.set_title(&url);
            window.set_default_size(500, 680);
            window.add(&view);
            let closing = window.clone();
            view.connect_close(move |_| {
                // SAFETY: The window only hosts this page, which asked to close.
                #[expect(unsafe_code, reason = "WebKitGTK/GTK window destroy FFI")]
                unsafe {
                    closing.destroy()
                };
            });
            let shown = window.clone();
            view.connect_ready_to_show(move |_| shown.show_all());
            NewWindowResponse::Create { webview: view }
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn handler_for(
        allow_hosts: Option<Arc<[String]>>,
    ) -> impl Fn(String, NewWindowFeatures) -> NewWindowResponse + Send + Sync {
        move |url, _| {
            if !popup_url_allowed(&url, allow_hosts.as_deref()) {
                eprintln!("irori-sign-in: blocked popup to {url}");
                return NewWindowResponse::Deny;
            }
            NewWindowResponse::Allow
        }
    }
}

/// The menu bar: on macOS a page only gets Cut, Copy, Paste and the other
/// editing keys through menu items that carry them.
#[cfg(target_os = "macos")]
mod menu;

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

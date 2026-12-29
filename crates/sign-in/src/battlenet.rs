//! The Battle.net sign-in window: Blizzard's official account sign-in flow on
//! `account.battle.net` in an incognito native WebView (WebKitGTK, WKWebView,
//! or WebView2) with popup support for OAuth providers (Google, Apple, Xbox,
//! PlayStation, Steam).
//!
//! Irori never reads password inputs.
//!
//! Two modes are supported:
//! - `--battlenet-account`: signs into `account.battle.net`, probes `/api/`
//!   with `credentials: "include"` once past login/OAuth paths, prints
//!   `{"text": "{\"cookies\":[...]}"}` to stdout, and exits 0.
//! - `--battlenet-services`: opens Blizzard's official external-challenge
//!   sign-in page (`?externalChallenge=login&app=app`) or a trusted Battle.net
//!   checkpoint `--url` (such as `/login/challenge/`), watches navigations on
//!   trusted Battle.net hosts (or loopback grant redirects) for `?ST=<token>`,
//!   optionally attaches `account.battle.net` cookies if present, prints
//!   `{"text": "{\"st_token\":\"...\",\"cookies\":[...]}"}` to stdout, and
//!   exits 0.
//!
//! Closing the window without signing in exits 2; bad arguments exit 1.
//!
//! Usage:
//! - `irori-sign-in --battlenet-account [--url <url>] [--title <window title>]`
//! - `irori-sign-in --battlenet-services [--url <url>] [--title <window title>]`

use std::io::Write as _;
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use serde_json::json;
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{PageLoadEvent, WebView};

use crate::{CANCELLED, RECHECK};

/// First argument that runs the Battle.net web sign-in window.
pub const BATTLENET_ACCOUNT_FLAG: &str = "--battlenet-account";

/// First argument that runs the Battle.net Login Services (`ST=` token)
/// sign-in window or checkpoint challenge window.
pub const BATTLENET_SERVICES_FLAG: &str = "--battlenet-services";

const DEFAULT_URL: &str = "https://account.battle.net/oauth2/authorization/account-settings";
const SERVICES_DEFAULT_URL: &str =
    "https://us.account.battle.net/login/en/?externalChallenge=login&app=app";
const COOKIE_URL: &str = "https://account.battle.net/";
const ACCOUNT_HOST: &str = "account.battle.net";
const IPC_AUTHED: &str = "battlenet_authed";

/// Runs inside the page on load / periodic checks in `--battlenet-account`
/// mode. Exits early on any host other than `account.battle.net` (e.g. during
/// OAuth provider flows) or while still on `/login`, `/oauth2`, or `/callback`.
/// Probes `/api/` with `credentials: "include"` and posts `battlenet_authed`
/// over IPC once `authenticated === true`. Never inspects password or form
/// inputs.
const CHECK_AUTH_SCRIPT: &str = r#"(() => {
  if (window.__iroriBnetChecking || window.__iroriBnetAuthed) return;
  if (location.protocol !== "https:") return;
  const host = (location.hostname || "").toLowerCase();
  if (host !== "account.battle.net") return;
  const path = (location.pathname || "/").toLowerCase();
  const isSignInPath = (prefix) => path === prefix || path.startsWith(prefix + "/");
  if (isSignInPath("/login") || isSignInPath("/oauth2") || isSignInPath("/callback")) return;
  window.__iroriBnetChecking = true;
  fetch("/api/", { credentials: "include", headers: { "Accept": "application/json" } })
    .then(r => r.ok ? r.json() : null)
    .then(d => {
      if (d && d.authenticated === true) {
        window.__iroriBnetAuthed = true;
        try { window.ipc.postMessage("battlenet_authed"); } catch (_) {}
      }
    })
    .catch(() => {})
    .finally(() => { window.__iroriBnetChecking = false; });
})();"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Account,
    Services,
}

#[derive(Debug, PartialEq, Eq)]
struct Args {
    url: String,
    title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionCookie {
    name: String,
    value: String,
    domain: String,
    path: String,
    secure: bool,
    http_only: bool,
    expires: Option<i64>,
}

fn parse_args_for(mode: Mode, args: impl IntoIterator<Item = String>) -> Result<Args> {
    let (mut url, mut title) = (None, None);
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let value = |it: &mut dyn Iterator<Item = String>| {
            it.next().with_context(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--url" => url = Some(value(&mut it)?),
            "--title" => title = Some(value(&mut it)?),
            other => bail!("unknown argument {other}"),
        }
    }
    let default_url = match mode {
        Mode::Account => DEFAULT_URL,
        Mode::Services => SERVICES_DEFAULT_URL,
    };
    let url = url.unwrap_or_else(|| default_url.into());
    if !is_trusted(&url) {
        bail!("--url must be an https address on Battle.net");
    }
    Ok(Args {
        url,
        title: title.unwrap_or_else(|| "Sign in to Battle.net".into()),
    })
}

fn host_of(url: &str) -> Option<String> {
    let scheme = url.get(..8)?;
    if !scheme.eq_ignore_ascii_case("https://") {
        return None;
    }
    let rest = url.get(8..)?;
    let authority = rest.split_once(['/', '?', '#']).map_or(rest, |(a, _)| a);
    if authority.is_empty() || authority.contains(['@', ':', '\\']) {
        return None;
    }
    Some(authority.to_ascii_lowercase())
}

fn is_account_ipc_origin(uri: &str) -> bool {
    host_of(uri).as_deref() == Some(ACCOUNT_HOST)
}

fn is_https_navigation(url: &str) -> bool {
    let (Some(scheme), Some(rest)) = (url.get(..8), url.get(8..)) else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https://") {
        return false;
    }
    let authority = rest.split_once(['/', '?', '#']).map_or(rest, |(a, _)| a);
    !authority.is_empty() && !authority.contains(['@', '\\'])
}

/// Allow HTTPS pages (Battle.net and OAuth providers), `about:blank`,
/// `about:srcdoc`, and `blob:https://...` challenge frames; block `file:`,
/// `data:`, `javascript:`, `battlenet:`, and non-HTTPS schemes.
fn is_navigation_allowed(url: &str) -> bool {
    if url == "about:blank" || url == "about:srcdoc" {
        return true;
    }
    if url
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("blob:"))
    {
        return url.get(5..).is_some_and(is_https_navigation);
    }
    is_https_navigation(url)
}

fn is_valid_subdomain_prefix(prefix: &str) -> bool {
    !prefix.is_empty()
        && !prefix.starts_with('.')
        && !prefix.ends_with('.')
        && !prefix.contains("..")
        && prefix
            .split('.')
            .all(|label| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-'))
        && prefix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
}

fn is_domain_or_subdomain(host: &str, base: &str) -> bool {
    if host == base {
        return true;
    }
    let Some(prefix) = host.strip_suffix(base) else {
        return false;
    };
    let Some(sub) = prefix.strip_suffix('.') else {
        return false;
    };
    is_valid_subdomain_prefix(sub)
}

fn is_trusted_host(host: &str) -> bool {
    host == ACCOUNT_HOST || is_domain_or_subdomain(host, "battle.net")
}

fn is_trusted(url: &str) -> bool {
    host_of(url).is_some_and(|host| is_trusted_host(&host))
}

fn is_valid_port_suffix(tail: &str) -> bool {
    tail.strip_prefix(':')
        .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `url` is a loopback HTTP grant redirect (such as
/// `http://localhost:0/?ST=...`) used by Blizzard's desktop external-challenge
/// login flow.
fn is_loopback_grant_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split_once(['/', '?', '#']).map_or(rest, |(a, _)| a);
    if authority.is_empty() || authority.contains(['@', '\\']) {
        return false;
    }
    let host = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, tail)) = after_open.split_once(']') else {
            return false;
        };
        if !tail.is_empty() && !is_valid_port_suffix(tail) {
            return false;
        }
        ipv6
    } else if let Some((h, port)) = authority.split_once(':') {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        h
    } else {
        authority
    };
    let normalized = host.trim_end_matches('.').to_ascii_lowercase();
    matches!(normalized.as_str(), "localhost" | "127.0.0.1" | "::1")
}

/// Validates a Battle.net `ST` login token: 16..=128 ASCII alphanumeric or `-`
/// characters.
fn is_valid_st_token(token: &str) -> bool {
    (16..=128).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Extracts a valid `ST=<token>` query parameter from a trusted Battle.net
/// HTTPS URL or loopback desktop grant redirect.
fn extract_st_token(url: &str) -> Option<String> {
    if !is_trusted(url) && !is_loopback_grant_url(url) {
        return None;
    }
    let without_fragment = url.split('#').next()?;
    let (_, query) = without_fragment.split_once('?')?;
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("ST="))
        .filter(|token| is_valid_st_token(token))
        .map(str::to_string)
}

fn is_cookie_domain_allowed(domain: &str) -> bool {
    let normalized = domain.trim().trim_start_matches('.').to_ascii_lowercase();
    is_domain_or_subdomain(&normalized, "battle.net")
        || is_domain_or_subdomain(&normalized, "blizzard.com")
}

fn is_valid_cookie_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b';' | b'=' | b',' | b'"' | b'\\'))
}

fn is_valid_cookie_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 8192
        && value.bytes().all(|b| !b.is_ascii_control() && b != b';')
}

fn filter_session_cookies(cookies: &[SessionCookie]) -> Vec<serde_json::Value> {
    let mut kept: Vec<SessionCookie> = Vec::new();
    for cookie in cookies {
        let name = cookie.name.trim();
        let value = cookie.value.trim();
        let domain = cookie.domain.trim();
        let path = if cookie.path.starts_with('/') {
            cookie.path.as_str()
        } else {
            "/"
        };
        if !is_valid_cookie_name(name)
            || !is_valid_cookie_value(value)
            || !is_cookie_domain_allowed(domain)
        {
            continue;
        }
        let domain_lower = domain.to_ascii_lowercase();
        kept.retain(|existing| {
            !(existing.name == name
                && existing.domain.eq_ignore_ascii_case(&domain_lower)
                && existing.path == path)
        });
        kept.push(SessionCookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: domain_lower,
            path: path.to_string(),
            secure: cookie.secure,
            http_only: cookie.http_only,
            expires: cookie.expires,
        });
    }
    kept.into_iter()
        .map(|c| {
            let mut obj = serde_json::Map::new();
            obj.insert("name".into(), json!(c.name));
            obj.insert("value".into(), json!(c.value));
            obj.insert("domain".into(), json!(c.domain));
            obj.insert("path".into(), json!(c.path));
            obj.insert("secure".into(), json!(c.secure));
            obj.insert("http_only".into(), json!(c.http_only));
            if let Some(expires) = c.expires {
                obj.insert("expires".into(), json!(expires));
            }
            serde_json::Value::Object(obj)
        })
        .collect()
}

fn build_payload(cookies: &[SessionCookie]) -> Option<String> {
    let items = filter_session_cookies(cookies);
    if items.is_empty() {
        return None;
    }
    Some(json!({ "cookies": items }).to_string())
}

fn build_services_payload(st_token: &str, cookies: &[SessionCookie]) -> Option<String> {
    if !is_valid_st_token(st_token) {
        return None;
    }
    let items = filter_session_cookies(cookies);
    Some(json!({ "st_token": st_token, "cookies": items }).to_string())
}

fn read_session_cookies(webview: &WebView) -> Vec<SessionCookie> {
    let cookies = webview
        .cookies()
        .or_else(|_| webview.cookies_for_url(COOKIE_URL));
    let Ok(cookies) = cookies else {
        return Vec::new();
    };
    cookies.iter().map(session_cookie).collect()
}

fn session_cookie(cookie: &wry::cookie::Cookie<'_>) -> SessionCookie {
    SessionCookie {
        name: cookie.name().to_string(),
        value: cookie.value().to_string(),
        domain: cookie_scope(cookie.domain().unwrap_or(ACCOUNT_HOST)),
        path: cookie.path().unwrap_or("/").to_string(),
        secure: cookie.secure().unwrap_or(false),
        http_only: cookie.http_only().unwrap_or(false),
        expires: cookie.expires_datetime().map(|dt| dt.unix_timestamp()),
    }
}

/// `Cookie::domain` strips the leading dot that marks a cookie as shared with
/// subdomains. Blizzard sets its login cookies (`web.id`, `JSESSIONID`) on the
/// whole site, so put the dot back there, or they never reach
/// `account.battle.net`.
fn cookie_scope(domain: &str) -> String {
    let host = domain.trim_start_matches('.').to_ascii_lowercase();
    if matches!(host.as_str(), "battle.net" | "blizzard.com") {
        format!(".{host}")
    } else {
        host
    }
}

fn read_session_payload(webview: &WebView) -> Option<String> {
    let items = read_session_cookies(webview);
    build_payload(&items)
}

fn poll_sign_in(webview: &WebView, mode: Mode, authenticated: bool) {
    match mode {
        Mode::Account => {
            if authenticated {
                if let Some(payload) = read_session_payload(webview) {
                    emit_payload_and_exit(&payload);
                }
            } else if let Err(e) = webview.evaluate_script(CHECK_AUTH_SCRIPT) {
                eprintln!("irori-sign-in: checking Battle.net auth state failed: {e}");
            }
        }
        Mode::Services => {
            if let Ok(address) = webview.url()
                && let Some(token) = extract_st_token(&address)
            {
                let cookies = read_session_cookies(webview);
                if let Some(payload) = build_services_payload(&token, &cookies) {
                    emit_payload_and_exit(&payload);
                }
            }
        }
    }
}

fn emit_payload_and_exit(payload: &str) -> ! {
    let line = json!({ "text": payload }).to_string();
    let mut out = std::io::stdout().lock();
    if let Err(e) = writeln!(out, "{line}").and_then(|()| out.flush()) {
        eprintln!("irori-sign-in: writing Battle.net sign-in output failed: {e}");
        std::process::exit(1);
    }
    std::process::exit(0);
}

#[derive(Debug)]
enum PageEvent {
    Loaded,
    Authenticated,
    StToken(String),
}

pub(crate) fn main(args: impl IntoIterator<Item = String>) -> u8 {
    run_entry(Mode::Account, args)
}

pub(crate) fn main_services(args: impl IntoIterator<Item = String>) -> u8 {
    run_entry(Mode::Services, args)
}

fn run_entry(mode: Mode, args: impl IntoIterator<Item = String>) -> u8 {
    let args = match parse_args_for(mode, args) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("irori-sign-in: {e:#}");
            return 1;
        }
    };
    match run(mode, args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("irori-sign-in: {e:#}");
            1
        }
    }
}

fn run(mode: Mode, args: Args) -> Result<()> {
    let event_loop = EventLoopBuilder::<PageEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(&args.title)
        .with_inner_size(LogicalSize::new(560., 760.))
        .with_min_inner_size(LogicalSize::new(400., 520.))
        .build(&event_loop)
        .context("opening the Battle.net sign-in window")?;

    let loaded = event_loop.create_proxy();
    let nav_proxy = event_loop.create_proxy();
    let ipc_proxy = event_loop.create_proxy();
    let mut web_context = crate::context::ephemeral_web_context("battlenet");
    let builder = crate::context::incognito_builder(&mut web_context)
        .with_url(&args.url)
        .with_ipc_handler(move |req| {
            if mode == Mode::Account
                && req.body() == IPC_AUTHED
                && is_account_ipc_origin(&req.uri().to_string())
                && let Err(e) = ipc_proxy.send_event(PageEvent::Authenticated)
            {
                eprintln!("irori-sign-in: reporting Battle.net authentication failed: {e}");
            }
        })
        .with_navigation_handler(move |address| {
            if mode == Mode::Services
                && let Some(token) = extract_st_token(&address)
            {
                if let Err(e) = nav_proxy.send_event(PageEvent::StToken(token)) {
                    eprintln!("irori-sign-in: reporting Battle.net login token failed: {e}");
                }
                return false;
            }
            is_navigation_allowed(&address)
        })
        .with_on_page_load_handler(move |event, address| match mode {
            Mode::Account => {
                if matches!(event, PageLoadEvent::Finished)
                    && let Err(e) = loaded.send_event(PageEvent::Loaded)
                {
                    eprintln!("irori-sign-in: reporting Battle.net page load failed: {e}");
                }
            }
            Mode::Services => {
                if let Some(token) = extract_st_token(&address)
                    && let Err(e) = loaded.send_event(PageEvent::StToken(token))
                {
                    eprintln!("irori-sign-in: reporting Battle.net login token failed: {e}");
                }
            }
        })
        .with_new_window_req_handler(crate::popups::handler());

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

    #[cfg(target_os = "macos")]
    let _menu = crate::menu::install(&serde_json::Map::new());

    let mut authenticated = false;
    let mut next_check = Instant::now() + RECHECK;
    event_loop.run(move |event, _, control_flow| {
        let _keep_context = &web_context;
        match event {
            Event::UserEvent(PageEvent::StToken(token)) if mode == Mode::Services => {
                let cookies = read_session_cookies(&webview);
                if let Some(payload) = build_services_payload(&token, &cookies) {
                    emit_payload_and_exit(&payload);
                }
            }
            Event::UserEvent(PageEvent::Authenticated) if mode == Mode::Account => {
                authenticated = true;
                if let Some(payload) = read_session_payload(&webview) {
                    emit_payload_and_exit(&payload);
                }
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                next_check = Instant::now() + RECHECK;
                poll_sign_in(&webview, mode, authenticated);
            }
            Event::UserEvent(PageEvent::Loaded) => {
                poll_sign_in(&webview, mode, authenticated);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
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

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_ST: &str = "US-0123456789abcdef0123456789abcdef-123456789";

    fn account_args(list: &[&str]) -> Result<Args> {
        parse_args_for(Mode::Account, list.iter().map(|s| s.to_string()))
    }

    fn services_args(list: &[&str]) -> Result<Args> {
        parse_args_for(Mode::Services, list.iter().map(|s| s.to_string()))
    }

    fn cookie(name: &str, value: &str, domain: &str) -> SessionCookie {
        SessionCookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: domain.to_string(),
            path: "/".to_string(),
            secure: true,
            http_only: true,
            expires: None,
        }
    }

    #[test]
    fn keeps_site_wide_cookies_shared_with_subdomains() {
        let domain_of = |domain: &str| {
            let cookie = wry::cookie::Cookie::build(("web.id", "v")).domain(domain.to_string());
            session_cookie(&cookie.build()).domain
        };
        assert_eq!(domain_of(".battle.net"), ".battle.net");
        assert_eq!(domain_of(".blizzard.com"), ".blizzard.com");
        assert_eq!(domain_of("account.battle.net"), "account.battle.net");
        assert_eq!(domain_of("oauth.battle.net"), "oauth.battle.net");
    }

    #[test]
    fn parses_arguments_and_validates_trusted_hosts() {
        let default = account_args(&[]).expect("default account args");
        assert_eq!(default.url, DEFAULT_URL);
        assert_eq!(default.title, "Sign in to Battle.net");

        let custom = account_args(&[
            "--url",
            "https://us.account.battle.net/login/en/",
            "--title",
            "Battle.net",
        ])
        .expect("custom account args");
        assert_eq!(custom.url, "https://us.account.battle.net/login/en/");
        assert_eq!(custom.title, "Battle.net");

        assert!(is_trusted(
            "https://account.battle.net/oauth2/authorization/account-settings"
        ));
        assert!(is_trusted("https://eu.battle.net/login/"));
        assert!(is_trusted("https://battle.net/"));

        assert!(account_args(&["--url", "http://account.battle.net/login"]).is_err());
        assert!(account_args(&["--url", "https://evil.example/login"]).is_err());
        assert!(account_args(&["--url", "https://evilbattle.net/login"]).is_err());
        assert!(account_args(&["--url", "https://account.battle.net.evil.example/"]).is_err());
        assert!(account_args(&["--url", "https://user@account.battle.net/"]).is_err());
        assert!(account_args(&["--url", "https://account.battle.net:8443/"]).is_err());
        assert!(account_args(&["--url", "https://.battle.net/"]).is_err());
        assert!(account_args(&["--url", "https://foo..battle.net/"]).is_err());
        assert!(account_args(&["--url"]).is_err());
        assert!(account_args(&["--bogus"]).is_err());
    }

    #[test]
    fn parses_services_arguments_and_checkpoint_urls() {
        assert_eq!(BATTLENET_SERVICES_FLAG, "--battlenet-services");

        let default = services_args(&[]).expect("default services args");
        assert_eq!(default.url, SERVICES_DEFAULT_URL);
        assert_eq!(default.title, "Sign in to Battle.net");

        let checkpoint = services_args(&[
            "--url",
            "https://us.account.battle.net/login/challenge/abc123?app=app",
            "--title",
            "Verify Battle.net sign-in",
        ])
        .expect("checkpoint url");
        assert_eq!(
            checkpoint.url,
            "https://us.account.battle.net/login/challenge/abc123?app=app"
        );
        assert_eq!(checkpoint.title, "Verify Battle.net sign-in");

        assert!(services_args(&["--url", "http://localhost:0/?ST=US-0123456789abcdef"]).is_err());
        assert!(services_args(&["--url", "https://evil.example/login/challenge/"]).is_err());
    }

    #[test]
    fn extracts_st_token_from_trusted_and_loopback_grants_only() {
        for url in [
            format!("https://account.battle.net/?ST={SAMPLE_ST}&flowTrackingId=x#top"),
            format!("https://us.account.battle.net/login/en/?app=app&ST={SAMPLE_ST}"),
            format!("https://eu.account.battle.net/login/challenge/?ST={SAMPLE_ST}"),
            format!("http://localhost:0/?ST={SAMPLE_ST}"),
            format!("http://localhost/?ST={SAMPLE_ST}&app=app"),
            format!("http://127.0.0.1:0/?ST={SAMPLE_ST}"),
            format!("http://[::1]:0/?ST={SAMPLE_ST}"),
        ] {
            assert_eq!(
                extract_st_token(&url).as_deref(),
                Some(SAMPLE_ST),
                "expected token from {url}"
            );
        }

        let too_long = "A".repeat(129);
        for url in [
            "https://account.battle.net/".to_string(),
            "https://account.battle.net/?ST=".to_string(),
            "https://account.battle.net/?ST=short-123".to_string(),
            format!("https://account.battle.net/?ST={too_long}"),
            "https://account.battle.net/?ST=US-01%220123456789abcdef".to_string(),
            format!("https://account.battle.net/?LAST={SAMPLE_ST}"),
            format!("https://account.battle.net/#ST={SAMPLE_ST}"),
            format!("http://account.battle.net/?ST={SAMPLE_ST}"),
            format!("https://evil.example/?ST={SAMPLE_ST}"),
            format!("https://battle.net.evil.example/?ST={SAMPLE_ST}"),
            format!("http://localhost.evil.example/?ST={SAMPLE_ST}"),
            format!("http://user@localhost:0/?ST={SAMPLE_ST}"),
        ] {
            assert_eq!(extract_st_token(&url), None, "must reject {url}");
        }
    }

    #[test]
    fn builds_filtered_deduplicated_cookie_payload() {
        let payload = build_payload(&[
            cookie("SESSION", "old-val", "account.battle.net"),
            cookie("SESSION", "new-val", "ACCOUNT.BATTLE.NET"),
            cookie("BA-tassadar", "abc123", ".battle.net"),
            cookie("blz_pref", "enUS", ".blizzard.com"),
            cookie("oauth_other", "drop-me", "accounts.google.com"),
            cookie("bad;name", "val", "account.battle.net"),
            cookie("badval", "a;b", "account.battle.net"),
            cookie("empty", "   ", "account.battle.net"),
        ])
        .expect("valid payload");

        let parsed: serde_json::Value = serde_json::from_str(&payload).expect("valid json");
        let list = parsed["cookies"].as_array().expect("cookies array");
        assert_eq!(list.len(), 3);
        assert_eq!(list[0]["name"], "SESSION");
        assert_eq!(list[0]["value"], "new-val");
        assert_eq!(list[0]["domain"], "account.battle.net");
        assert_eq!(list[0]["path"], "/");
        assert_eq!(list[0]["secure"], true);
        assert_eq!(list[0]["http_only"], true);
        assert_eq!(list[1]["name"], "BA-tassadar");
        assert_eq!(list[1]["domain"], ".battle.net");
        assert_eq!(list[2]["name"], "blz_pref");
        assert_eq!(list[2]["domain"], ".blizzard.com");

        assert_eq!(build_payload(&[]), None);
        assert_eq!(
            build_payload(&[cookie("third_party", "val", "example.com")]),
            None
        );
    }

    #[test]
    fn builds_services_payload_with_st_token_and_optional_cookies() {
        let with_cookies = build_services_payload(
            SAMPLE_ST,
            &[
                cookie("SESSION", "val1", "account.battle.net"),
                cookie("third_party", "drop", "example.com"),
            ],
        )
        .expect("services payload with cookies");
        let parsed: serde_json::Value = serde_json::from_str(&with_cookies).expect("valid json");
        assert_eq!(parsed["st_token"], SAMPLE_ST);
        let list = parsed["cookies"].as_array().expect("cookies array");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["name"], "SESSION");

        let without_cookies =
            build_services_payload(SAMPLE_ST, &[]).expect("services payload without cookies");
        let parsed_empty: serde_json::Value =
            serde_json::from_str(&without_cookies).expect("valid json");
        assert_eq!(parsed_empty["st_token"], SAMPLE_ST);
        assert_eq!(parsed_empty["cookies"], json!([]));

        assert_eq!(build_services_payload("too-short", &[]), None);
        assert_eq!(
            build_services_payload("US-invalid_underscore_123456", &[]),
            None
        );
    }

    #[test]
    fn auth_probe_never_reads_password_inputs_and_guards_origin() {
        assert!(CHECK_AUTH_SCRIPT.contains(r#"host !== "account.battle.net""#));
        assert!(CHECK_AUTH_SCRIPT.contains(r#"fetch("/api/""#));
        assert!(CHECK_AUTH_SCRIPT.contains(r#"credentials: "include""#));
        assert!(CHECK_AUTH_SCRIPT.contains("d.authenticated === true"));
        assert!(!CHECK_AUTH_SCRIPT.contains("password"));
        assert!(!CHECK_AUTH_SCRIPT.contains("querySelector"));
    }

    #[test]
    fn enforces_ipc_origin_navigation_policy_and_cookie_expiry() {
        assert!(is_account_ipc_origin("https://account.battle.net/overview"));
        assert!(is_account_ipc_origin("HTTPS://ACCOUNT.BATTLE.NET/"));
        assert!(!is_account_ipc_origin(
            "https://us.account.battle.net/login/en/"
        ));
        assert!(!is_account_ipc_origin(
            "https://accounts.google.com/o/oauth2"
        ));
        assert!(!is_account_ipc_origin("http://account.battle.net/overview"));

        for allowed in [
            "https://us.account.battle.net/login/en/",
            "https://accounts.google.com/signin",
            "about:blank",
            "about:srcdoc",
            "blob:https://us.account.battle.net/1234-5678",
        ] {
            assert!(is_navigation_allowed(allowed), "should allow {allowed}");
        }
        for blocked in [
            "http://localhost:0/",
            "http://example.com/",
            "file:///etc/passwd",
            "data:text/html,hi",
            "javascript:alert(1)",
            "battlenet://launch",
            "blob:http://example.com/1234",
            "blob:blob:https://account.battle.net/1234",
        ] {
            assert!(!is_navigation_allowed(blocked), "should block {blocked}");
        }

        let mut c = cookie("bnet.pam", "tok", ".battle.net");
        c.path = "/login".to_string();
        c.expires = Some(1_900_000_000);
        let payload = build_payload(&[c]).expect("payload with expiry");
        let parsed: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(parsed["cookies"][0]["path"], "/login");
        assert_eq!(parsed["cookies"][0]["expires"], 1_900_000_000);
    }
}

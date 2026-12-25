//! The Game Jolt sign-in window: Game Jolt's official sign-in page on
//! `gamejolt.com/login` in an incognito native WebView (WebKitGTK, WKWebView,
//! or WebView2) with popup support for OAuth providers (Google, etc.).
//!
//! Because `gamejolt.com` sets an anonymous `frontend` cookie before login,
//! this window verifies authentication by probing `/site-api/web/touch` from
//! the `gamejolt.com` origin once navigation leaves `/login` and `/auth`. Only
//! when `user.id` is present does it read the `frontend` cookie through `wry`'s
//! native cookie manager, print `{"text": "{\"frontend\":\"...\"}"}` to stdout,
//! and exit 0. Closing the window without signing in exits 2.
//!
//! Usage: irori-sign-in --gamejolt-account [--url <url>] [--title <window title>]

use std::io::Write as _;
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use serde_json::json;
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{PageLoadEvent, WebView};

use crate::{CANCELLED, RECHECK, context};

/// First argument that runs the Game Jolt web sign-in window.
pub const GAMEJOLT_ACCOUNT_FLAG: &str = "--gamejolt-account";

const DEFAULT_URL: &str = "https://gamejolt.com/login";
const COOKIE_URL: &str = "https://gamejolt.com/";
const TRUSTED_HOSTS: &[&str] = &["gamejolt.com", "www.gamejolt.com"];
const IPC_AUTHED: &str = "gamejolt_authed";

/// Runs inside the page on load / periodic checks. Exits early on any host
/// other than `gamejolt.com` (e.g. during Google OAuth) or while still on
/// `/login` / `/auth`. Calls `/site-api/web/touch` with credentials and posts
/// `gamejolt_authed` over IPC once `user.id` is populated.
const CHECK_AUTH_SCRIPT: &str = r#"(() => {
  if (window.__iroriGjChecking || window.__iroriGjAuthed) return;
  const host = (location.hostname || "").toLowerCase();
  if (host !== "gamejolt.com" && host !== "www.gamejolt.com") return;
  const path = (location.pathname || "").toLowerCase();
  if (path.startsWith("/login") || path.startsWith("/auth")) return;
  window.__iroriGjChecking = true;
  fetch("/site-api/web/touch", { credentials: "include", headers: { "Accept": "application/json" } })
    .then(r => r.ok ? r.json() : null)
    .then(d => {
      if (d && d.user && d.user.id) {
        window.__iroriGjAuthed = true;
        try { window.ipc.postMessage("gamejolt_authed"); } catch (_) {}
      }
    })
    .catch(() => {})
    .finally(() => { window.__iroriGjChecking = false; });
})();"#;

#[derive(Debug, PartialEq, Eq)]
struct Args {
    url: String,
    title: String,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args> {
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
    let url = url.unwrap_or_else(|| DEFAULT_URL.into());
    if !is_trusted(&url) {
        bail!("--url must be an https address on Game Jolt");
    }
    Ok(Args {
        url,
        title: title.unwrap_or_else(|| "Sign in to Game Jolt".into()),
    })
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split_once(['/', '?', '#']).map_or(rest, |(a, _)| a);
    if authority.is_empty() || authority.contains(['@', ':', '\\']) {
        return None;
    }
    Some(authority.to_ascii_lowercase())
}

fn is_trusted(url: &str) -> bool {
    host_of(url).is_some_and(|host| TRUSTED_HOSTS.contains(&host.as_str()))
}

fn build_payload(frontend: &str) -> Option<String> {
    let token = frontend.trim();
    if token.len() < 16 || token.len() > 128 {
        return None;
    }
    if !token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    Some(json!({ "frontend": token }).to_string())
}

fn read_frontend_payload(webview: &WebView) -> Option<String> {
    let cookies = webview.cookies_for_url(COOKIE_URL).ok()?;
    let value = cookies
        .iter()
        .find(|c| c.name() == "frontend")
        .map(|c| c.value())?;
    build_payload(value)
}

#[derive(Debug)]
enum PageEvent {
    Loaded(String),
    Authenticated,
}

pub(crate) fn main(args: impl IntoIterator<Item = String>) -> u8 {
    let args = match parse_args(args) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("irori-sign-in: {e:#}");
            return 1;
        }
    };
    match run(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("irori-sign-in: {e:#}");
            1
        }
    }
}

fn run(args: Args) -> Result<()> {
    let event_loop = EventLoopBuilder::<PageEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(&args.title)
        .with_inner_size(LogicalSize::new(560., 760.))
        .with_min_inner_size(LogicalSize::new(400., 520.))
        .with_visible(false)
        .build(&event_loop)
        .context("opening the Game Jolt sign-in window")?;

    let loaded = event_loop.create_proxy();
    let ipc_proxy = event_loop.create_proxy();
    let mut web_context = context::ephemeral_web_context("gamejolt");
    let builder = context::incognito_builder(&mut web_context)
        .with_url(&args.url)
        .with_ipc_handler(move |req| {
            if req.body() == IPC_AUTHED {
                let _ = ipc_proxy.send_event(PageEvent::Authenticated);
            }
        })
        .with_on_page_load_handler(move |event, address| {
            if matches!(event, PageLoadEvent::Finished) {
                let _ = loaded.send_event(PageEvent::Loaded(address));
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
    window.set_visible(true);

    let mut loaded_any_http = false;
    event_loop.run(move |event, _, control_flow| {
        let _keep_context = &web_context;
        *control_flow = ControlFlow::WaitUntil(Instant::now() + RECHECK);
        match event {
            Event::UserEvent(PageEvent::Authenticated) => {
                if let Some(payload) = read_frontend_payload(&webview) {
                    let line = json!({ "text": payload }).to_string();
                    let mut out = std::io::stdout().lock();
                    let _ = writeln!(out, "{line}");
                    let _ = out.flush();
                    std::process::exit(0);
                }
            }
            Event::UserEvent(PageEvent::Loaded(address)) => {
                if context::initial_load_failed(loaded_any_http, &address) {
                    eprintln!("irori-sign-in: Game Jolt sign-in page failed to load ({address})");
                    std::process::exit(1);
                }
                if context::is_http_url(&address) {
                    loaded_any_http = true;
                }
                if let Err(err) = webview.evaluate_script(CHECK_AUTH_SCRIPT) {
                    eprintln!("irori-sign-in: checking Game Jolt auth failed: {err}");
                }
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if let Err(err) = webview.evaluate_script(CHECK_AUTH_SCRIPT) {
                    eprintln!("irori-sign-in: checking Game Jolt auth failed: {err}");
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                std::process::exit(i32::from(CANCELLED));
            }
            _ => {}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_arguments_and_rejects_untrusted_urls() {
        let default = args(&[]).expect("default args");
        assert_eq!(default.url, DEFAULT_URL);
        assert_eq!(default.title, "Sign in to Game Jolt");

        let custom = args(&[
            "--url",
            "https://gamejolt.com/login?redirect=/library",
            "--title",
            "Game Jolt",
        ])
        .expect("custom args");
        assert_eq!(custom.url, "https://gamejolt.com/login?redirect=/library");
        assert_eq!(custom.title, "Game Jolt");

        assert!(args(&["--url", "https://evil.example/login"]).is_err());
        assert!(args(&["--url", "http://gamejolt.com/login"]).is_err());
    }

    #[test]
    fn validates_frontend_cookie_payload() {
        assert_eq!(
            build_payload("0vsgnbk7opnjofqpf68kpl9n26").as_deref(),
            Some(r#"{"frontend":"0vsgnbk7opnjofqpf68kpl9n26"}"#)
        );
        assert_eq!(build_payload("short"), None);
        assert_eq!(build_payload("bad;cookie=value123456"), None);
    }
}

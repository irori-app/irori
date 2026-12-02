//! The store window: a store's website in a window of its own, with a toolbar
//! (back, forward, reload, the store's home, the address, open in the
//! browser), so a user can browse and buy without leaving Irori.
//!
//! Started with [`STORE_FLAG`] first. Unlike signing in, the store keeps its
//! cookies between windows, in `--profile` (on macOS 14 and later a data store
//! named after it; older macOS versions use the default one).
//!
//! It talks to Irori in JSON lines. On stdin, `{"open": "<url>"}` shows that
//! page and brings the window forward. On stdout, `{"external": "<url>"}` asks
//! Irori to open the page in the browser. Closing the window exits with 0.
//!
//! Usage: irori-sign-in --store --url <url> [--title <window title>]
//! [--profile <dir>] [--labels <json object>] [--download-dir <dir>]
//! [--allow-hosts <csv>]

use std::collections::HashMap;
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use serde_json::{Map, Value};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Window, WindowBuilder};
use wry::{Rect, WebView, WebViewBuilder};

/// The first argument that makes `irori-sign-in` (or Irori in its sign-in
/// mode) show a store instead of a sign-in page.
pub const STORE_FLAG: &str = "--store";

/// The toolbar's height, in logical pixels.
const TOOLBAR_HEIGHT: f64 = 44.;

const TOOLBAR_HTML: &str = include_str!("toolbar.html");

/// Lets the window follow addresses a page changes without loading (stores
/// are single-page apps) and gives it the navigation keys and mouse buttons
/// its engine leaves to the app. The page only asks the window to look:
/// the address shown is always read from the page itself.
fn page_script() -> String {
    // WebView2 handles Alt+arrows, F5 and the mouse's side buttons itself;
    // handling them again would go two pages back.
    let keys = cfg!(not(windows));
    let mouse = cfg!(target_os = "macos");
    format!(
        r#"(() => {{
  const post = (m) => {{ try {{ window.ipc.postMessage(m); }} catch (_) {{}} }};
  for (const name of ["pushState", "replaceState"]) {{
    const original = history[name];
    history[name] = function (...args) {{
      const result = original.apply(this, args);
      post("address");
      return result;
    }};
  }}
  addEventListener("popstate", () => post("address"));
  addEventListener("hashchange", () => post("address"));
  if ({mouse}) {{
    addEventListener("mouseup", (e) => {{
      if (e.button === 3) {{ e.preventDefault(); post("back"); }}
      if (e.button === 4) {{ e.preventDefault(); post("forward"); }}
    }});
  }}
  if ({keys}) {{
    const mac = navigator.platform.startsWith("Mac");
    addEventListener("keydown", (e) => {{
      const t = e.target;
      const editing = t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));
      const primary = mac ? e.metaKey : e.ctrlKey;
      let command = null;
      if (primary && e.key === "[") command = "back";
      else if (primary && e.key === "]") command = "forward";
      else if (!mac && !editing && e.altKey && e.key === "ArrowLeft") command = "back";
      else if (!mac && !editing && e.altKey && e.key === "ArrowRight") command = "forward";
      else if (e.key === "F5" || (primary && e.key.toLowerCase() === "r")) command = "reload";
      if (command) {{ e.preventDefault(); post(command); }}
    }}, true);
  }}
}})();"#
    )
}

#[derive(Debug, PartialEq, Eq)]
struct Args {
    url: String,
    title: String,
    profile: Option<PathBuf>,
    labels: Map<String, Value>,
    download_dir: Option<PathBuf>,
    allow_hosts: Vec<String>,
    capture_nexus_key: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args> {
    let (
        mut url,
        mut title,
        mut profile,
        mut labels,
        mut download_dir,
        mut allow_hosts,
        mut capture_nexus_key,
    ) = (None, None, None, Map::new(), None, Vec::new(), false);
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let value = |it: &mut dyn Iterator<Item = String>| {
            it.next().with_context(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--url" => url = Some(value(&mut it)?),
            "--title" => title = Some(value(&mut it)?),
            "--profile" => profile = Some(PathBuf::from(value(&mut it)?)),
            "--labels" => {
                labels = serde_json::from_str(&value(&mut it)?)
                    .context("--labels must be a JSON object")?;
            }
            "--download-dir" => download_dir = Some(PathBuf::from(value(&mut it)?)),
            "--allow-hosts" => {
                allow_hosts = value(&mut it)?
                    .split(',')
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            "--capture-nexus-key" => capture_nexus_key = true,
            other => bail!("unknown argument {other}"),
        }
    }
    let url = url.context("--url is required")?;
    if !is_web(&url) {
        bail!("--url must be an http or https address");
    }
    Ok(Args {
        url,
        title: title.unwrap_or_else(|| "Store".into()),
        profile,
        labels,
        download_dir,
        allow_hosts,
        capture_nexus_key,
    })
}

/// Only web pages are shown; anything else Irori sends is ignored.
fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Extract the lowercase ASCII host from an `https://` URL (rejecting embedded
/// credentials or non-HTTPS schemes).
fn https_host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = authority.split(':').next()?;
    (!host.is_empty()).then_some(host)
}

/// Check whether `url` is allowed to navigate inside the store window.
///
/// When `allow_hosts` is empty, standard web and internal document URLs
/// (`https://`, `http://`, `about:blank`, `about:srcdoc`, `blob:`, `data:`)
/// are allowed so dynamic CDN mirrors (such as Cloudflare R2 or regional file
/// servers) are never blocked during downloads, while non-web schemes stay
/// rejected.
fn navigation_allowed(url: &str, allow_hosts: &[String]) -> bool {
    if matches!(url, "about:blank" | "about:srcdoc")
        || url.starts_with("blob:")
        || url.starts_with("data:")
    {
        return true;
    }
    if allow_hosts.is_empty() {
        return is_web(url);
    }
    let Some(host) = https_host(url) else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    allow_hosts
        .iter()
        .any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}

/// Derive a safe single-segment filename inside `download_dir`, preventing
/// path traversal and collisions with any existing file.
fn safe_download_dest(download_dir: &Path, suggested: &Path, url: &str) -> PathBuf {
    let raw_name = suggested
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            url.split(['?', '#'])
                .next()?
                .rsplit('/')
                .next()
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or("download.zip");
    let clean: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = clean.trim().trim_matches('.');
    let file_name = if trimmed.is_empty() {
        "download.zip".to_string()
    } else {
        trimmed.to_string()
    };
    let direct = download_dir.join(&file_name);
    if !direct.exists() {
        return direct;
    }
    let stem = Path::new(&file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("download");
    let ext = Path::new(&file_name).extension().and_then(|s| s.to_str());
    let suffix = &uuid::Uuid::new_v4().simple().to_string()[..8];
    match ext {
        Some(ext) => download_dir.join(format!("{stem}-{suffix}.{ext}")),
        None => download_dir.join(format!("{stem}-{suffix}")),
    }
}

fn emit_json(value: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

/// A command Irori sent on stdin.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Open {
        url: String,
        capture_nexus_key: bool,
    },
    Close,
}

fn parse_command(line: &str) -> Option<Command> {
    let value: Value = serde_json::from_str(line).ok()?;
    if value.get("close").and_then(Value::as_bool) == Some(true) {
        return Some(Command::Close);
    }
    let url = value.get("open")?.as_str()?;
    let capture_nexus_key = value
        .get("captureNexusKey")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    is_web(url).then(|| Command::Open {
        url: url.to_string(),
        capture_nexus_key,
    })
}

/// What the toolbar, the page and Irori asked of the window.
#[derive(Debug)]
enum StoreEvent {
    Back,
    Forward,
    Reload,
    Home,
    External,
    /// The page's address may have changed.
    Address,
    /// The main page finished loading.
    PageFinished,
    Open {
        url: String,
        capture_nexus_key: bool,
    },
    DownloadStatus {
        text: String,
        percent: u8,
    },
    DownloadDone,
    NexusApiKey(String),
    Close,
}

/// Toolbar buttons and the page's own requests; `trusted` is the toolbar,
/// the only one that may open the browser or go home.
fn parse_request(message: &str, trusted: bool) -> Option<StoreEvent> {
    if !trusted && let Some(raw_key) = message.strip_prefix("nexus_key:") {
        let key = raw_key.trim();
        if looks_like_nexus_api_key(key) {
            return Some(StoreEvent::NexusApiKey(key.to_string()));
        }
        return None;
    }
    Some(match message {
        "back" => StoreEvent::Back,
        "forward" => StoreEvent::Forward,
        "reload" => StoreEvent::Reload,
        "address" => StoreEvent::Address,
        "home" if trusted => StoreEvent::Home,
        "external" if trusted => StoreEvent::External,
        _ => return None,
    })
}

fn looks_like_nexus_api_key(key: &str) -> bool {
    key.len() >= 24
        && key.len() <= 256
        && !key.starts_with("http")
        && key.bytes().all(|b| b.is_ascii_graphic())
}

fn is_nexus_api_keys_page(url: &str) -> bool {
    let Some(host) = https_host(url) else {
        return false;
    };
    let host_ok = host.eq_ignore_ascii_case("www.nexusmods.com")
        || host.eq_ignore_ascii_case("next.nexusmods.com")
        || host.eq_ignore_ascii_case("nexusmods.com");
    host_ok && url.to_ascii_lowercase().contains("/settings/api-keys")
}

/// Helper script injected only on `nexusmods.com/settings/api-keys` when
/// Irori is waiting to capture the user's Personal API Key: scrolls directly
/// to the "Personal API Key" section and watches it via `MutationObserver`
/// so an existing or freshly requested key connects automatically in 1 click.
const NEXUS_KEY_CAPTURE_JS: &str = r#"(() => {
  if (window.__iroriKeyWatcher) return;
  window.__iroriKeyWatcher = true;
  let sent = false;
  let scrolled = false;
  const looksLikeKey = (s) => {
    if (!s || typeof s !== "string") return false;
    const t = s.trim();
    return t.length >= 28 && t.length <= 256 && !/\s/.test(t) && !t.startsWith("http");
  };
  const findPersonalSection = () => {
    const candidates = document.querySelectorAll("h1,h2,h3,h4,h5,p,span,div,label");
    for (const el of candidates) {
      if (el.children.length > 2) continue;
      const txt = (el.textContent || "").trim().toLowerCase();
      if (txt === "personal api key") {
        let box = el.closest("section,article,form") || el.parentElement;
        while (box && box.parentElement && !box.querySelector("input,textarea,[data-clipboard-text],button")) {
          box = box.parentElement;
        }
        return box || el;
      }
    }
    return null;
  };
  const scan = () => {
    if (sent) return;
    const sec = findPersonalSection();
    if (!sec) return;
    if (!scrolled) {
      scrolled = true;
      try {
        sec.scrollIntoView({ behavior: "smooth", block: "center" });
        sec.style.outline = "2px solid #f0be5b";
        sec.style.outlineOffset = "6px";
        sec.style.borderRadius = "8px";
      } catch (_) {}
    }
    const fields = sec.querySelectorAll("input, textarea, [data-clipboard-text]");
    for (const f of fields) {
      const val = f.getAttribute("data-clipboard-text") || f.value || f.textContent || "";
      if (looksLikeKey(val)) {
        sent = true;
        try { window.ipc.postMessage("nexus_key:" + val.trim()); } catch (_) {}
        return;
      }
    }
  };
  scan();
  const obs = new MutationObserver(() => scan());
  if (document.body) {
    obs.observe(document.body, { childList: true, subtree: true, attributes: true, characterData: true });
  }
})();"#;

#[cfg(target_os = "linux")]
fn format_download_status(name: &str, received: u64, total: u64, percent: u8) -> String {
    let fmt_mb = |bytes: u64| format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0));
    if total > 0 {
        format!(
            "Downloading {name} · {percent}% ({} / {})",
            fmt_mb(received),
            fmt_mb(total)
        )
    } else if received > 0 {
        format!("Downloading {name} · {}", fmt_mb(received))
    } else {
        format!("Downloading {name}...")
    }
}

/// The toolbar, with its labels set from `labels` (as data, never markup).
fn toolbar_html(labels: &Map<String, Value>) -> String {
    let json = Value::Object(labels.clone())
        .to_string()
        .replace("</", "<\\/");
    TOOLBAR_HTML.replace("/*LABELS*/", &json)
}

/// A data store identifier for `profile`, the same on every run.
// Only macOS names data stores, but the tests check it everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn store_identifier(profile: &std::path::Path) -> [u8; 16] {
    // FNV-1a, twice with different offsets: stable across builds, unlike
    // the standard library's hasher.
    let fnv = |offset: u64| {
        profile.to_string_lossy().bytes().fold(offset, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
    };
    let mut id = [0; 16];
    id[..8].copy_from_slice(&fnv(0xcbf2_9ce4_8422_2325).to_le_bytes());
    id[8..].copy_from_slice(&fnv(0x6c62_272e_07bb_0142).to_le_bytes());
    id
}

/// Run the store window with its arguments (after [`STORE_FLAG`]) and return
/// the exit status. Closing the window exits the process directly.
pub fn main(args: impl IntoIterator<Item = String>) -> u8 {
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
    let event_loop = EventLoopBuilder::<StoreEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(&args.title)
        .with_inner_size(LogicalSize::new(1280., 820.))
        .with_min_inner_size(LogicalSize::new(720., 480.))
        .build(&event_loop)
        .context("opening the store window")?;
    #[cfg(target_os = "macos")]
    let _menu = crate::menu::install(&args.labels);

    // Linux and Windows keep the profile in a folder (macOS names a data
    // store instead); both views share it, since WebView2 runs one browser
    // per folder.
    let folder = if cfg!(target_os = "macos") {
        None
    } else {
        args.profile.clone()
    };
    let mut context = wry::WebContext::new(folder);

    let (toolbar_bounds, page_bounds) = bounds(&window);
    let toolbar_events = event_loop.create_proxy();
    let toolbar = WebViewBuilder::new_with_web_context(&mut context)
        .with_html(toolbar_html(&args.labels))
        .with_ipc_handler(move |request| {
            if let Some(event) = parse_request(request.body(), true) {
                let _ = toolbar_events.send_event(event);
            }
        })
        // The toolbar is Irori's own page: links never open from it.
        .with_navigation_handler(|url| url.starts_with("about:") || url.starts_with("data:"))
        .with_bounds(toolbar_bounds);
    let toolbar = build(toolbar, &window)?;

    let page_events = event_loop.create_proxy();
    let loads = event_loop.create_proxy();
    let dl_start_events = event_loop.create_proxy();
    let dl_done_events = event_loop.create_proxy();
    #[cfg(target_os = "linux")]
    let dl_progress_events = event_loop.create_proxy();
    let allow_hosts = args.allow_hosts.clone();
    let intercept_nxm = args.download_dir.is_some();
    let mut page = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(&args.url)
        .with_initialization_script_for_main_only(page_script(), true)
        .with_ipc_handler(move |request| {
            if let Some(event) = parse_request(request.body(), false) {
                let _ = page_events.send_event(event);
            }
        })
        .with_on_page_load_handler(move |load_event, _| {
            let _ = loads.send_event(StoreEvent::Address);
            if matches!(load_event, wry::PageLoadEvent::Finished) {
                let _ = loads.send_event(StoreEvent::PageFinished);
            }
        })
        .with_new_window_req_handler(crate::popups::handler())
        .with_bounds(page_bounds);
    if intercept_nxm || !allow_hosts.is_empty() {
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            page = page.with_clipboard(true);
        }
        page = page.with_navigation_handler(move |url| {
            if intercept_nxm && url.starts_with("nxm://") {
                emit_json(serde_json::json!({ "nxm": url }));
                return false;
            }
            let allowed = navigation_allowed(&url, &allow_hosts);
            if !allowed {
                eprintln!("irori-sign-in: blocked navigation to {url}");
            }
            allowed
        });
    }
    if let Some(download_dir) = args.download_dir.clone() {
        let _ = std::fs::create_dir_all(&download_dir);
        let active_downloads: Arc<Mutex<HashMap<String, PathBuf>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let started_map = Arc::clone(&active_downloads);
        let completed_map = Arc::clone(&active_downloads);
        page = page
            .with_download_started_handler(move |url, dest| {
                let _ = std::fs::create_dir_all(&download_dir);
                let target = safe_download_dest(&download_dir, dest, &url);
                let name = target
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                *dest = target.clone();
                eprintln!(
                    "irori-sign-in: download started -> {} ({url})",
                    target.display()
                );
                if let Ok(mut map) = started_map.lock() {
                    map.insert(url, target);
                }
                emit_json(serde_json::json!({ "downloadStarted": name }));
                let _ = dl_start_events.send_event(StoreEvent::DownloadStatus {
                    text: format!("Downloading {name}..."),
                    percent: 4,
                });
                true
            })
            .with_download_completed_handler(move |url, path, ok| {
                let fallback = completed_map
                    .lock()
                    .ok()
                    .and_then(|mut map| map.remove(&url));
                let normalized_path = path.and_then(|p| {
                    let s = p.to_string_lossy();
                    if s.starts_with("file://") {
                        None
                    } else if p.is_file() {
                        Some(p)
                    } else {
                        None
                    }
                });
                let final_path = normalized_path.or(fallback);
                eprintln!(
                    "irori-sign-in: download completed ok={ok} path={:?} ({url})",
                    final_path
                );
                let _ = dl_done_events.send_event(StoreEvent::DownloadDone);
                if let Some(p) = final_path {
                    emit_json(serde_json::json!({
                        "downloaded": p.to_string_lossy(),
                        "ok": ok,
                    }));
                } else {
                    emit_json(serde_json::json!({
                        "downloaded": Value::Null,
                        "ok": false,
                    }));
                }
            });
    }
    #[cfg(target_os = "macos")]
    let page = match &args.profile {
        Some(profile) => {
            use wry::WebViewBuilderExtDarwin as _;
            page.with_data_store_identifier(store_identifier(profile))
        }
        None => page,
    };
    let page = build(page, &window)?;

    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        use tao::platform::unix::WindowExtUnix as _;
        use webkit2gtk::{
            CookieAcceptPolicy, CookieManagerExt as _, DownloadExt as _, PolicyDecisionExt as _,
            PolicyDecisionType, ResponsePolicyDecision, ResponsePolicyDecisionExt as _,
            SettingsExt as _, URIResponseExt as _, WebContextExt as _, WebViewExt as _,
            WebsiteDataManagerExt as _,
        };
        use wry::WebViewExtUnix as _;
        // The window's box packs both views to fill it; the toolbar keeps
        // its own height.
        if let Some(vbox) = window.default_vbox() {
            let bar = toolbar.webview();
            bar.set_size_request(-1, TOOLBAR_HEIGHT as i32);
            vbox.set_child_packing(&bar, false, false, 0, gtk::PackType::Start);
        }
        if args.download_dir.is_some() {
            let wv = page.webview();
            if let Some(settings) = webkit2gtk::WebViewExt::settings(&wv) {
                // Allow timer-driven download triggers (e.g. Nexus Mods 5s countdown).
                settings.set_javascript_can_open_windows_automatically(true);
            }
            if let Some(data_mgr) = wv.website_data_manager() {
                // Avoid cross-subdomain cookie blocking between site and CDN mirrors.
                data_mgr.set_itp_enabled(false);
                if let Some(cookies) = data_mgr.cookie_manager() {
                    cookies.set_accept_policy(CookieAcceptPolicy::Always);
                }
            }
            // Wry's decide-policy handler ignores PolicyDecisionType::Response,
            // so WebKitGTK can silently drop archives (.7z/.rar/.zip) or binary
            // streams whose MIME type isn't natively renderable unless we call
            // `decision.download()` explicitly.
            wv.connect_decide_policy(|_, decision, policy_type| {
                if policy_type == PolicyDecisionType::Response
                    && let Some(resp) = decision.dynamic_cast_ref::<ResponsePolicyDecision>()
                {
                    let uri = resp
                        .response()
                        .and_then(|r| r.uri())
                        .map(|u| u.to_string())
                        .unwrap_or_default();
                    let mime = resp
                        .response()
                        .and_then(|r| r.mime_type())
                        .map(|m| m.to_string());
                    let has_filename = resp
                        .response()
                        .and_then(|r| r.suggested_filename())
                        .is_some_and(|n| !n.is_empty());
                    let is_html = matches!(
                        mime.as_deref(),
                        Some("text/html" | "application/xhtml+xml")
                    );
                    if !resp.is_mime_type_supported() || (has_filename && !is_html) {
                        eprintln!(
                            "irori-sign-in: promoting response to download mime={mime:?} has_filename={has_filename} uri={uri}"
                        );
                        decision.download();
                        return true;
                    }
                }
                false
            });
            if let Some(ctx) = wv.context() {
                ctx.connect_download_started(move |_, dl| {
                    let last_emit = std::rc::Rc::new(std::cell::Cell::new(
                        Instant::now() - Duration::from_secs(1),
                    ));
                    let progress_tx = dl_progress_events.clone();
                    let fail_tx = dl_progress_events.clone();
                    let fin_tx = dl_progress_events.clone();
                    dl.connect_received_data(move |dl, _| {
                        let now = Instant::now();
                        let received = dl.received_data_length();
                        let total = dl.response().map(|r| r.content_length()).unwrap_or(0);
                        let est = dl.estimated_progress();
                        let percent =
                            if let Some(pct) = received.saturating_mul(100).checked_div(total) {
                                pct.min(100) as u8
                            } else if est > 0.0 {
                                ((est * 100.0).round().clamp(0.0, 100.0)) as u8
                            } else {
                                0
                            };
                        if percent < 100
                            && now.duration_since(last_emit.get()) < Duration::from_millis(150)
                        {
                            return;
                        }
                        last_emit.set(now);
                        let name = dl
                            .destination()
                            .and_then(|d| {
                                Path::new(d.as_str())
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                            })
                            .or_else(|| {
                                dl.response()
                                    .and_then(|r| r.suggested_filename())
                                    .map(|s| s.to_string())
                            })
                            .unwrap_or_else(|| "mod archive".to_string());
                        emit_json(serde_json::json!({
                            "downloadProgress": {
                                "name": name,
                                "received": received,
                                "total": total,
                                "percent": percent,
                            }
                        }));
                        let text = format_download_status(&name, received, total, percent);
                        let _ =
                            progress_tx.send_event(StoreEvent::DownloadStatus { text, percent });
                    });
                    dl.connect_failed(move |_, err| {
                        eprintln!("irori-sign-in: WebKit download error: {err}");
                        let _ = fail_tx.send_event(StoreEvent::DownloadDone);
                    });
                    dl.connect_finished(move |_| {
                        let _ = fin_tx.send_event(StoreEvent::DownloadDone);
                    });
                });
            }
        }
    }

    listen_for_commands(event_loop.create_proxy());
    let home = args.url;
    let mut capture_nexus_key = args.capture_nexus_key;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(event) => handle(
                event,
                &window,
                &toolbar,
                &page,
                &home,
                &mut capture_nexus_key,
            ),
            Event::WindowEvent {
                event: WindowEvent::Resized(_),
                ..
            } => {
                let (toolbar_bounds, page_bounds) = bounds(&window);
                let _ = toolbar.set_bounds(toolbar_bounds);
                let _ = page.set_bounds(page_bounds);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => std::process::exit(0),
            _ => {}
        }
    })
}

fn handle(
    event: StoreEvent,
    window: &Window,
    toolbar: &WebView,
    page: &WebView,
    home: &str,
    capture_nexus_key: &mut bool,
) {
    let result = match event {
        StoreEvent::Back => page.evaluate_script("history.back()"),
        StoreEvent::Forward => page.evaluate_script("history.forward()"),
        StoreEvent::Reload => page.reload(),
        StoreEvent::Home => page.load_url(home),
        StoreEvent::Open {
            url,
            capture_nexus_key: arm,
        } => {
            *capture_nexus_key = arm;
            window.set_focus();
            page.load_url(&url)
        }
        StoreEvent::Close => std::process::exit(0),
        StoreEvent::External => {
            if let Ok(url) = page.url() {
                emit_json(serde_json::json!({ "external": url }));
            }
            Ok(())
        }
        StoreEvent::Address => page.url().and_then(|url| {
            let url = Value::String(url).to_string();
            toolbar.evaluate_script(&format!("irori.setAddress({url})"))
        }),
        StoreEvent::PageFinished => {
            if *capture_nexus_key && page.url().is_ok_and(|u| is_nexus_api_keys_page(&u)) {
                page.evaluate_script(NEXUS_KEY_CAPTURE_JS)
            } else {
                Ok(())
            }
        }
        StoreEvent::DownloadStatus { text, percent } => {
            let text_js = Value::String(text).to_string();
            toolbar.evaluate_script(&format!("irori.setDownload({text_js}, {percent})"))
        }
        StoreEvent::DownloadDone => toolbar.evaluate_script("irori.setDownload('', 0)"),
        StoreEvent::NexusApiKey(key) => {
            if *capture_nexus_key && page.url().is_ok_and(|u| is_nexus_api_keys_page(&u)) {
                *capture_nexus_key = false;
                emit_json(serde_json::json!({ "nexusApiKey": key }));
            }
            Ok(())
        }
    };
    if let Err(e) = result {
        eprintln!("irori-sign-in: {e}");
    }
}

/// Add a view to the window: on Linux to the window's box, which lays the
/// views out top to bottom (WebKitGTK can't be a child view on Wayland).
fn build(builder: WebViewBuilder<'_>, window: &Window) -> Result<WebView> {
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix as _;
        use wry::WebViewBuilderExtUnix as _;
        let vbox = window
            .default_vbox()
            .context("the store window has no container")?;
        Ok(builder.build_gtk(vbox)?)
    }
    #[cfg(not(target_os = "linux"))]
    Ok(builder.build_as_child(window)?)
}

/// Where the toolbar and the page sit in the window. On Linux the window's
/// box lays them out and these are ignored.
fn bounds(window: &Window) -> (Rect, Rect) {
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let toolbar = Rect {
        position: LogicalPosition::new(0., 0.).into(),
        size: LogicalSize::new(size.width, TOOLBAR_HEIGHT).into(),
    };
    let page = Rect {
        position: LogicalPosition::new(0., TOOLBAR_HEIGHT).into(),
        size: LogicalSize::new(size.width, (size.height - TOOLBAR_HEIGHT).max(0.)).into(),
    };
    (toolbar, page)
}

/// Read Irori's commands from stdin on a thread of their own. When Irori
/// goes away stdin closes and the window stays until the user closes it.
fn listen_for_commands(proxy: EventLoopProxy<StoreEvent>) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let event = match parse_command(&line) {
                Some(Command::Open {
                    url,
                    capture_nexus_key,
                }) => StoreEvent::Open {
                    url,
                    capture_nexus_key,
                },
                Some(Command::Close) => StoreEvent::Close,
                None => continue,
            };
            if proxy.send_event(event).is_err() {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn arguments() {
        let parsed = args(&[
            "--url",
            "https://www.gog.com/",
            "--title",
            "GOG",
            "--profile",
            "/tmp/gog",
            "--labels",
            r#"{"back":"Înapoi"}"#,
        ])
        .unwrap();
        assert_eq!(parsed.url, "https://www.gog.com/");
        assert_eq!(parsed.title, "GOG");
        assert_eq!(parsed.profile, Some(PathBuf::from("/tmp/gog")));
        assert_eq!(parsed.labels["back"], "Înapoi");
        assert!(args(&["--url", "file:///etc/passwd"]).is_err());
        assert!(args(&["--url", "https://x", "--labels", "[1]"]).is_err());
        assert!(args(&["--title", "T"]).is_err());
        assert!(args(&["--capture", "x"]).is_err());
    }

    #[test]
    fn commands_open_only_web_pages() {
        assert_eq!(
            parse_command(r#"{"open":"https://store.epicgames.com/p/hades"}"#),
            Some(Command::Open {
                url: "https://store.epicgames.com/p/hades".into(),
                capture_nexus_key: false,
            })
        );
        assert_eq!(
            parse_command(
                r#"{"open":"https://www.nexusmods.com/settings/api-keys","captureNexusKey":true}"#
            ),
            Some(Command::Open {
                url: "https://www.nexusmods.com/settings/api-keys".into(),
                capture_nexus_key: true,
            })
        );
        assert!(is_nexus_api_keys_page(
            "https://www.nexusmods.com/settings/api-keys"
        ));
        assert!(!is_nexus_api_keys_page(
            "https://evil-nexusmods.com/settings/api-keys"
        ));
        assert!(matches!(
            parse_request("nexus_key:abcdefghijklmnopqrstuvwxyz012345", false),
            Some(StoreEvent::NexusApiKey(_))
        ));
        assert!(parse_request("nexus_key:short", false).is_none());
        assert!(parse_request("nexus_key:https://evil.example/key1234567890", false).is_none());
        assert_eq!(parse_command(r#"{"open":"javascript:alert(1)"}"#), None);
        assert_eq!(parse_command(r#"{"open":"file:///etc/passwd"}"#), None);
        assert_eq!(parse_command("not json"), None);
        assert_eq!(parse_command(r#"{"close":true}"#), Some(Command::Close));
        assert_eq!(parse_command(r#"{"close":false}"#), None);
    }

    #[test]
    fn download_args_and_host_allowlist_work_safely() {
        let parsed = args(&[
            "--url",
            "https://www.nexusmods.com/detroitbecomehuman/mods/39?tab=files",
            "--download-dir",
            "/tmp/nexus-dl",
            "--allow-hosts",
            "nexusmods.com,nexus-cdn.com,challenges.cloudflare.com",
        ])
        .unwrap();
        assert_eq!(parsed.download_dir, Some(PathBuf::from("/tmp/nexus-dl")));
        assert!(navigation_allowed(
            "https://www.nexusmods.com/detroitbecomehuman/mods/39",
            &parsed.allow_hosts
        ));
        assert!(navigation_allowed(
            "https://cf-files.nexusmods.com/download/file.zip",
            &parsed.allow_hosts
        ));
        assert!(navigation_allowed(
            "https://challenges.cloudflare.com/turnstile/v0",
            &parsed.allow_hosts
        ));
        assert!(navigation_allowed("about:blank", &parsed.allow_hosts));
        assert!(!navigation_allowed(
            "https://evil-nexusmods.com/phish",
            &parsed.allow_hosts
        ));
        assert!(!navigation_allowed(
            "http://www.nexusmods.com/insecure",
            &parsed.allow_hosts
        ));
        // Empty allowlist permits dynamic CDN mirrors (e.g. Cloudflare R2) while
        // continuing to reject non-web schemes.
        assert!(navigation_allowed(
            "https://pub-12345.r2.cloudflarestorage.com/mod.zip",
            &[]
        ));
        assert!(!navigation_allowed("file:///etc/passwd", &[]));
        assert!(!navigation_allowed("javascript:alert(1)", &[]));

        let dir = Path::new("/tmp/irori-nonexistent-dl-dir");
        assert_eq!(
            safe_download_dest(dir, Path::new("../../evil.zip"), "https://x/y"),
            dir.join("evil.zip")
        );
    }

    #[test]
    fn pages_cannot_open_the_browser_or_go_home() {
        assert!(matches!(
            parse_request("back", false),
            Some(StoreEvent::Back)
        ));
        assert!(matches!(
            parse_request("address", false),
            Some(StoreEvent::Address)
        ));
        assert!(parse_request("external", false).is_none());
        assert!(parse_request("home", false).is_none());
        assert!(matches!(
            parse_request("external", true),
            Some(StoreEvent::External)
        ));
        assert!(parse_request("anything", true).is_none());
    }

    #[test]
    fn labels_stay_data() {
        let mut labels = Map::new();
        labels.insert("back".into(), "</script><script>alert(1)".into());
        let html = toolbar_html(&labels);
        assert!(!html.contains("/*LABELS*/"));
        assert!(!html.contains("</script><script>alert(1)"));
        assert!(html.contains(r#"<\/script><script>alert(1)"#));
    }

    #[test]
    fn store_identifiers_are_stable_and_distinct() {
        let epic = store_identifier(std::path::Path::new("/data/store-window/legendary"));
        assert_eq!(
            epic,
            store_identifier(std::path::Path::new("/data/store-window/legendary"))
        );
        assert_ne!(
            epic,
            store_identifier(std::path::Path::new("/data/store-window/gog"))
        );
    }
}

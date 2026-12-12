//! Gamepad virtual pointer overlay and Nexus Mods page helpers for
//! `irori-sign-in --store` windows opened from Big Picture.
//!
//! All interaction is driven by explicit user input over stdin JSON lines
//! (`{"pointer":{"dx":12,"dy":0}}`, `{"scroll":{"dy":240}}`, `{"click":true}`,
//! `{"back":true}`, `{"forward":true}`). On Nexus Mods download pages,
//! `NEXUS_SCROLL_DOWNLOAD_JS` only scrolls the download button into view and
//! positions the virtual cursor over it so a controller user can press Confirm
//! (`A`) to click; it never auto-clicks or bypasses timers/Cloudflare.

use serde_json::Value;

/// Gamepad virtual pointer command received from Irori over stdin JSON lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointerCommand {
    /// Move the on-page virtual cursor by `(dx, dy)` logical pixels.
    Move { dx: i32, dy: i32 },
    /// Scroll the page vertically by `dy` pixels.
    Scroll { dy: i32 },
    /// Click the DOM element currently under the virtual cursor.
    Click,
    /// Navigate browser history back (`LB`).
    Back,
    /// Navigate browser history forward (`RB`).
    Forward,
}

pub(crate) fn parse_pointer_command(value: &Value) -> Option<PointerCommand> {
    if let Some(p) = value.get("pointer").and_then(Value::as_object) {
        let dx = p
            .get("dx")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(-400, 400) as i32;
        let dy = p
            .get("dy")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(-400, 400) as i32;
        return Some(PointerCommand::Move { dx, dy });
    }
    if let Some(s) = value.get("scroll").and_then(Value::as_object) {
        let dy = s
            .get("dy")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(-2000, 2000) as i32;
        return Some(PointerCommand::Scroll { dy });
    }
    if value.get("click").and_then(Value::as_bool) == Some(true) {
        return Some(PointerCommand::Click);
    }
    if value.get("back").and_then(Value::as_bool) == Some(true) {
        return Some(PointerCommand::Back);
    }
    if value.get("forward").and_then(Value::as_bool) == Some(true) {
        return Some(PointerCommand::Forward);
    }
    None
}

/// JavaScript executed in the WebView to drive the virtual gamepad cursor.
pub(crate) fn pointer_js(cmd: PointerCommand) -> String {
    const INIT: &str = r#"
const ensureCursor = () => {
  if (!window.__iroriPtr) {
    const el = document.createElement("div");
    el.id = "irori-gp-cursor";
    el.style.cssText = "position:fixed;width:24px;height:24px;margin:-12px 0 0 -12px;border-radius:9999px;border:2.5px solid #f0be5b;background:rgba(240,190,91,0.22);box-shadow:0 0 12px rgba(0,0,0,0.65);pointer-events:none;z-index:2147483647;transition:transform 60ms ease;";
    (document.body || document.documentElement).appendChild(el);
    window.__iroriPtr = { el, x: Math.round(window.innerWidth / 2), y: Math.round(window.innerHeight / 2), btn: null };
  }
  return window.__iroriPtr;
};
const deepElementFromPoint = (x, y) => {
  let el = document.elementFromPoint(x, y);
  while (el && el.shadowRoot) {
    const inner = el.shadowRoot.elementFromPoint(x, y);
    if (!inner || inner === el) break;
    el = inner;
  }
  return el;
};
"#;
    match cmd {
        PointerCommand::Move { dx, dy } => format!(
            "(() => {{{INIT} const p = ensureCursor(); p.btn = null; p.x = Math.max(4, Math.min(window.innerWidth - 4, p.x + ({dx}))); p.y = Math.max(4, Math.min(window.innerHeight - 4, p.y + ({dy}))); p.el.style.left = p.x + 'px'; p.el.style.top = p.y + 'px'; const target = deepElementFromPoint(p.x, p.y); if (target) target.dispatchEvent(new MouseEvent('mousemove', {{bubbles:true,composed:true,clientX:p.x,clientY:p.y}})); }})();"
        ),
        PointerCommand::Scroll { dy } => {
            format!("window.scrollBy({{ top: ({dy}), behavior: 'auto' }});")
        }
        PointerCommand::Click => format!(
            r##"(() => {{{INIT}
const p = ensureCursor();
p.el.style.transform = 'scale(0.82)';
setTimeout(() => p.el.style.transform = 'scale(1)', 110);
let target = deepElementFromPoint(p.x, p.y);
let clickable = target && typeof target.closest === 'function'
  ? (target.closest('button, a, [role="button"], input, select, textarea, label, summary') || target)
  : target;
if ((!clickable || clickable === document.body || clickable === document.documentElement) && p.btn && p.btn.isConnected) {{
  clickable = p.btn;
}}
if (clickable) {{
  const opts = {{ bubbles: true, cancelable: true, composed: true, view: window, clientX: p.x, clientY: p.y, button: 0, buttons: 1 }};
  try {{ if (typeof clickable.focus === 'function') clickable.focus(); }} catch (_) {{}}
  try {{ clickable.dispatchEvent(new PointerEvent('pointerdown', opts)); }} catch (_) {{}}
  try {{ clickable.dispatchEvent(new MouseEvent('mousedown', opts)); }} catch (_) {{}}
  try {{ clickable.dispatchEvent(new PointerEvent('pointerup', opts)); }} catch (_) {{}}
  try {{ clickable.dispatchEvent(new MouseEvent('mouseup', opts)); }} catch (_) {{}}
  if (typeof clickable.click === 'function') {{
    clickable.click();
  }} else {{
    try {{ clickable.dispatchEvent(new MouseEvent('click', opts)); }} catch (_) {{}}
  }}
}}
}})();"##
        ),
        PointerCommand::Back => "history.back()".to_string(),
        PointerCommand::Forward => "history.forward()".to_string(),
    }
}

/// Whether `url` is a Nexus Mods file/download page where scrolling the
/// download controls into view helps controller users.
pub(crate) fn is_nexus_download_page(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let is_nexus = lower.starts_with("https://www.nexusmods.com/")
        || lower.starts_with("https://nexusmods.com/")
        || lower.starts_with("https://next.nexusmods.com/");
    is_nexus
        && (lower.contains("tab=files") || lower.contains("file_id=") || lower.contains("/mods/"))
}

/// Immediately scrolls the Nexus download button into the center of the
/// viewport, highlights it with a gold ring, and snaps the virtual gamepad
/// cursor dead-center onto the button (including inside Shadow DOM components)
/// so pressing Confirm (`A`) clicks it reliably. Never auto-clicks any button.
pub(crate) const NEXUS_SCROLL_DOWNLOAD_JS: &str = r##"(() => {
  const SELECTOR = "#slowDownloadButton, button.slow-download, [data-download-url], .accordion-downloads a.btn";
  const findDownloadBtn = (root) => {
    if (!root) return null;
    try {
      const direct = root.querySelector(SELECTOR);
      if (direct) return direct;
      const buttons = root.querySelectorAll("button, a");
      for (const b of buttons) {
        const txt = (b.textContent || "").trim().toLowerCase();
        if (txt === "slow download" || txt === "manual download") return b;
      }
      for (const el of root.querySelectorAll("*")) {
        if (el.shadowRoot) {
          const nested = findDownloadBtn(el.shadowRoot);
          if (nested) return nested;
        }
      }
    } catch (_) {}
    return null;
  };
  const positionCursor = (btn) => {
    try {
      const r = btn.getBoundingClientRect();
      if (!r || r.width <= 0 || r.height <= 0) return;
      if (!window.__iroriPtr) {
        const el = document.createElement("div");
        el.id = "irori-gp-cursor";
        el.style.cssText = "position:fixed;width:24px;height:24px;margin:-12px 0 0 -12px;border-radius:9999px;border:2.5px solid #f0be5b;background:rgba(240,190,91,0.22);box-shadow:0 0 12px rgba(0,0,0,0.65);pointer-events:none;z-index:2147483647;transition:transform 60ms ease;";
        (document.body || document.documentElement).appendChild(el);
        window.__iroriPtr = { el, x: 0, y: 0, btn: null };
      }
      const p = window.__iroriPtr;
      p.btn = btn;
      p.x = Math.max(4, Math.min(window.innerWidth - 4, Math.round(r.left + r.width / 2)));
      p.y = Math.max(4, Math.min(window.innerHeight - 4, Math.round(r.top + r.height / 2)));
      p.el.style.left = p.x + "px";
      p.el.style.top = p.y + "px";
    } catch (_) {}
  };
  const focusDownload = () => {
    const btn = findDownloadBtn(document);
    if (!btn) return false;
    try {
      btn.scrollIntoView({ behavior: "auto", block: "center" });
      btn.style.boxShadow = "0 0 0 2.5px #f0be5b";
      positionCursor(btn);
      setTimeout(() => positionCursor(btn), 250);
      setTimeout(() => positionCursor(btn), 800);
    } catch (_) {}
    return true;
  };
  if (!focusDownload()) {
    setTimeout(focusDownload, 500);
    setTimeout(focusDownload, 1400);
    setTimeout(focusDownload, 2600);
  }
})();"##;

/// Helper script injected only on `nexusmods.com/settings/api-keys` when
/// Irori is waiting to capture the user's Personal API Key.
pub(crate) const NEXUS_KEY_CAPTURE_JS: &str = r#"(() => {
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
    const vals = [];
    for (const inp of sec.querySelectorAll("input,textarea")) {
      if (inp.value) vals.push(inp.value);
    }
    for (const el of sec.querySelectorAll("[data-clipboard-text]")) {
      vals.push(el.getAttribute("data-clipboard-text"));
    }
    for (const el of sec.querySelectorAll("code,pre")) {
      vals.push(el.textContent);
    }
    for (const v of vals) {
      if (looksLikeKey(v)) {
        sent = true;
        if (window.ipc && window.ipc.postMessage) {
          window.ipc.postMessage("nexus_api_key:" + v.trim());
        }
        return;
      }
    }
  };
  setInterval(scan, 800);
  scan();
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pointer_scroll_click_and_history_commands() {
        assert_eq!(
            parse_pointer_command(&serde_json::json!({"pointer": {"dx": 18, "dy": -12}})),
            Some(PointerCommand::Move { dx: 18, dy: -12 })
        );
        assert_eq!(
            parse_pointer_command(&serde_json::json!({"scroll": {"dy": 240}})),
            Some(PointerCommand::Scroll { dy: 240 })
        );
        assert_eq!(
            parse_pointer_command(&serde_json::json!({"click": true})),
            Some(PointerCommand::Click)
        );
        assert_eq!(
            parse_pointer_command(&serde_json::json!({"back": true})),
            Some(PointerCommand::Back)
        );
        assert_eq!(
            parse_pointer_command(&serde_json::json!({"forward": true})),
            Some(PointerCommand::Forward)
        );
        assert_eq!(
            parse_pointer_command(&serde_json::json!({"open": "https://x"})),
            None
        );
    }

    #[test]
    fn detects_nexus_download_pages_only_on_official_hosts() {
        assert!(is_nexus_download_page(
            "https://www.nexusmods.com/skyrimspecialedition/mods/123?tab=files&file_id=456"
        ));
        assert!(!is_nexus_download_page(
            "https://evil-nexusmods.com/skyrim/mods/1?tab=files"
        ));
        assert!(pointer_js(PointerCommand::Click).contains("deepElementFromPoint"));
    }
}

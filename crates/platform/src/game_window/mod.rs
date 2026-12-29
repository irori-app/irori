//! Bringing a running game's window to the front ("Back to the game").
//!
//! The game's processes are the session's: the process Irori started and
//! everything descending from it (on Linux also its process group), which
//! is how Wine's and Proton's processes are found. A window belongs to the
//! game when one of those processes owns it, and the desktop is asked to
//! raise it in its own way:
//!
//! - **Linux** (`linux.rs`): Hyprland's `hyprctl` and sway's `swaymsg`
//!   (their window lists name each window's process), else an X11 server
//!   (the session's, or Xwayland's for a game under X11 on Wayland):
//!   `_NET_CLIENT_LIST` and `_NET_WM_PID` find the window and
//!   `_NET_ACTIVE_WINDOW` raises it, as a pager would ask. GNOME and KDE
//!   Plasma on Wayland let no program raise another's window, so there
//!   nothing is done and the answer is [`Raised::Unsupported`].
//! - **Windows** (`windows.rs`): the game's visible top-level windows
//!   (`EnumWindows`), raised with `SetForegroundWindow`; Windows refuses that
//!   to a program in the background unless it attaches to the thread in
//!   front for the call (`AttachThreadInput`), which it does for that call
//!   only.
//! - **macOS** (`macos.rs`): System Events makes the game's application
//!   process frontmost (`osascript`; macOS asks once whether Irori may
//!   control System Events).
//!
//! Parsers of the desktops' answers are pure and tested here.

use std::collections::HashSet;

use anyhow::Result;
use serde_json::Value;

#[cfg(target_os = "linux")]
mod monitor;
#[cfg(target_os = "linux")]
pub mod wayland_launch;
#[cfg(target_os = "linux")]
pub use monitor::{watch_wayland_game, watch_x11_popup};

/// An ephemeral presentation hint, never a capability to focus or stop a game.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LaunchWindow {
    handle: usize,
    pid: u32,
}

/// Called on a blocking worker during a local launch only.
pub fn launch_window(
    source: &impl GameWindowSource,
    id: &irori_core::GameId,
) -> Option<LaunchWindow> {
    let game = source.window_process(id)?;
    #[cfg(any(windows, target_os = "linux"))]
    {
        platform::launch_window(&game)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        drop(game);
        None
    }
}

#[cfg(windows)]
pub(crate) fn event_owner(hwnd: usize) -> Option<u32> {
    platform::event_owner(hwnd)
}

/// Supply the current launch of just the requested game. Resolve this off
/// the UI thread since a launcher handoff can involve a process lookup.
pub trait GameWindowSource {
    /// A cheap identity check, independent of paused playtime and PID reuse.
    #[cfg(windows)]
    fn window_session(&self, id: &irori_core::GameId) -> Option<std::time::Instant>;

    /// Apply normal background rules only after the shell took the foreground.
    #[cfg(windows)]
    fn background_window(
        &self,
        target: &DrawerTarget,
        shell: std::num::NonZeroIsize,
    ) -> impl Future<Output = Result<Minimized>> + Send;

    fn window_process(&self, id: &irori_core::GameId) -> Option<crate::audio::GameProcess>;
}

#[cfg(any(windows, test))]
mod binding;
#[cfg(windows)]
pub use binding::{DrawerFocus, DrawerTarget, ForegroundWindow};

mod geometry;
pub use geometry::WindowRect;

#[cfg(target_os = "linux")]
mod open_linux;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use super::*;

    pub(super) async fn raise(_game: crate::audio::GameProcess) -> Result<Raised> {
        Ok(Raised::Unsupported)
    }

    pub(super) async fn minimize(_game: crate::audio::GameProcess) -> Result<Minimized> {
        Ok(Minimized::Unsupported)
    }

    pub(super) async fn list_open() -> Vec<OpenWindow> {
        Vec::new()
    }

    pub(super) async fn focus_open(_id: &WindowRef) -> Result<()> {
        anyhow::bail!("Open window switching is not supported on this platform")
    }

    pub(super) async fn close_open(_id: &WindowRef) -> Result<()> {
        anyhow::bail!("Closing windows is not supported on this platform")
    }
}

/// Platform-specific reference to a top-level desktop window or application.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WindowRef {
    Hyprland(String),
    Sway(u64),
    Kwin(String),
    X11(u32),
    Win32(usize),
    MacApp(u32),
}

impl WindowRef {
    /// Stable short string identifier for GPUI element keys.
    pub fn element_key(&self) -> String {
        match self {
            Self::Hyprland(a) => format!("hypr-{a}"),
            Self::Sway(id) => format!("sway-{id}"),
            Self::Kwin(id) => format!("kwin-{id}"),
            Self::X11(id) => format!("x11-{id}"),
            Self::Win32(hwnd) => format!("win32-{hwnd}"),
            Self::MacApp(pid) => format!("mac-{pid}"),
        }
    }
}

/// One visible top-level window discovered on the host desktop/session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWindow {
    pub id: WindowRef,
    pub title: String,
    pub app: String,
    pub pid: Option<u32>,
    pub focused: bool,
    pub is_irori: bool,
}

/// What asking for the game's window did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Raised {
    /// The desktop was asked to bring it to the front.
    Raised,
    /// None of the game's processes has a window (yet).
    NoWindow,
    /// This desktop lets no program raise another's window.
    Unsupported,
}

/// What asking the desktop to minimize the game's window did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Minimized {
    /// The desktop was asked to minimize or park the game window.
    Minimized,
    /// None of the game's processes has a window (yet).
    NoWindow,
    /// This desktop lets no program minimize another's window.
    Unsupported,
}

/// The window Hyprland's `hyprctl clients -j` lists for one of `pids`: its
/// address, for `focuswindow address:…`. A mapped window first.
pub fn hyprland_window(json: &str, pids: &HashSet<u32>) -> Option<String> {
    let clients: Vec<Value> = irori_core::json_store::from_str(json).ok()?;
    let ours = |c: &&Value| {
        c.get("pid")
            .and_then(Value::as_u64)
            .and_then(|p| u32::try_from(p).ok())
            .is_some_and(|p| pids.contains(&p))
    };
    let mapped = |c: &&Value| c.get("mapped").and_then(Value::as_bool).unwrap_or(true);
    let pick = clients
        .iter()
        .filter(ours)
        .find(mapped)
        .or_else(|| clients.iter().find(ours))?;
    pick.get("address")?.as_str().map(str::to_owned)
}

/// The window sway's `swaymsg -t get_tree` holds for one of `pids`: its
/// container id, for `[con_id=…] focus`. Every node of the tree is looked
/// at, floating ones too.
pub fn sway_window(json: &str, pids: &HashSet<u32>) -> Option<u64> {
    let tree: Value = irori_core::json_store::from_str(json).ok()?;
    let mut stack = vec![&tree];
    // A tree this deep isn't sway's; the bound keeps a bad answer cheap.
    let mut budget = 100_000;
    while let Some(node) = stack.pop() {
        budget -= 1;
        if budget == 0 {
            return None;
        }
        let pid = node
            .get("pid")
            .and_then(Value::as_u64)
            .and_then(|p| u32::try_from(p).ok());
        if pid.is_some_and(|p| pids.contains(&p)) {
            return node.get("id").and_then(Value::as_u64);
        }
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node.get(key).and_then(Value::as_array) {
                stack.extend(children.iter());
            }
        }
    }
    None
}

/// Parse visible mapped windows from Hyprland's `hyprctl clients -j`.
pub fn parse_hyprland_windows(json: &str, own_pid: u32) -> Vec<OpenWindow> {
    let Ok(clients) = irori_core::json_store::from_str::<Vec<Value>>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for client in clients {
        if !client
            .get("mapped")
            .and_then(Value::as_bool)
            .unwrap_or(true)
        {
            continue;
        }
        let Some(addr) = client.get("address").and_then(Value::as_str) else {
            continue;
        };
        let app = client
            .get("class")
            .or_else(|| client.get("initialClass"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let title = client
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() && app.is_empty() {
            continue;
        }
        let pid = client
            .get("pid")
            .and_then(Value::as_u64)
            .and_then(|p| u32::try_from(p).ok());
        let focused = client
            .get("focusHistoryID")
            .and_then(Value::as_i64)
            .is_some_and(|id| id == 0);
        let is_irori = pid == Some(own_pid) || app.eq_ignore_ascii_case("irori");
        out.push(OpenWindow {
            id: WindowRef::Hyprland(addr.to_string()),
            title: if title.is_empty() { app.clone() } else { title },
            app,
            pid,
            focused,
            is_irori,
        });
    }
    out
}

/// Parse top-level client windows from Sway's `swaymsg -t get_tree`.
pub fn parse_sway_windows(json: &str, own_pid: u32) -> Vec<OpenWindow> {
    let Ok(tree) = irori_core::json_store::from_str::<Value>(json) else {
        return Vec::new();
    };
    let mut stack = vec![&tree];
    let mut budget = 100_000usize;
    let mut out = Vec::new();
    while let Some(node) = stack.pop() {
        budget = budget.saturating_sub(1);
        if budget == 0 {
            break;
        }
        let pid = node
            .get("pid")
            .and_then(Value::as_u64)
            .and_then(|p| u32::try_from(p).ok());
        let node_type = node.get("type").and_then(Value::as_str).unwrap_or("");
        if let (Some(pid), Some(id)) = (pid, node.get("id").and_then(Value::as_u64))
            && matches!(node_type, "con" | "floating_con")
        {
            let title = node
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let app = node
                .get("app_id")
                .and_then(Value::as_str)
                .or_else(|| {
                    node.get("window_properties")
                        .and_then(|wp| wp.get("class"))
                        .and_then(Value::as_str)
                })
                .unwrap_or("")
                .trim()
                .to_string();
            if !title.is_empty() || !app.is_empty() {
                let focused = node
                    .get("focused")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let is_irori = pid == own_pid || app.eq_ignore_ascii_case("irori");
                out.push(OpenWindow {
                    id: WindowRef::Sway(id),
                    title: if title.is_empty() { app.clone() } else { title },
                    app,
                    pid: Some(pid),
                    focused,
                    is_irori,
                });
            }
        }
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node.get(key).and_then(Value::as_array) {
                for child in children.iter().rev() {
                    stack.push(child);
                }
            }
        }
    }
    out
}

/// Parse visible macOS GUI application processes returned by System Events
/// (`pid\x1fname\x1ffrontmost` per line).
pub fn parse_macos_windows(output: &str, own_pid: u32) -> Vec<OpenWindow> {
    let mut out = Vec::new();
    for line in output.lines() {
        let mut parts = line.split('\x1f');
        let Some(pid_raw) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let front_raw = parts.next().unwrap_or("");
        let Ok(pid) = pid_raw.trim().parse::<u32>() else {
            continue;
        };
        let name = name_raw.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let focused = front_raw.trim().eq_ignore_ascii_case("true");
        let is_irori = pid == own_pid || name.eq_ignore_ascii_case("irori");
        out.push(OpenWindow {
            id: WindowRef::MacApp(pid),
            title: name.clone(),
            app: name,
            pid: Some(pid),
            focused,
            is_irori,
        });
    }
    out
}

/// Of the windows `(window, pid)` listed, the first one of `pids`.
pub fn first_window_of<W: Copy>(windows: &[(W, u32)], pids: &HashSet<u32>) -> Option<W> {
    windows
        .iter()
        .find(|(_, pid)| pids.contains(pid))
        .map(|(w, _)| *w)
}

/// Bring a running game's window to the front.
pub async fn raise(game: crate::audio::GameProcess) -> Result<Raised> {
    platform::raise(game).await
}

/// Ask the desktop to minimize or park a running game's window.
pub async fn minimize(game: crate::audio::GameProcess) -> Result<Minimized> {
    platform::minimize(game).await
}

/// List visible open windows on the host desktop/session (excluding Irori
/// itself).
pub async fn list_open() -> Vec<OpenWindow> {
    platform::list_open()
        .await
        .into_iter()
        .filter(|w| !w.is_irori)
        .collect()
}

/// Bring an open desktop window to the foreground.
pub async fn focus_open(id: &WindowRef) -> Result<()> {
    platform::focus_open(id).await
}

/// Politely request an open desktop window to close.
pub async fn close_open(id: &WindowRef) -> Result<()> {
    platform::close_open(id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pids(list: &[u32]) -> HashSet<u32> {
        list.iter().copied().collect()
    }

    #[test]
    fn finds_the_games_window_in_hyprland() {
        let json = r#"[
            {"address": "0x1", "pid": 10, "mapped": true, "class": "firefox"},
            {"address": "0x2", "pid": 42, "mapped": false, "class": "steam_app_0"},
            {"address": "0x3", "pid": 43, "mapped": true, "class": "game.exe"}
        ]"#;
        assert_eq!(
            hyprland_window(json, &pids(&[42, 43])).as_deref(),
            Some("0x3")
        );
        assert_eq!(hyprland_window(json, &pids(&[42])).as_deref(), Some("0x2"));
        assert_eq!(hyprland_window(json, &pids(&[7])), None);
        assert_eq!(hyprland_window("not json", &pids(&[42])), None);
    }

    #[test]
    fn finds_the_games_window_in_sways_tree() {
        let json = r#"{"id": 1, "type": "root", "nodes": [
            {"id": 2, "type": "output", "nodes": [
                {"id": 3, "type": "workspace", "nodes": [
                    {"id": 4, "pid": 10, "app_id": "foot"}
                ], "floating_nodes": [
                    {"id": 9, "pid": 77, "app_id": null, "window_properties": {"class": "game.exe"}}
                ]}
            ]}
        ]}"#;
        assert_eq!(sway_window(json, &pids(&[77])), Some(9));
        assert_eq!(sway_window(json, &pids(&[10, 11])), Some(4));
        assert_eq!(sway_window(json, &pids(&[5])), None);
        assert_eq!(sway_window("[]", &pids(&[5])), None);
    }

    #[test]
    fn picks_the_first_window_of_the_game() {
        let windows = [(100u32, 1), (200, 42), (300, 43)];
        assert_eq!(first_window_of(&windows, &pids(&[43, 42])), Some(200));
        assert_eq!(first_window_of(&windows, &pids(&[9])), None);
    }

    #[test]
    fn parses_open_windows_for_hyprland_sway_and_macos() {
        let hypr = r#"[
            {"address": "0x1", "pid": 10, "mapped": true, "class": "irori", "title": "Irori", "focusHistoryID": 0},
            {"address": "0x2", "pid": 42, "mapped": false, "class": "hidden", "title": "Hidden"},
            {"address": "0x3", "pid": 99, "mapped": true, "class": "steam", "title": "Steam", "focusHistoryID": 1}
        ]"#;
        let hw = parse_hyprland_windows(hypr, 10);
        assert_eq!(hw.len(), 2);
        assert!(hw[0].is_irori);
        assert_eq!(hw[1].id, WindowRef::Hyprland("0x3".into()));
        assert_eq!(hw[1].title, "Steam");
        assert!(!hw[1].is_irori);

        let sway = r#"{"id": 1, "type": "root", "nodes": [
            {"id": 4, "type": "con", "pid": 10, "app_id": "irori", "name": "Irori", "focused": true},
            {"id": 9, "type": "floating_con", "pid": 77, "name": "Discord", "window_properties": {"class": "discord"}, "focused": false}
        ]}"#;
        let sw = parse_sway_windows(sway, 10);
        assert_eq!(sw.len(), 2);
        assert!(sw[0].is_irori);
        assert_eq!(sw[1].id, WindowRef::Sway(9));
        assert_eq!(sw[1].app, "discord");

        let mac = "10\x1fIrori\x1ftrue\n88\x1fSteam\x1ffalse\nbad\n";
        let mw = parse_macos_windows(mac, 10);
        assert_eq!(mw.len(), 2);
        assert!(mw[0].is_irori && mw[0].focused);
        assert_eq!(mw[1].id, WindowRef::MacApp(88));
        assert_eq!(mw[1].title, "Steam");
    }
}

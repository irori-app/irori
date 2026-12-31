//! Linux open-window listing, focusing, and closing across Hyprland, Sway,
//! KWin Wayland/X11 D-Bus, and X11/XWayland/Gamescope (`x11rb`).

use std::collections::HashMap;

use anyhow::{Context as _, Result, bail};

use super::platform::tool;
use super::{OpenWindow, WindowRef, parse_hyprland_windows, parse_sway_windows};

async fn list_kwin_windows(own_pid: u32) -> Option<Vec<OpenWindow>> {
    use ashpd::zbus::zvariant::OwnedValue;
    use ashpd::zbus::{Connection, Proxy};

    type RunnerMatch = (
        String,
        String,
        String,
        i32,
        f64,
        HashMap<String, OwnedValue>,
    );

    let session = Connection::session().await.ok()?;
    let runner = Proxy::new(
        &session,
        "org.kde.KWin",
        "/WindowsRunner",
        "org.kde.krunner1",
    )
    .await
    .ok()?;
    let kwin = Proxy::new(&session, "org.kde.KWin", "/KWin", "org.kde.KWin")
        .await
        .ok()?;
    let matches: Vec<RunnerMatch> = runner.call("Match", &(" ",)).await.ok()?;
    let mut seen_uuids = std::collections::HashSet::new();
    let mut windows = Vec::new();
    for (match_id, text, ..) in matches {
        let Some(uuid) = match_id.strip_prefix("0_") else {
            continue;
        };
        if !seen_uuids.insert(uuid.to_owned()) {
            continue;
        }
        let Ok(info) = kwin
            .call::<_, _, HashMap<String, OwnedValue>>("getWindowInfo", &(uuid,))
            .await
        else {
            continue;
        };
        let pid = info.get("pid").and_then(|v| {
            u32::try_from(v)
                .ok()
                .or_else(|| i32::try_from(v).ok().and_then(|p| u32::try_from(p).ok()))
        });
        let caption = info
            .get("caption")
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| text.clone());
        let app = info
            .get("resourceClass")
            .or_else(|| info.get("desktopFile"))
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
            .unwrap_or_default();
        if caption.trim().is_empty() && app.trim().is_empty() {
            continue;
        }
        let focused = info
            .get("active")
            .and_then(|v| bool::try_from(v.try_clone().ok()?).ok())
            .unwrap_or(false);
        let is_irori = pid == Some(own_pid) || app.eq_ignore_ascii_case("irori");
        windows.push(OpenWindow {
            id: WindowRef::Kwin(match_id),
            title: if caption.trim().is_empty() {
                app.clone()
            } else {
                caption
            },
            app,
            pid,
            focused,
            is_irori,
        });
    }
    Some(windows)
}

async fn kwin_run_action(match_id: &str, action: &str) -> Result<()> {
    use ashpd::zbus::{Connection, Proxy};

    let session = Connection::session()
        .await
        .context("connecting to session D-Bus")?;
    let runner = Proxy::new(
        &session,
        "org.kde.KWin",
        "/WindowsRunner",
        "org.kde.krunner1",
    )
    .await
    .context("KWin WindowsRunner is unavailable")?;
    runner
        .call::<_, _, ()>("Run", &(match_id, action))
        .await
        .context("KWin window action failed")?;
    Ok(())
}

fn read_x11_string_prop(
    conn: &x11rb::rust_connection::RustConnection,
    window: u32,
    atom: u32,
) -> Option<String> {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};

    let reply = conn
        .get_property(false, window, atom, AtomEnum::ANY, 0, 1024)
        .ok()?
        .reply()
        .ok()?;
    if reply.value.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(&reply.value);
    let cleaned = text.trim_matches('\0').trim();
    (!cleaned.is_empty()).then(|| cleaned.to_string())
}

fn read_x11_wm_class(conn: &x11rb::rust_connection::RustConnection, window: u32) -> String {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};

    let Ok(cookie) = conn.get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)
    else {
        return String::new();
    };
    let Ok(reply) = cookie.reply() else {
        return String::new();
    };
    // WM_CLASS is `instance\0class\0`; prefer class if non-empty.
    let parts: Vec<String> = reply
        .value
        .split(|&b| b == 0)
        .map(|s| String::from_utf8_lossy(s).trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    parts
        .last()
        .or_else(|| parts.first())
        .cloned()
        .unwrap_or_default()
}

fn list_x11_windows(own_pid: u32) -> Result<Vec<OpenWindow>> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, MapState};

    let (conn, screen) = x11rb::connect(None).context("connecting to the X server")?;
    let root = conn
        .setup()
        .roots
        .get(screen)
        .context("missing X11 screen")?
        .root;
    let net_client_list = conn.intern_atom(false, b"_NET_CLIENT_LIST")?.reply()?.atom;
    let net_active_window = conn
        .intern_atom(false, b"_NET_ACTIVE_WINDOW")?
        .reply()?
        .atom;
    let net_wm_name = conn.intern_atom(false, b"_NET_WM_NAME")?.reply()?.atom;
    let net_wm_pid = conn.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;

    let active_win = conn
        .get_property(false, root, net_active_window, AtomEnum::WINDOW, 0, 1)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().and_then(|mut it| it.next()));

    let mut windows: Vec<u32> = conn
        .get_property(false, root, net_client_list, AtomEnum::WINDOW, 0, 4096)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().map(Iterator::collect))
        .unwrap_or_default();

    // Gamescope and minimal XWayland compositors may not populate `_NET_CLIENT_LIST`.
    // Fall back to direct mapped children of root via `query_tree`.
    if windows.is_empty()
        && let Ok(tree) = conn.query_tree(root)?.reply()
    {
        for child in tree.children {
            let Ok(attr) = conn.get_window_attributes(child)?.reply() else {
                continue;
            };
            if attr.map_state == MapState::VIEWABLE && !attr.override_redirect {
                windows.push(child);
            }
        }
    }

    let mut out = Vec::new();
    for win in windows {
        let title = read_x11_string_prop(&conn, win, net_wm_name)
            .or_else(|| read_x11_string_prop(&conn, win, u32::from(AtomEnum::WM_NAME)));
        let app = read_x11_wm_class(&conn, win);
        let pid = conn
            .get_property(false, win, net_wm_pid, AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().and_then(|mut it| it.next()));
        let title = match title {
            Some(t) => t,
            None if !app.is_empty() => app.clone(),
            None => continue,
        };
        let is_irori = pid == Some(own_pid) || app.eq_ignore_ascii_case("irori");
        out.push(OpenWindow {
            id: WindowRef::X11(win),
            title,
            app,
            pid,
            focused: active_win == Some(win),
            is_irori,
        });
    }
    Ok(out)
}

fn focus_x11_window(win: u32) -> Result<()> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{
        ClientMessageEvent, ConnectionExt as _, EventMask, InputFocus, StackMode,
    };

    let (conn, screen) = x11rb::connect(None).context("connecting to the X server")?;
    let root = conn
        .setup()
        .roots
        .get(screen)
        .context("missing X11 screen")?
        .root;
    let active = conn
        .intern_atom(false, b"_NET_ACTIVE_WINDOW")?
        .reply()?
        .atom;
    let event = ClientMessageEvent::new(32, win, active, [2u32, 0, 0, 0, 0]);
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    )?;
    // Also raise + set input focus as a best-effort fallback for minimal XWayland WMs.
    if let Err(err) = conn.configure_window(
        win,
        &x11rb::protocol::xproto::ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
    ) {
        tracing::debug!("X11 configure_window raise failed: {err}");
    }
    if let Err(err) = conn.set_input_focus(InputFocus::PARENT, win, x11rb::CURRENT_TIME) {
        tracing::debug!("X11 set_input_focus failed: {err}");
    }
    conn.flush()?;
    Ok(())
}

fn close_x11_window(win: u32) -> Result<()> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask};

    let (conn, screen) = x11rb::connect(None).context("connecting to the X server")?;
    let root = conn
        .setup()
        .roots
        .get(screen)
        .context("missing X11 screen")?
        .root;
    let close = conn.intern_atom(false, b"_NET_CLOSE_WINDOW")?.reply()?.atom;
    let event = ClientMessageEvent::new(32, win, close, [0u32, 2u32, 0, 0, 0]);
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    )?;
    // Also send ICCCM WM_DELETE_WINDOW directly for minimal compositors (gamescope).
    let wm_protocols = conn.intern_atom(false, b"WM_PROTOCOLS")?.reply()?.atom;
    let wm_delete = conn.intern_atom(false, b"WM_DELETE_WINDOW")?.reply()?.atom;
    let delete_ev = ClientMessageEvent::new(32, win, wm_protocols, [wm_delete, 0, 0, 0, 0]);
    if let Err(err) = conn.send_event(false, win, EventMask::NO_EVENT, delete_ev) {
        tracing::debug!("X11 WM_DELETE_WINDOW send_event failed: {err}");
    }
    conn.flush()?;
    Ok(())
}

pub(super) async fn list_open() -> Vec<OpenWindow> {
    let own_pid = std::process::id();
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        && let Ok(json) = tool("hyprctl", &["clients", "-j"]).await
    {
        return parse_hyprland_windows(&json, own_pid);
    }
    if std::env::var_os("SWAYSOCK").is_some()
        && let Ok(json) = tool("swaymsg", &["-t", "get_tree"]).await
    {
        return parse_sway_windows(&json, own_pid);
    }
    if let Some(windows) = list_kwin_windows(own_pid).await
        && !windows.is_empty()
    {
        return windows;
    }
    if std::env::var_os("DISPLAY").is_some()
        && let Ok(Ok(windows)) =
            irori_core::task::spawn_blocking(move || list_x11_windows(own_pid)).await
    {
        return windows;
    }
    Vec::new()
}

/// List candidate open windows for politely closing Steam's main window on
/// Linux: Hyprland, Sway, then X11/XWayland (`x11rb`). Intentionally skips
/// KWin's `/WindowsRunner` because Steam runs under XWayland and Plasma 6's
/// `/WindowsRunner` `0_<uuid>` matches activate/raise windows rather than
/// closing them cleanly.
pub(super) async fn list_steam_candidate_windows() -> Vec<OpenWindow> {
    let own_pid = std::process::id();
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        && let Ok(json) = tool("hyprctl", &["clients", "-j"]).await
    {
        return parse_hyprland_windows(&json, own_pid);
    }
    if std::env::var_os("SWAYSOCK").is_some()
        && let Ok(json) = tool("swaymsg", &["-t", "get_tree"]).await
    {
        return parse_sway_windows(&json, own_pid);
    }
    if std::env::var_os("DISPLAY").is_some()
        && let Ok(Ok(windows)) =
            irori_core::task::spawn_blocking(move || list_x11_windows(own_pid)).await
    {
        return windows;
    }
    Vec::new()
}

pub(super) async fn focus_open(id: &WindowRef) -> Result<()> {
    match id {
        WindowRef::Hyprland(addr) => {
            let target = format!("address:{addr}");
            if let Err(err) = tool(
                "hyprctl",
                &["dispatch", "movetoworkspace", &format!("e+0,{target}")],
            )
            .await
            {
                tracing::debug!("hyprctl movetoworkspace failed: {err:#}");
            }
            tool("hyprctl", &["dispatch", "focuswindow", &target]).await?;
            Ok(())
        }
        WindowRef::Sway(con_id) => {
            let selector = format!("[con_id={con_id}]");
            if let Err(err) = tool("swaymsg", &[&selector, "scratchpad", "show"]).await {
                tracing::debug!("swaymsg scratchpad show failed: {err:#}");
            }
            tool("swaymsg", &[&selector, "focus"]).await?;
            Ok(())
        }
        WindowRef::Kwin(match_id) => kwin_run_action(match_id, "").await,
        WindowRef::X11(win) => {
            let win = *win;
            irori_core::task::spawn_blocking(move || focus_x11_window(win))
                .await
                .context("focusing X11 window")?
        }
        _ => bail!("unsupported window reference for Linux"),
    }
}

pub(super) async fn close_open(id: &WindowRef) -> Result<()> {
    match id {
        WindowRef::Hyprland(addr) => {
            let target = format!("address:{addr}");
            tool("hyprctl", &["dispatch", "closewindow", &target]).await?;
            Ok(())
        }
        WindowRef::Sway(con_id) => {
            let selector = format!("[con_id={con_id}]");
            tool("swaymsg", &[&selector, "kill"]).await?;
            Ok(())
        }
        WindowRef::Kwin(match_id) => kwin_run_action(match_id, "close").await,
        WindowRef::X11(win) => {
            let win = *win;
            irori_core::task::spawn_blocking(move || close_x11_window(win))
                .await
                .context("closing X11 window")?
        }
        _ => bail!("unsupported window reference for Linux"),
    }
}

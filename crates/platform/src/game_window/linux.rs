//! Linux: Hyprland, sway, KWin Wayland D-Bus, then X11 (see the parent module).

use std::collections::{HashMap, HashSet};

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::process::{self, RunOptions};

use super::{Minimized, Raised, first_window_of, hyprland_window, sway_window};
use crate::audio::{GameProcess, belongs_to, parse_stat};

const HYPR_BG_WORKSPACE: &str = "special:irori-bg";

/// The game's processes: those in its process group or descending from
/// the process Irori started, plus any watcher/handoff PIDs and any enclosing
/// `gamescope` compositor ancestor (which owns the visible window when a Steam
/// or non-Steam game runs inside gamescope).
pub(super) fn game_pids(game: &GameProcess) -> HashSet<u32> {
    let mut roots = Vec::with_capacity(1 + game.extra_pids.len());
    roots.push(game.pid);
    roots.extend_from_slice(&game.extra_pids);
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return roots.into_iter().collect();
    };
    let table: HashMap<u32, (u32, u32)> = dir
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            Some((pid, parse_stat(&stat)?))
        })
        .collect();
    let mut pids: HashSet<u32> = table
        .keys()
        .copied()
        .filter(|pid| roots.iter().any(|&root| belongs_to(*pid, root, &table)))
        .collect();
    pids.extend(roots.iter().copied());
    // Walk up the parent chain to catch enclosing `gamescope` windows (e.g.
    // `gamescope -> gamescopereaper -> reaper -> proton -> game.exe`).
    for &root in &roots {
        let mut cur = root;
        for _ in 0..16 {
            let Some(&(ppid, _)) = table.get(&cur) else {
                break;
            };
            if ppid <= 1 || ppid == cur {
                break;
            }
            if let Ok(comm) = std::fs::read_to_string(format!("/proc/{ppid}/comm")) {
                let name = comm.trim();
                if name == "gamescope" || name == "gamescope-wl" {
                    pids.insert(ppid);
                    break;
                }
            }
            cur = ppid;
        }
    }
    pids
}

pub(super) async fn tool_command(name: &str, args: &[&str]) -> Result<CommandSpec> {
    let program = irori_core_io::host::find_program(name)
        .await
        .with_context(|| format!("{name} isn't installed"))?;
    Ok(irori_core_io::host::command(
        CommandSpec::new(program).args(args.iter().copied()),
    ))
}

/// Run a compositor's tool (on the host inside the Flatpak); its output.
pub(super) async fn tool(name: &str, args: &[&str]) -> Result<String> {
    let spec = tool_command(name, args).await?;
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        bail!("{name}: {}", out.error_summary());
    }
    Ok(out.stdout)
}

/// Pick the first KWin `/WindowsRunner` match id whose PID belongs to `pids`.
fn pick_kwin_window_match<'a>(
    candidates: &'a [(String, u32)],
    pids: &HashSet<u32>,
) -> Option<&'a str> {
    candidates
        .iter()
        .find(|(match_id, pid)| match_id.starts_with("0_") && pids.contains(pid))
        .map(|(match_id, _)| match_id.as_str())
}

type KwinInfo = HashMap<String, ashpd::zbus::zvariant::OwnedValue>;

async fn kwin_windows() -> Result<Option<Vec<(String, u32, KwinInfo)>>> {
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

    let Ok(session) = Connection::session().await else {
        return Ok(None);
    };
    let Ok(runner) = Proxy::new(
        &session,
        "org.kde.KWin",
        "/WindowsRunner",
        "org.kde.krunner1",
    )
    .await
    else {
        return Ok(None);
    };
    let Ok(kwin) = Proxy::new(&session, "org.kde.KWin", "/KWin", "org.kde.KWin").await else {
        return Ok(None);
    };
    let Ok(matches): Result<Vec<RunnerMatch>, _> = runner.call("Match", &(" ",)).await else {
        return Ok(None);
    };
    let mut candidates = Vec::new();
    for (match_id, ..) in matches {
        let Some(uuid) = match_id.strip_prefix("0_") else {
            continue;
        };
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
        if let Some(pid) = pid {
            candidates.push((match_id, pid, info));
        }
    }
    Ok(Some(candidates))
}

pub(super) async fn kwin_game_bounds(pids: &HashSet<u32>) -> Option<super::WindowRect> {
    let windows = kwin_windows().await.ok()??;
    super::monitor::game_window(windows.iter().filter_map(|(_, pid, info)| {
        if !pids.contains(pid)
            || info.get("minimized").and_then(|v| bool::try_from(v).ok()) == Some(true)
        {
            return None;
        }
        let value = |key| i32::try_from(info.get(key)?).ok();
        let active = info.get("active").and_then(|v| bool::try_from(v).ok()) == Some(true);
        Some((
            active,
            super::WindowRect {
                x: value("x")?,
                y: value("y")?,
                width: u32::try_from(value("width")?).ok()?,
                height: u32::try_from(value("height")?).ok()?,
            },
        ))
    }))
}

/// Locate the KWin `/WindowsRunner` match id belonging to `pids` on KDE Plasma.
async fn kwin_find_window_match(pids: &HashSet<u32>) -> Result<Option<Option<String>>> {
    let Some(windows) = kwin_windows().await? else {
        return Ok(None);
    };
    let candidates: Vec<_> = windows.into_iter().map(|(id, pid, _)| (id, pid)).collect();
    Ok(Some(
        pick_kwin_window_match(&candidates, pids).map(str::to_string),
    ))
}

/// Activate/raise a window belonging to `pids` on KDE Plasma (KWin Wayland/X11)
/// via `org.kde.KWin /WindowsRunner`.
async fn kwin_activate_window(pids: &HashSet<u32>) -> Result<Option<bool>> {
    use ashpd::zbus::{Connection, Proxy};

    let Some(found) = kwin_find_window_match(pids).await? else {
        return Ok(None);
    };
    let Some(match_id) = found else {
        return Ok(Some(false));
    };
    let Ok(session) = Connection::session().await else {
        return Ok(None);
    };
    let Ok(runner) = Proxy::new(
        &session,
        "org.kde.KWin",
        "/WindowsRunner",
        "org.kde.krunner1",
    )
    .await
    else {
        return Ok(None);
    };
    runner
        .call::<_, _, ()>("Run", &(match_id.as_str(), ""))
        .await?;
    Ok(Some(true))
}

/// Minimize a window belonging to `pids` (and optional KWin `uuid`) on KDE
/// Plasma 6 Wayland via `org.kde.KWin /Scripting`, because `/WindowsRunner`
/// exposes no minimize action and calling `Run(..., "minimize")` activates the
/// game window instead.
async fn kwin_minimize_via_scripting(
    pids: &HashSet<u32>,
    uuid: Option<&str>,
) -> Result<Option<bool>> {
    use ashpd::zbus::{Connection, Proxy};

    let Ok(session) = Connection::session().await else {
        return Ok(None);
    };
    let Ok(scripting) = Proxy::new(
        &session,
        "org.kde.KWin",
        "/Scripting",
        "org.kde.kwin.Scripting",
    )
    .await
    else {
        return Ok(None);
    };

    let pid_list = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let safe_uuid = uuid
        .filter(|u| {
            u.chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '{' | '}' | '-'))
        })
        .unwrap_or("");
    let script_body = format!(
        "(function(){{var u=\"{safe_uuid}\";var p=[{pid_list}];\
         var ws=typeof workspace.windowList===\"function\"?workspace.windowList():workspace.clientList();\
         for(var i=0;i<ws.length;i++){{var w=ws[i];if(!w)continue;\
         if((u&&w.internalId&&w.internalId.toString()===u)||p.indexOf(w.pid)!==-1){{w.minimized=true;}}}}\
         }})();"
    );
    let plugin_name = format!("irori_min_{}", std::process::id());
    let script_path = std::env::temp_dir().join(format!("{plugin_name}.js"));
    if std::fs::write(&script_path, script_body).is_err() {
        return Ok(None);
    }
    let path_str = script_path.to_string_lossy().into_owned();
    let _ = scripting
        .call::<_, _, bool>("unloadScript", &(plugin_name.as_str(),))
        .await;
    let loaded = scripting
        .call::<_, _, i32>("loadScript", &(path_str.as_str(), plugin_name.as_str()))
        .await;
    let ran = match loaded {
        Ok(id) if id >= 0 => {
            let obj_path = format!("/Scripting/Script{id}");
            let ok = match Proxy::new(
                &session,
                "org.kde.KWin",
                obj_path.as_str(),
                "org.kde.kwin.Script",
            )
            .await
            {
                Ok(script) => script.call::<_, _, ()>("run", &()).await.is_ok(),
                Err(_) => false,
            };
            let _ = scripting
                .call::<_, _, bool>("unloadScript", &(plugin_name.as_str(),))
                .await;
            ok
        }
        _ => false,
    };
    let _ = std::fs::remove_file(&script_path);
    Ok(Some(ran))
}

/// Order all deduplicated X11 windows belonging to `pids`, placing `active`
/// first when it matches so multi-window game trees (for example a launcher
/// plus a fullscreen game) target the active game window first.
fn matching_x11_windows(
    windows: &[(u32, u32)],
    active: Option<u32>,
    pids: &HashSet<u32>,
) -> Vec<u32> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(active_win) = active
        && windows
            .iter()
            .any(|&(win, pid)| win == active_win && pids.contains(&pid))
        && seen.insert(active_win)
    {
        out.push(active_win);
    }
    for &(win, pid) in windows {
        if pids.contains(&pid) && seen.insert(win) {
            out.push(win);
        }
    }
    out
}

struct X11WindowInventory {
    owned: Vec<(u32, u32)>,
    active: Option<u32>,
}

fn owned_x11_windows(
    conn: &x11rb::rust_connection::RustConnection,
    root: u32,
) -> Result<X11WindowInventory> {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};

    let client_list = conn.intern_atom(false, b"_NET_CLIENT_LIST")?.reply()?.atom;
    let wm_pid = conn.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
    let active = conn
        .intern_atom(false, b"_NET_ACTIVE_WINDOW")
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|a| {
            conn.get_property(false, root, a.atom, AtomEnum::WINDOW, 0, 1)
                .ok()
        })
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().and_then(|mut v| v.next()))
        .filter(|&w| w != 0);
    let list = conn
        .get_property(false, root, client_list, AtomEnum::WINDOW, 0, 4096)?
        .reply()?;
    let windows: Vec<u32> = list.value32().map(Iterator::collect).unwrap_or_default();
    let mut owned = Vec::new();
    for window in windows {
        let Ok(reply) = conn
            .get_property(false, window, wm_pid, AtomEnum::CARDINAL, 0, 1)?
            .reply()
        else {
            continue;
        };
        if let Some(pid) = reply.value32().and_then(|mut v| v.next()) {
            owned.push((window, pid));
        }
    }
    Ok(X11WindowInventory { owned, active })
}

fn find_x11_window(
    conn: &x11rb::rust_connection::RustConnection,
    root: u32,
    pids: &HashSet<u32>,
) -> Result<Option<u32>> {
    let inventory = owned_x11_windows(conn, root)?;
    Ok(first_window_of(&inventory.owned, pids))
}

/// Ask the X server's window manager to make the game's window active, as
/// a pager does (`_NET_ACTIVE_WINDOW` with source 2).
fn raise_x11(pids: &HashSet<u32>) -> Result<Raised> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask};

    let (conn, screen) = x11rb::connect(None).context("connecting to the X server")?;
    let root = conn.setup().roots[screen].root;
    let Some(window) = find_x11_window(&conn, root, pids)? else {
        return Ok(Raised::NoWindow);
    };
    let active = conn
        .intern_atom(false, b"_NET_ACTIVE_WINDOW")?
        .reply()?
        .atom;
    let event = ClientMessageEvent::new(32, window, active, [2u32, 0, 0, 0, 0]);
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    )?;
    conn.flush()?;
    Ok(Raised::Raised)
}

/// Ask the X server's window manager to iconify (minimize) all matching
/// game windows (`WM_CHANGE_STATE` with `IconicState = 3`), prioritizing the
/// active window first so multi-window launchers do not shield the game.
fn minimize_x11(pids: &HashSet<u32>) -> Result<Minimized> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask};

    let (conn, screen) = x11rb::connect(None).context("connecting to the X server")?;
    let root = conn.setup().roots[screen].root;
    let inventory = owned_x11_windows(&conn, root)?;
    let targets = matching_x11_windows(&inventory.owned, inventory.active, pids);
    if targets.is_empty() {
        return Ok(Minimized::NoWindow);
    }
    let change_state = conn.intern_atom(false, b"WM_CHANGE_STATE")?.reply()?.atom;
    for window in targets {
        let event = ClientMessageEvent::new(32, window, change_state, [3u32, 0, 0, 0, 0]);
        conn.send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )?;
    }
    conn.flush()?;
    Ok(Minimized::Minimized)
}

pub(super) async fn raise(game: GameProcess) -> Result<Raised> {
    let pids = irori_core::task::spawn_blocking(move || game_pids(&game))
        .await
        .unwrap_or_default();
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let clients = tool("hyprctl", &["clients", "-j"]).await?;
        let Some(address) = hyprland_window(&clients, &pids) else {
            return Ok(Raised::NoWindow);
        };
        // Pull back from special:irori-bg if parked there, then focus.
        let _ = tool(
            "hyprctl",
            &[
                "dispatch",
                "movetoworkspace",
                &format!("e+0,address:{address}"),
            ],
        )
        .await;
        let target = format!("address:{address}");
        tool("hyprctl", &["dispatch", "focuswindow", &target]).await?;
        return Ok(Raised::Raised);
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        let tree = tool("swaymsg", &["-t", "get_tree"]).await?;
        let Some(id) = sway_window(&tree, &pids) else {
            return Ok(Raised::NoWindow);
        };
        let selector = format!("[con_id={id}]");
        let _ = tool("swaymsg", &[&selector, "scratchpad", "show"]).await;
        tool("swaymsg", &[&selector, "focus"]).await?;
        return Ok(Raised::Raised);
    }
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let mut kwin_supported = false;
    if let Ok(Some(found)) = kwin_activate_window(&pids).await {
        if found {
            return Ok(Raised::Raised);
        }
        kwin_supported = true;
    }
    if std::env::var_os("DISPLAY").is_some() {
        let raised = irori_core::task::spawn_blocking(move || raise_x11(&pids))
            .await
            .context("The game's window couldn't be looked for")?;
        return match raised {
            Ok(Raised::NoWindow) if wayland && !kwin_supported => Ok(Raised::Unsupported),
            other => other,
        };
    }
    if kwin_supported {
        return Ok(Raised::NoWindow);
    }
    Ok(Raised::Unsupported)
}

pub(super) async fn minimize(game: GameProcess) -> Result<Minimized> {
    let pids = irori_core::task::spawn_blocking(move || game_pids(&game))
        .await
        .unwrap_or_default();
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let clients = tool("hyprctl", &["clients", "-j"]).await?;
        let Some(address) = hyprland_window(&clients, &pids) else {
            return Ok(Minimized::NoWindow);
        };
        let arg = format!("{HYPR_BG_WORKSPACE},address:{address}");
        tool("hyprctl", &["dispatch", "movetoworkspacesilent", &arg]).await?;
        return Ok(Minimized::Minimized);
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        let tree = tool("swaymsg", &["-t", "get_tree"]).await?;
        let Some(id) = sway_window(&tree, &pids) else {
            return Ok(Minimized::NoWindow);
        };
        let selector = format!("[con_id={id}]");
        tool("swaymsg", &[&selector, "move", "scratchpad"]).await?;
        return Ok(Minimized::Minimized);
    }
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let mut kwin_supported = false;
    if let Ok(Some(found_match)) = kwin_find_window_match(&pids).await {
        kwin_supported = true;
        if let Some(match_id) = found_match {
            let uuid = match_id.strip_prefix("0_");
            if let Ok(Some(true)) = kwin_minimize_via_scripting(&pids, uuid).await {
                return Ok(Minimized::Minimized);
            }
        }
    }
    if std::env::var_os("DISPLAY").is_some() {
        let min = irori_core::task::spawn_blocking(move || minimize_x11(&pids))
            .await
            .context("The game's window couldn't be looked for")?;
        return match min {
            Ok(Minimized::NoWindow) if wayland && !kwin_supported => Ok(Minimized::Unsupported),
            other => other,
        };
    }
    if kwin_supported {
        return Ok(Minimized::NoWindow);
    }
    Ok(Minimized::Unsupported)
}

pub(super) async fn list_open() -> Vec<super::OpenWindow> {
    super::open_linux::list_open().await
}

pub(super) async fn focus_open(id: &super::WindowRef) -> Result<()> {
    super::open_linux::focus_open(id).await
}

pub(super) async fn close_open(id: &super::WindowRef) -> Result<()> {
    super::open_linux::close_open(id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_matching_kwin_window_by_pid() {
        let candidates = vec![
            ("1_non_activate".to_string(), 42),
            ("0_other".to_string(), 99),
            ("0_game".to_string(), 42),
        ];
        let pids = HashSet::from([42]);
        assert_eq!(pick_kwin_window_match(&candidates, &pids), Some("0_game"));
        assert_eq!(
            pick_kwin_window_match(&candidates, &HashSet::from([777])),
            None
        );
    }

    #[test]
    fn matching_x11_windows_prefers_active_game_and_includes_all_matching_windows() {
        let owned = vec![
            (100, 10), // unrelated app
            (200, 42), // launcher (for example Rockstar Launcher or REDlauncher)
            (300, 43), // active fullscreen game window
            (200, 42), // duplicate entry
        ];
        let pids = HashSet::from([42, 43]);
        assert_eq!(
            matching_x11_windows(&owned, Some(300), &pids),
            vec![300, 200]
        );
        assert_eq!(
            matching_x11_windows(&owned, Some(100), &pids),
            vec![200, 300]
        );
        assert_eq!(matching_x11_windows(&owned, None, &pids), vec![200, 300]);
        assert!(matching_x11_windows(&owned, Some(300), &HashSet::from([999])).is_empty());
    }
}

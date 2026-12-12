//! Linux: Hyprland, sway, KWin Wayland D-Bus, then X11 (see the parent module).

use std::collections::{HashMap, HashSet};

use anyhow::{Context as _, Result, bail};
use irori_core::process::{self, CommandSpec, RunOptions};

use super::{Minimized, Raised, first_window_of, hyprland_window, sway_window};
use crate::audio::{GameProcess, belongs_to, parse_stat};

const HYPR_BG_WORKSPACE: &str = "special:irori-bg";

/// The game's processes: those in its process group or descending from
/// the process Irori started, plus any watcher/handoff PIDs and any enclosing
/// `gamescope` compositor ancestor (which owns the visible window when a Steam
/// or non-Steam game runs inside gamescope).
fn game_pids(game: &GameProcess) -> HashSet<u32> {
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

/// Run a compositor's tool (on the host inside the Flatpak); its output.
async fn tool(name: &str, args: &[&str]) -> Result<String> {
    let program = irori_core::host::find_program(name)
        .await
        .with_context(|| format!("{name} isn't installed"))?;
    let spec = irori_core::host::command(CommandSpec::new(program).args(args.iter().copied()));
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

/// Locate a window belonging to `pids` on KDE Plasma (KWin Wayland/X11) via
/// `org.kde.KWin /WindowsRunner` + `/KWin::getWindowInfo`, then run `action`
/// (`""` to activate/raise, `"minimize"` to minimize).
async fn kwin_window_action(pids: &HashSet<u32>, action: &str) -> Result<Option<bool>> {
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
            candidates.push((match_id, pid));
        }
    }
    let Some(match_id) = pick_kwin_window_match(&candidates, pids) else {
        return Ok(Some(false));
    };
    runner.call::<_, _, ()>("Run", &(match_id, action)).await?;
    Ok(Some(true))
}

fn find_x11_window(
    conn: &x11rb::rust_connection::RustConnection,
    root: u32,
    pids: &HashSet<u32>,
) -> Result<Option<u32>> {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};

    let client_list = conn.intern_atom(false, b"_NET_CLIENT_LIST")?.reply()?.atom;
    let wm_pid = conn.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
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
    Ok(first_window_of(&owned, pids))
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

/// Ask the X server's window manager to iconify (minimize) the game's window
/// (`WM_CHANGE_STATE` with `IconicState = 3`).
fn minimize_x11(pids: &HashSet<u32>) -> Result<Minimized> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask};

    let (conn, screen) = x11rb::connect(None).context("connecting to the X server")?;
    let root = conn.setup().roots[screen].root;
    let Some(window) = find_x11_window(&conn, root, pids)? else {
        return Ok(Minimized::NoWindow);
    };
    let change_state = conn.intern_atom(false, b"WM_CHANGE_STATE")?.reply()?.atom;
    let event = ClientMessageEvent::new(32, window, change_state, [3u32, 0, 0, 0, 0]);
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    )?;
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
    if let Ok(Some(found)) = kwin_window_action(&pids, "").await {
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
    if let Ok(Some(found)) = kwin_window_action(&pids, "minimize").await {
        if found {
            return Ok(Minimized::Minimized);
        }
        kwin_supported = true;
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
}

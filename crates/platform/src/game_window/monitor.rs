//! Desktop geometry for one open overlay. All window queries run off GPUI.
//! Never infer ownership from an arbitrary desktop's foreground window.

use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use irori_core::{GameId, task};
use serde_json::Value;
use tokio::io::AsyncReadExt as _;
use tokio::sync::watch;

use super::{GameWindowSource, WindowRect, platform};

mod x11;
pub use x11::{PresentationStream, watch_x11_popup};

/// Multiple windows from the same launch (e.g. launcher and game) without a
/// clear foreground owner are ambiguous. Keep the drawer on its own output.
pub(super) fn game_window(
    windows: impl IntoIterator<Item = (bool, WindowRect)>,
) -> Option<WindowRect> {
    let mut single = None;
    let mut count = 0;
    for (focused, bounds) in windows {
        if bounds.width == 0 || bounds.height == 0 {
            continue;
        }
        if focused {
            return Some(bounds);
        }
        count += 1;
        single = Some(bounds);
    }
    single.filter(|_| count == 1)
}

fn wayland_bounds(json: &str, pids: &HashSet<u32>) -> Option<WindowRect> {
    let tree: Value = irori_core_io::json_store::from_str(json).ok()?;
    let mut nodes: Vec<&Value> = tree
        .as_array()
        .map_or_else(|| vec![&tree], |v| v.iter().collect());
    let mut windows = Vec::new();
    while let Some(node) = nodes.pop() {
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node.get(key).and_then(Value::as_array) {
                nodes.extend(children);
            }
        }
        if !node
            .get("pid")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .is_some_and(|pid| pids.contains(&pid))
            || node.get("mapped").and_then(Value::as_bool) == Some(false)
            || node.get("visible").and_then(Value::as_bool) == Some(false)
            || node.get("hidden").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let (x, y, w, h) = if let Some(rect) = node.get("rect") {
            (
                rect.get("x")?,
                rect.get("y")?,
                rect.get("width")?,
                rect.get("height")?,
            )
        } else {
            let (at, size) = (node.get("at")?, node.get("size")?);
            (at.get(0)?, at.get(1)?, size.get(0)?, size.get(1)?)
        };
        let focused = node.get("focused").and_then(Value::as_bool) == Some(true)
            || node.get("focusHistoryID").and_then(Value::as_i64) == Some(0);
        windows.push((
            focused,
            WindowRect {
                x: i32::try_from(x.as_i64()?).ok()?,
                y: i32::try_from(y.as_i64()?).ok()?,
                width: u32::try_from(w.as_u64()?).ok()?,
                height: u32::try_from(h.as_u64()?).ok()?,
            },
        ));
    }
    game_window(windows)
}

/// Wayland itself has no API for another client's geometry. Query only
/// desktops exposing it, only while an open drawer has multiple outputs.
pub async fn watch_wayland_game(
    source: impl GameWindowSource + Send + 'static,
    game: GameId,
    changes: watch::Sender<Option<WindowRect>>,
) -> Result<()> {
    let command = if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        Some(("hyprctl", ["clients", "-j"]))
    } else if std::env::var_os("SWAYSOCK").is_some() {
        Some(("swaymsg", ["-t", "get_tree"]))
    } else if crate::capture::is_kde_desktop(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref()) {
        None
    } else {
        return Ok(());
    };
    let Some(process) = source.window_process(&game) else {
        return Ok(());
    };
    let command = match command {
        Some((name, args)) => Some(platform::tool_command(name, &args).await?),
        None => None,
    };
    let pids = task::spawn_blocking(move || platform::game_pids(&process)).await?;
    loop {
        let query = async {
            let Some(spec) = &command else {
                return Ok::<_, anyhow::Error>(platform::kwin_game_bounds(&pids).await);
            };
            // spawn_piped kills the query on timeout or when the drawer closes.
            let mut child = irori_core_io::process::spawn_piped(spec)?;
            let mut text = String::new();
            child
                .stdout
                .take()
                .context("no compositor output")?
                .take(1024 * 1024)
                .read_to_string(&mut text)
                .await?;
            ensure!(child.wait().await?.success(), "compositor query failed");
            Ok(wayland_bounds(&text, &pids))
        };
        let bounds = tokio::time::timeout(Duration::from_millis(750), query).await??;
        changes.send_if_modified(|old| std::mem::replace(old, bounds) != bounds);
        tokio::select! {
            () = changes.closed() => return Ok(()),
            () = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_queries_only_select_visible_windows_of_this_game() {
        let pids = HashSet::from([10, 12]);
        let game = WindowRect {
            x: -1000,
            y: 50,
            width: 960,
            height: 640,
        };
        let clients = r#"[
            {"pid":42, "focusHistoryID":0, "at":[12,40], "size":[400,400]},
            {"pid":10, "mapped":false},
            {"pid":12, "mapped":true, "at":[-1000,50], "size":[960,640]}
        ]"#;
        assert_eq!(wayland_bounds(clients, &pids), Some(game));
        let tree = r#"{"nodes":[{"pid":10,"visible":false}],
            "floating_nodes":[{"pid":12, "focused":true,
            "rect":{"x":-1000,"y":50,"width":960,"height":640}}]}"#;
        assert_eq!(wayland_bounds(tree, &pids), Some(game));
        assert_eq!(wayland_bounds(tree, &HashSet::from([42])), None);
        assert_eq!(wayland_bounds("invalid", &pids), None);
        let launcher = WindowRect { x: 10, ..game };
        assert_eq!(game_window([(false, launcher), (false, game)]), None);
        assert_eq!(game_window([(false, launcher), (true, game)]), Some(game));
    }
}

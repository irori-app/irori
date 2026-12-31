//! macOS: System Events makes the game's application process frontmost
//! (see the parent module). Of the game's processes only those with a
//! window are application processes to System Events; the others are
//! skipped by the script.

use std::collections::HashSet;

use anyhow::{Result, bail};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::process::{self, RunOptions};

use super::{Minimized, OpenWindow, Raised, WindowRef, parse_macos_windows};
use crate::audio::{GameProcess, session_pids};
use crate::follow::Proc;

fn game_pids(game: &GameProcess) -> Vec<u32> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let table: Vec<Proc> = match System::new() {
        Ok(mut sys) => {
            sys.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing(),
            );
            sys.processes()
                .values()
                .map(|p| Proc {
                    pid: p.pid().as_u32(),
                    parent: p.parent().map(|p| p.as_u32()),
                    start: p.start_time(),
                })
                .collect()
        }
        Err(e) => {
            tracing::warn!("listing processes for game window lookup: {e}");
            Vec::new()
        }
    };
    let mut pids: HashSet<u32> = session_pids(&table, game.pid, game.since);
    pids.insert(game.pid);
    pids.extend(game.extra_pids.iter().copied());
    let mut pids: Vec<u32> = pids.into_iter().collect();
    pids.sort_unstable();
    pids
}

/// The AppleScript that brings the first of `pids` System Events knows as
/// an application process to the front, and says `raised` or `none`.
pub(super) fn script(pids: &[u32]) -> String {
    let list = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "tell application \"System Events\"\n\
         repeat with p in {{{list}}}\n\
         try\n\
         set frontmost of (first process whose unix id is (p as integer)) to true\n\
         return \"raised\"\n\
         end try\n\
         end repeat\n\
         end tell\n\
         return \"none\""
    )
}

pub(super) async fn raise(game: GameProcess) -> Result<Raised> {
    let pids = irori_core::task::spawn_blocking(move || game_pids(&game))
        .await
        .unwrap_or_default();
    if pids.is_empty() {
        return Ok(Raised::NoWindow);
    }
    let spec = CommandSpec::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script(&pids));
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        bail!("osascript: {}", out.error_summary());
    }
    Ok(if out.stdout.trim() == "raised" {
        Raised::Raised
    } else {
        Raised::NoWindow
    })
}

pub(super) fn hide_script(pids: &[u32]) -> String {
    let list = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "tell application \"System Events\"\n\
         repeat with p in {{{list}}}\n\
         try\n\
         set visible of (first process whose unix id is (p as integer)) to false\n\
         return \"minimized\"\n\
         end try\n\
         end repeat\n\
         end tell\n\
         return \"none\""
    )
}

pub(super) async fn minimize(game: GameProcess) -> Result<Minimized> {
    let pids = irori_core::task::spawn_blocking(move || game_pids(&game))
        .await
        .unwrap_or_default();
    if pids.is_empty() {
        return Ok(Minimized::NoWindow);
    }
    let spec = CommandSpec::new("/usr/bin/osascript")
        .arg("-e")
        .arg(hide_script(&pids));
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        bail!("osascript: {}", out.error_summary());
    }
    Ok(if out.stdout.trim() == "minimized" {
        Minimized::Minimized
    } else {
        Minimized::NoWindow
    })
}

pub(super) async fn list_open() -> Vec<OpenWindow> {
    let script = concat!(
        "tell application \"System Events\"\n",
        "set sep to character id 31\n",
        "set outLines to {}\n",
        "repeat with p in (every application process whose background only is false)\n",
        "try\n",
        "set end of outLines to ((unix id of p as text) & sep & (name of p as text) & sep & (frontmost of p as text))\n",
        "end try\n",
        "end repeat\n",
        "set AppleScript's text item delimiters to linefeed\n",
        "return outLines as text\n",
        "end tell"
    );
    let spec = CommandSpec::new("/usr/bin/osascript").arg("-e").arg(script);
    let Ok(out) = process::run(&spec, RunOptions::default()).await else {
        return Vec::new();
    };
    if !out.success() {
        return Vec::new();
    }
    parse_macos_windows(&out.stdout, std::process::id())
}

pub(super) async fn focus_open(id: &WindowRef) -> Result<()> {
    let WindowRef::MacApp(pid) = *id else {
        bail!("unsupported window reference for macOS");
    };
    let spec = CommandSpec::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script(&[pid]));
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        bail!("osascript: {}", out.error_summary());
    }
    Ok(())
}

pub(super) async fn close_open(id: &WindowRef) -> Result<()> {
    let WindowRef::MacApp(pid) = *id else {
        bail!("unsupported window reference for macOS");
    };
    let quit_script = format!(
        "tell application \"System Events\"\n\
         set targetName to name of (first process whose unix id is {pid})\n\
         end tell\n\
         tell application targetName to quit"
    );
    let spec = CommandSpec::new("/usr/bin/osascript")
        .arg("-e")
        .arg(quit_script);
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        bail!("osascript: {}", out.error_summary());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_tries_each_process_in_turn() {
        let script = script(&[12, 345]);
        assert!(script.contains("repeat with p in {12, 345}"));
        assert!(script.contains("unix id is (p as integer)"));
        assert!(script.ends_with("return \"none\""));
    }
}

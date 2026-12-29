//! Windows: the game's visible top-level windows, raised with
//! `SetForegroundWindow` (see the parent module).

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 window enumeration and foreground FFI")
)]

use std::collections::HashSet;

use anyhow::{Context as _, Result, bail};
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetForegroundWindow, GetWindow, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, SW_MINIMIZE, SW_RESTORE,
    SetForegroundWindow, ShowWindow, ShowWindowAsync, WM_CLOSE,
};

use super::{Minimized, OpenWindow, Raised, WindowRef, first_window_of};
use crate::audio::{GameProcess, session_pids};
use crate::follow::Proc;

#[path = "windows/drawer.rs"]
mod drawer;

fn process_table() -> Vec<Proc> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    match System::new() {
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
    }
}

/// The game's processes and any launcher handoff.
fn game_pids(game: &GameProcess) -> HashSet<u32> {
    let mut pids = session_pids(&process_table(), game.pid, game.since);
    pids.insert(game.pid);
    pids.extend(game.extra_pids.iter().copied());
    if let Some(handoff) = &game.handoff {
        pids.extend(handoff.pids());
    }
    pids
}

unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> i32 {
    // SAFETY: `list` is the `Vec` `top_windows` passed, alive for the
    // whole `EnumWindows` call; the window calls only read.
    unsafe {
        let list = &mut *(list as *mut Vec<(usize, u32)>);
        if IsWindowVisible(window) != 0 && GetWindow(window, GW_OWNER).is_null() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(window, &mut pid);
            list.push((window as usize, pid));
        }
    }
    1
}

/// Every visible top-level window without an owner, with its process.
fn top_windows() -> Vec<(usize, u32)> {
    let mut list: Vec<(usize, u32)> = Vec::new();
    // SAFETY: `collect` only pushes into `list`, which outlives the call.
    unsafe { EnumWindows(Some(collect), &mut list as *mut _ as LPARAM) };
    list
}

/// Bring `window` to the front. Windows lets only the program in front
/// do that, so the call is made once attached to its input thread (and
/// detached right after) when the plain call is refused.
fn class_is(hwnd: HWND, name: &str) -> bool {
    let mut class = [0u16; 128];
    // SAFETY: GetClassNameW writes at most the capacity of this stack buffer.
    let n = unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW(
            hwnd,
            class.as_mut_ptr(),
            class.len() as i32,
        )
    };
    n > 0
        && class
            .iter()
            .copied()
            .take(n as usize)
            .eq(name.encode_utf16())
}

/// Resolve the app inside an ApplicationFrameHost window. Ignore ambiguous
/// frames and dialogs. The overlay still validates the exact process birth.
pub(super) fn event_owner(handle: usize) -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowExW;
    let window = handle as HWND;
    let mut pid = 0;
    // SAFETY: read-only queries on a possibly stale HWND fail closed.
    unsafe {
        if window.is_null()
            || IsWindowVisible(window) == 0
            || IsIconic(window) != 0
            || !GetWindow(window, GW_OWNER).is_null()
            || is_cloaked(window)
            || class_is(window, "#32770")
        {
            return None;
        }
        GetWindowThreadProcessId(window, &mut pid);
        if class_is(window, "ApplicationFrameWindow") {
            let class: Vec<_> = "Windows.UI.Core.CoreWindow\0".encode_utf16().collect();
            let child = FindWindowExW(
                window,
                std::ptr::null_mut(),
                class.as_ptr(),
                std::ptr::null(),
            );
            if child.is_null()
                || !FindWindowExW(window, child, class.as_ptr(), std::ptr::null()).is_null()
            {
                return None;
            }
            pid = 0;
            GetWindowThreadProcessId(child, &mut pid);
        }
    }
    (pid != 0 && pid != std::process::id()).then_some(pid)
}

pub(super) fn launch_window(game: &GameProcess) -> Option<super::LaunchWindow> {
    // SAFETY: GetForegroundWindow has no preconditions. event_owner checks
    // that the handle still belongs to a visible top-level window.
    let handle = unsafe { GetForegroundWindow() } as usize;
    let pid = event_owner(handle)?;
    let mut rect = windows_sys::Win32::Foundation::RECT::default();
    // SAFETY: query only. A destroyed window cannot pass the check.
    let visible = unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(handle as HWND, &mut rect)
    } != 0;
    (visible
        && rect.right.saturating_sub(rect.left) >= 160
        && rect.bottom.saturating_sub(rect.top) >= 90
        && super::binding::drawer_pids(game, &process_table()).contains(&pid))
    .then_some(super::LaunchWindow { handle, pid })
}

fn bring_to_front(window: HWND) -> bool {
    // SAFETY: window calls on a handle `EnumWindows` just listed; a window
    // that closed meanwhile makes them fail, nothing else. The threads are
    // attached for this call only.
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        if SetForegroundWindow(window) != 0 {
            return true;
        }
        let front = GetForegroundWindow();
        let theirs = GetWindowThreadProcessId(front, std::ptr::null_mut());
        let ours = GetCurrentThreadId();
        if theirs == 0 || theirs == ours {
            return false;
        }
        AttachThreadInput(ours, theirs, 1);
        let raised = SetForegroundWindow(window) != 0;
        AttachThreadInput(ours, theirs, 0);
        raised
    }
}

fn raise_now(game: &GameProcess) -> Raised {
    let pids = game_pids(game);
    let Some(window) = first_window_of(&top_windows(), &pids) else {
        return Raised::NoWindow;
    };
    if bring_to_front(window as HWND) {
        Raised::Raised
    } else {
        tracing::info!("Windows kept another window in front of the game's");
        Raised::NoWindow
    }
}

pub(super) async fn raise(game: GameProcess) -> Result<Raised> {
    irori_core::task::spawn_blocking(move || raise_now(&game))
        .await
        .context("The game's window couldn't be looked for")
}

fn minimize_now(game: &GameProcess) -> Minimized {
    let pids = game_pids(game);
    let Some(window) = first_window_of(&top_windows(), &pids) else {
        return Minimized::NoWindow;
    };
    // `ShowWindowAsync` never blocks if the game's message pump is stalled.
    // SAFETY: `window` came from `EnumWindows` just now.
    if unsafe { ShowWindowAsync(window as HWND, SW_MINIMIZE) } != 0 {
        Minimized::Minimized
    } else {
        Minimized::NoWindow
    }
}

pub(super) async fn minimize(game: GameProcess) -> Result<Minimized> {
    irori_core::task::spawn_blocking(move || minimize_now(&game))
        .await
        .context("The game's window couldn't be looked for")
}

fn is_cloaked(window: HWND) -> bool {
    let mut cloaked: u32 = 0;
    // SAFETY: `DwmGetWindowAttribute` writes at most `size_of::<u32>()` bytes
    // into `cloaked` when `DWMWA_CLOAKED` is queried.
    let hr = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED as u32,
            &mut cloaked as *mut u32 as *mut core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    hr >= 0 && cloaked != 0
}

fn window_title(window: HWND) -> String {
    // SAFETY: `GetWindowTextLengthW` and `GetWindowTextW` only read the
    // window's title into our owned UTF-16 buffer.
    unsafe {
        let len = GetWindowTextLengthW(window);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(window, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return String::new();
        }
        let slice = buf.get(..(copied as usize).min(buf.len())).unwrap_or(&[]);
        String::from_utf16_lossy(slice).trim().to_string()
    }
}

fn list_open_now() -> Vec<OpenWindow> {
    let own_pid = std::process::id();
    // SAFETY: `GetForegroundWindow` has no preconditions.
    let front = unsafe { GetForegroundWindow() } as usize;
    let mut out = Vec::new();
    for (hwnd_val, pid) in top_windows() {
        let hwnd = hwnd_val as HWND;
        if is_cloaked(hwnd) {
            continue;
        }
        let title = window_title(hwnd);
        if title.is_empty() {
            continue;
        }
        out.push(OpenWindow {
            id: WindowRef::Win32(hwnd_val),
            app: title.clone(),
            title,
            pid: Some(pid),
            focused: hwnd_val == front,
            is_irori: pid == own_pid,
        });
    }
    out
}

pub(super) async fn list_open() -> Vec<OpenWindow> {
    irori_core::task::spawn_blocking(list_open_now)
        .await
        .unwrap_or_default()
}

pub(super) async fn focus_open(id: &WindowRef) -> Result<()> {
    let WindowRef::Win32(hwnd_val) = *id else {
        bail!("unsupported window reference for Windows");
    };
    let ok = irori_core::task::spawn_blocking(move || bring_to_front(hwnd_val as HWND))
        .await
        .context("focusing window")?;
    if !ok {
        bail!("Windows kept another window in front");
    }
    Ok(())
}

pub(super) async fn close_open(id: &WindowRef) -> Result<()> {
    let WindowRef::Win32(hwnd_val) = *id else {
        bail!("unsupported window reference for Windows");
    };
    let ok = irori_core::task::spawn_blocking(move || {
        // SAFETY: `PostMessageW` posts a non-blocking `WM_CLOSE` to the window
        // handle; invalid handles simply fail with 0.
        unsafe { PostMessageW(hwnd_val as HWND, WM_CLOSE, 0, 0) != 0 }
    })
    .await
    .context("closing window")?;
    if !ok {
        bail!("could not request window close");
    }
    Ok(())
}

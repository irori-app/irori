//! Interactive GPUI popup. Never attach input queues, change another process's
//! window styles or force focus after a foreground change.

use std::num::NonZeroIsize;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use irori_core::GameId;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HWND, RECT, WAIT_TIMEOUT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GW_OWNER, GetForegroundWindow, GetWindow, GetWindowRect, GetWindowThreadProcessId,
    HWND_TOPMOST, IsIconic, IsWindowVisible, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetForegroundWindow,
    SetWindowPos, USER_DEFAULT_SCREEN_DPI,
};

use super::super::{DrawerFocus, DrawerTarget, ForegroundWindow, GameWindowSource, WindowRect};

fn identity(hwnd: HWND) -> Option<ForegroundWindow> {
    let mut pid = 0;
    // SAFETY: read-only window queries write only to the PID local. Invalid
    // handles fail, including a game that closed between queries.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if thread == 0 || pid == 0 || pid == std::process::id() {
        return None;
    }
    // SAFETY: these only inspect the window. Never show or unminimize a game.
    unsafe {
        if IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
            || !GetWindow(hwnd, GW_OWNER).is_null()
            || super::is_cloaked(hwnd)
        {
            return None;
        }
    }
    let mut birth = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: limited query access, four local FILETIMEs and one close for
    // every successful open. Keep the exact creation time across PID reuse.
    unsafe {
        let process = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if process.is_null() {
            return None;
        }
        let read = GetProcessTimes(process, &mut birth, &mut exit, &mut kernel, &mut user);
        let alive = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        CloseHandle(process);
        if read == 0 || !alive {
            return None;
        }
    }
    let created = (u64::from(birth.dwHighDateTime) << 32) | u64::from(birth.dwLowDateTime);
    Some(ForegroundWindow {
        hwnd: hwnd as usize,
        thread,
        pid,
        created,
    })
}

fn foreground() -> HWND {
    // SAFETY: no arguments, no ownership transfer.
    unsafe { GetForegroundWindow() }
}

fn own_popup(popup: NonZeroIsize) -> bool {
    let mut pid = 0;
    // SAFETY: the callback supplies GPUI's HWND. Check that it is still ours.
    unsafe {
        GetWindowThreadProcessId(popup.get() as HWND, &mut pid) != 0 && pid == std::process::id()
    }
}

impl ForegroundWindow {
    pub fn capture() -> Option<Self> {
        identity(foreground())
    }

    /// Resolve all launches off GPUI. One process snapshot for the whole set.
    pub fn bind(
        self,
        launches: Vec<(GameId, Instant)>,
        source: &impl GameWindowSource,
    ) -> Option<DrawerTarget> {
        let table = super::process_table();
        self.owner(launches.into_iter().filter_map(|(game, started)| {
            let mut process = source.window_process(&game)?;
            // The audio lookup uses active play time. Background pauses must
            // not exclude children of a resumed game from the launch tree.
            process.since = SystemTime::now()
                .checked_sub(started.elapsed())?
                .duration_since(UNIX_EPOCH)
                .ok()?
                .as_secs()
                .saturating_sub(1);
            let pids = super::super::binding::drawer_pids(&process, &table);
            Some((game, started, pids))
        }))
    }
}

impl DrawerTarget {
    pub fn game(&self) -> &GameId {
        &self.game
    }

    pub fn focus(
        &self,
        source: &impl GameWindowSource,
        popup: Option<NonZeroIsize>,
    ) -> DrawerFocus {
        let live = identity(self.window.hwnd as HWND);
        let drawer = popup.filter(|h| own_popup(*h)).map(|h| h.get() as usize);
        self.classify(
            live,
            source.window_session(&self.game),
            foreground() as usize,
            drawer,
        )
    }

    /// Once the shell actually owns focus, minimize the matched game window
    /// only. A refused activation or intervening Alt+Tab cancels the switch.
    pub fn minimize_behind(&self, shell: NonZeroIsize, source: &impl GameWindowSource) -> bool {
        if self.focus(source, Some(shell)) != DrawerFocus::Drawer {
            return false;
        }
        // SAFETY: the same visible game HWND, process and session were just
        // revalidated. Asynchronous minimization cannot stall on a hung game.
        unsafe { super::ShowWindowAsync(self.window.hwnd as HWND, super::SW_MINIMIZE) != 0 }
    }

    pub fn session(&self) -> Instant {
        self.started
    }

    /// Full monitor bounds in device pixels, including signed desktop origins.
    pub fn monitor(&self) -> Option<(WindowRect, f32)> {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut x, mut y) = (0, 0);
        // SAFETY: query the matched window only. Both APIs write local outputs.
        unsafe {
            let monitor = MonitorFromWindow(self.window.hwnd as HWND, MONITOR_DEFAULTTONULL);
            if monitor.is_null()
                || GetMonitorInfoW(monitor, &mut info) == 0
                || GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) < 0
                || x == 0
                || x != y
            {
                return None;
            }
        }
        Some((
            bounds(info.rcMonitor)?,
            x as f32 / USER_DEFAULT_SCREEN_DPI as f32,
        ))
    }

    pub fn at_bounds(&self, popup: NonZeroIsize, expected: WindowRect) -> bool {
        let mut actual = RECT::default();
        // SAFETY: only reads an owned popup into a local rectangle.
        own_popup(popup)
            && unsafe { GetWindowRect(popup.get() as HWND, &mut actual) != 0 }
            && bounds(actual) == Some(expected)
    }

    /// Call on the window's own thread, outside GPUI borrows: WM_SIZE and
    /// WM_DPICHANGED re-enter the renderer synchronously.
    pub fn place(
        &self,
        popup: NonZeroIsize,
        rect: WindowRect,
        source: &impl GameWindowSource,
        opening: bool,
    ) -> bool {
        let hwnd = popup.get() as HWND;
        let expected = if opening {
            DrawerFocus::Game
        } else {
            DrawerFocus::Drawer
        };
        // A DPI transition may resize the popup to Windows' suggested bounds.
        // Correct it once, on the new display, without ever re-activating it.
        for _ in 0..2 {
            if !own_popup(popup) || self.focus(source, Some(popup)) != expected {
                return false;
            }
            // SAFETY: only GPUI's popup on this thread, validated above.
            unsafe {
                if SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    rect.x,
                    rect.y,
                    rect.width as i32,
                    rect.height as i32,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                ) == 0
                {
                    return false;
                }
            }
            if self.at_bounds(popup, rect) {
                return true;
            }
        }
        false
    }

    pub fn activate(&self, popup: NonZeroIsize, source: &impl GameWindowSource) -> bool {
        if !own_popup(popup) || self.focus(source, Some(popup)) != DrawerFocus::Game {
            return false;
        }
        // SAFETY: validated GPUI HWND. A successful request alone does not
        // prove ownership; Windows can grant focus to another app meanwhile.
        unsafe { SetForegroundWindow(popup.get() as HWND) };
        self.focus(source, Some(popup)) == DrawerFocus::Drawer
    }

    pub fn restore(&self, popup: NonZeroIsize, source: &impl GameWindowSource) {
        if self.focus(source, Some(popup)) == DrawerFocus::Drawer {
            // SAFETY: just checked this exact live window, process, session
            // and current foreground. Never retry a declined transfer.
            if unsafe { SetForegroundWindow(self.window.hwnd as HWND) } == 0 {
                tracing::debug!("Windows declined to restore the game foreground");
            }
        }
    }
}

fn bounds(rect: RECT) -> Option<WindowRect> {
    let width = rect.right.checked_sub(rect.left)?;
    let height = rect.bottom.checked_sub(rect.top)?;
    (width > 0 && height > 0).then_some(WindowRect {
        x: rect.left,
        y: rect.top,
        width: width as u32,
        height: height as u32,
    })
}

impl DrawerTarget {
    /// Trust only the launch and foreground window pair already bound to the drawer.
    pub fn capture_pid(&self, source: &impl GameWindowSource) -> Option<u32> {
        (source.window_session(&self.game) == Some(self.started)
            && identity(self.window.hwnd as HWND) == Some(self.window))
        .then_some(self.window.pid)
    }

    /// Our own passive, non-activating tool window. No changes to the game.
    pub fn passive_popup(
        &self,
        popup: NonZeroIsize,
        rect: WindowRect,
        source: &impl GameWindowSource,
    ) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongW, SetWindowLongW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TRANSPARENT,
        };
        if !own_popup(popup) || self.focus(source, None) != DrawerFocus::Game {
            return false;
        }
        let hwnd = popup.get() as HWND;
        let mask = (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_LAYERED) as i32;
        // SAFETY: validated our live GPUI popup on its owning thread. GWL_EXSTYLE is a DWORD.
        unsafe {
            let old = GetWindowLongW(hwnd, GWL_EXSTYLE);
            SetWindowLongW(hwnd, GWL_EXSTYLE, old | mask);
            if GetWindowLongW(hwnd, GWL_EXSTYLE) & mask != mask {
                return false;
            }
        }
        self.place(popup, rect, source, true)
    }
}

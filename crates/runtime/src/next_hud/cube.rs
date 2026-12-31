//! X11/XWayland shortcut binding for MangoHud Next (`vkcube` test and game sessions).
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use std::os::{fd::AsFd as _, unix::net::UnixStream};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use x11rb::connection::Connection;
use x11rb::protocol::{
    Event, res,
    xproto::{ConnectionExt, GrabMode, ModMask},
};
use x11rb::rust_connection::RustConnection;

pub(super) fn toggle(dir: &Path) {
    let result = fs::read_to_string(dir.join("bus")).and_then(|address| {
        std::process::Command::new("/usr/bin/busctl")
            .arg(format!("--address={address}"))
            .args([
                "--timeout=1",
                "call",
                "io.mangohud.socket",
                "/io/mangohud/socket",
                "io.mangohud.socket1",
                "toggle_hud",
            ])
            .output()
    });
    match result {
        Ok(out) if out.status.success() => {
            tracing::debug!(hidden = %String::from_utf8_lossy(&out.stdout), "Next cube visibility")
        }
        other => tracing::warn!(?other, "Next cube visibility change failed"),
    }
}

pub(super) fn binding(combo: &str) -> Option<(ModMask, u32)> {
    let mut mods = ModMask::from(0u16);
    let mut symbol = None;
    for key in combo.split('+').map(str::trim) {
        match key {
            "Control_L" | "Control_R" => mods |= ModMask::CONTROL,
            "Shift_L" | "Shift_R" => mods |= ModMask::SHIFT,
            "Alt_L" | "Alt_R" => mods |= ModMask::M1,
            _ if symbol.is_some() => return None,
            _ => {
                symbol = Some(match key {
                    "Delete" => 0xffff,
                    "Insert" => 0xff63,
                    "Home" => 0xff50,
                    "End" => 0xff57,
                    "Prior" => 0xff55,
                    "Next" => 0xff56,
                    "Pause" => 0xff13,
                    "Scroll_Lock" => 0xff14,
                    "Tab" => 0xff09,
                    "grave" => 96,
                    "backslash" => 92,
                    "minus" => 45,
                    "equal" => 61,
                    "space" => 32,
                    s if s.len() == 1 && s.is_ascii() => {
                        s.as_bytes()[0].to_ascii_lowercase() as u32
                    }
                    s => {
                        0xffbd
                            + s.strip_prefix('F')?
                                .parse::<u32>()
                                .ok()
                                .filter(|v| (1..=12).contains(v))?
                    }
                })
            }
        }
    }
    Some((mods, symbol?))
}

pub(super) fn ungrab_all(conn: &RustConnection, window: u32, code: u8, masks: &[ModMask]) {
    for &mask in masks {
        if let Err(e) = conn.ungrab_key(code, window, mask) {
            tracing::debug!("Next hotkey ungrab: {e}");
        }
    }
    if let Err(e) = conn.flush() {
        tracing::debug!("Next hotkey flush: {e}");
    }
}

pub(super) fn grab_combo(
    conn: &RustConnection,
    window: u32,
    combo: &str,
) -> Option<(u8, [ModMask; 4])> {
    let eff = match combo.trim() {
        "" => irori_settings_schema::hud::DEFAULT_TOGGLE_HUD,
        s => s,
    };
    let (mods, sym) = binding(eff)?;
    let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
    let map = conn
        .get_keyboard_mapping(min, max.saturating_sub(min).saturating_add(1))
        .ok()?
        .reply()
        .ok()?;
    let code = map
        .keysyms
        .chunks(usize::from(map.keysyms_per_keycode).max(1))
        .position(|syms| syms.first() == Some(&sym))
        .and_then(|i| u8::try_from(usize::from(min) + i).ok())?;
    let masks = [
        mods,
        mods | ModMask::LOCK,
        mods | ModMask::M2,
        mods | ModMask::LOCK | ModMask::M2,
    ];
    for (i, &mask) in masks.iter().enumerate() {
        if conn
            .grab_key(false, window, mask, code, GrabMode::ASYNC, GrabMode::ASYNC)
            .ok()
            .and_then(|c| c.check().ok())
            .is_none()
        {
            ungrab_all(conn, window, code, masks.get(..i).unwrap_or_default());
            return None;
        }
    }
    conn.flush().ok()?;
    Some((code, masks))
}

#[derive(Default)]
pub(super) struct Controls {
    combo: String,
    grab: Option<(RustConnection, u8)>,
    retry: Option<Instant>,
    last: Option<Instant>,
}
fn key_pressed(conn: &RustConnection, code: u8, last: &mut Option<Instant>) -> bool {
    let mut fired = false;
    while let Ok(Some(ev)) = conn.poll_for_event() {
        if let Event::KeyPress(e) = ev
            && e.detail == code
            && last.is_none_or(|t| t.elapsed() >= Duration::from_millis(350))
        {
            *last = Some(Instant::now());
            fired = true;
        }
    }
    fired
}
impl Controls {
    pub(super) fn bind(&mut self, combo: String) {
        if self.combo != combo {
            self.combo = combo;
            self.grab = None;
            self.retry = None;
        }
    }
    fn attach(&self, dir: &Path) -> Option<(RustConnection, u8)> {
        let pid = fs::read_to_string(dir.join("cube.pid"))
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()?;
        let (conn, _) = RustConnection::connect(None).ok()?;
        let focus = conn.get_input_focus().ok()?.reply().ok()?.focus;
        if focus <= 1 {
            return None;
        }
        res::query_version(&conn, 1, 2).ok()?.reply().ok()?;
        let spec = res::ClientIdSpec {
            client: focus,
            mask: res::ClientIdMask::LOCAL_CLIENT_PID,
        };
        let ids = res::query_client_ids(&conn, &[spec]).ok()?.reply().ok()?;
        if !ids.ids.iter().any(|i| i.value.first() == Some(&pid)) {
            return None;
        }
        let (code, _) = grab_combo(&conn, focus, &self.combo)?;
        Some((conn, code))
    }
    pub(super) fn pressed(&mut self, dir: &Path) -> bool {
        if self.grab.is_none()
            && std::env::var_os("DISPLAY").is_some()
            && self
                .retry
                .is_none_or(|t| t.elapsed() > Duration::from_millis(350))
        {
            self.grab = self.attach(dir);
            self.retry = Some(Instant::now());
        }
        self.grab
            .as_ref()
            .is_some_and(|(conn, key)| key_pressed(conn, *key, &mut self.last))
    }
}
pub(super) struct SessionHotkey(Option<UnixStream>, Option<std::thread::JoinHandle<()>>);
impl SessionHotkey {
    pub(super) fn start(combo: &str) -> Option<Self> {
        std::env::var_os("DISPLAY").filter(|v| !v.is_empty())?;
        let (conn, screen) = RustConnection::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let (code, masks) = grab_combo(&conn, root, combo)?;
        let (wake_tx, wake_rx) = UnixStream::pair().ok()?;
        let thread = std::thread::Builder::new()
            .name("hud-next-key".into())
            .spawn(move || {
                let (mut last, dead) = (None, PollFlags::POLLHUP | PollFlags::POLLERR);
                loop {
                    if key_pressed(&conn, code, &mut last)
                        && let Err(err) = super::session::toggle_hud()
                    {
                        tracing::debug!("MangoHud Next hotkey toggle: {err:#}");
                    }
                    let mut fds = [
                        PollFd::new(conn.stream().as_fd(), PollFlags::POLLIN),
                        PollFd::new(wake_rx.as_fd(), PollFlags::POLLIN),
                    ];
                    match poll(&mut fds, PollTimeout::NONE) {
                        Ok(_)
                            if fds[1].revents().is_some_and(|r| !r.is_empty())
                                || fds[0].revents().is_some_and(|r| r.intersects(dead)) =>
                        {
                            break;
                        }
                        Ok(_) | Err(nix::errno::Errno::EINTR) => {}
                        Err(_) => break,
                    }
                }
                ungrab_all(&conn, root, code, &masks);
            })
            .ok()?;
        Some(Self(Some(wake_tx), Some(thread)))
    }
}
impl Drop for SessionHotkey {
    fn drop(&mut self) {
        self.0.take();
        if let Some(t) = self.1.take()
            && t.join().is_err()
        {
            tracing::debug!("Next hotkey thread panicked on drop");
        }
    }
}

#[cfg(test)]
#[path = "cube_tests.rs"]
mod tests;

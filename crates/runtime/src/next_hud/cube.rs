//! Only bind on the test cube, never on the desktop root or in other games.
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event, res,
        xproto::{ConnectionExt, GrabMode, ModMask},
    },
    rust_connection::RustConnection,
};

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

fn binding(combo: &str) -> Option<(ModMask, u32)> {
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

#[derive(Default)]
pub(super) struct Controls {
    combo: String,
    grab: Option<(RustConnection, u8)>,
    retry: Option<Instant>,
    last: Option<Instant>,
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
        let (mods, sym) = binding(if self.combo.is_empty() {
            irori_settings_schema::hud::DEFAULT_TOGGLE_HUD
        } else {
            &self.combo
        })?;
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
        let min = conn.setup().min_keycode;
        let map = conn
            .get_keyboard_mapping(min, conn.setup().max_keycode - min + 1)
            .ok()?
            .reply()
            .ok()?;
        let code = map
            .keysyms
            .chunks(usize::from(map.keysyms_per_keycode).max(1))
            .position(|syms| syms.first() == Some(&sym))? as u8
            + min;
        for mask in [
            mods,
            mods | ModMask::LOCK,
            mods | ModMask::M2,
            mods | ModMask::LOCK | ModMask::M2,
        ] {
            conn.grab_key(false, focus, mask, code, GrabMode::ASYNC, GrabMode::ASYNC)
                .ok()?
                .check()
                .ok()?;
        }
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
        if let Some((conn, key)) = &self.grab {
            while let Ok(Some(event)) = conn.poll_for_event() {
                if let Event::KeyPress(e) = event
                    && e.detail == *key
                    && self
                        .last
                        .is_none_or(|t| t.elapsed() > Duration::from_millis(350))
                {
                    self.last = Some(Instant::now());
                    return true;
                }
            }
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cube_shortcuts() {
        assert_eq!(binding("Delete"), Some((0u16.into(), 0xffff)));
        assert_eq!(binding("Shift_R+F12"), Some((ModMask::SHIFT, 0xffc9)));
        assert_eq!(
            binding("Alt_L+Control_L+k"),
            Some((ModMask::M1 | ModMask::CONTROL, 107))
        );
        assert!(binding("F77").is_none());
    }
}

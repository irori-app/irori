//! Linux key injection via X11/XWayland `XTest` (`x11rb::protocol::xtest`),
//! with `wtype` fallback for native Wayland wlroots surfaces.

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::process::{self, RunOptions};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::protocol::xtest::ConnectionExt as _;

use super::{
    InjectedKey, KEYSYM_BACKSPACE, KEYSYM_ESCAPE, KEYSYM_RETURN, KEYSYM_SHIFT_L, KEYSYM_TAB,
    char_to_keysym,
};

const KEY_PRESS: u8 = 2;
const KEY_RELEASE: u8 = 3;

fn find_keycode(
    min_kc: u8,
    keysyms_per_kc: usize,
    mapping: &[u32],
    target: u32,
) -> Option<(u8, bool)> {
    if keysyms_per_kc == 0 {
        return None;
    }
    let count = mapping.len() / keysyms_per_kc;
    for i in 0..count {
        let base = i * keysyms_per_kc;
        let kc = min_kc.checked_add(u8::try_from(i).ok()?)?;
        if mapping.get(base).copied() == Some(target) {
            return Some((kc, false));
        }
        if keysyms_per_kc >= 2 && mapping.get(base + 1).copied() == Some(target) {
            return Some((kc, true));
        }
    }
    None
}

fn resolve_x11_keycodes(
    min_kc: u8,
    keysyms_per_kc: usize,
    mapping: &[u32],
    key: &InjectedKey,
) -> Result<Vec<(u8, bool)>> {
    let resolve_sym = |ks: u32| -> Result<(u8, bool)> {
        find_keycode(min_kc, keysyms_per_kc, mapping, ks)
            .with_context(|| format!("keysym 0x{ks:x} is not mapped in the active X11 keymap"))
    };
    match key {
        InjectedKey::Backspace => Ok(vec![resolve_sym(KEYSYM_BACKSPACE)?]),
        InjectedKey::Enter => Ok(vec![resolve_sym(KEYSYM_RETURN)?]),
        InjectedKey::Tab => Ok(vec![resolve_sym(KEYSYM_TAB)?]),
        InjectedKey::Escape => Ok(vec![resolve_sym(KEYSYM_ESCAPE)?]),
        InjectedKey::Text(text) => {
            let mut pairs = Vec::with_capacity(text.chars().count());
            for ch in text.chars() {
                let ks = char_to_keysym(ch).with_context(|| {
                    format!("unsupported control character U+{:04X}", ch as u32)
                })?;
                pairs.push(resolve_sym(ks)?);
            }
            Ok(pairs)
        }
    }
}

fn inject_x11(key: &InjectedKey) -> Result<()> {
    let (conn, _screen) = x11rb::connect(None).context("connecting to X11 for XTest")?;
    let setup = conn.setup();
    let min_kc = setup.min_keycode;
    let max_kc = setup.max_keycode;
    let count = max_kc.saturating_sub(min_kc).saturating_add(1);
    let reply = conn
        .get_keyboard_mapping(min_kc, count)?
        .reply()
        .context("reading X11 keyboard mapping")?;
    let per_kc = usize::from(reply.keysyms_per_keycode);
    let shift_kc = find_keycode(min_kc, per_kc, &reply.keysyms, KEYSYM_SHIFT_L).map(|(kc, _)| kc);

    // Resolve every keycode before sending any fake input so an unmapped
    // character never leaves partial text typed before falling back to wtype.
    let pairs = resolve_x11_keycodes(min_kc, per_kc, &reply.keysyms, key)?;
    for (kc, needs_shift) in pairs {
        if needs_shift && let Some(shift) = shift_kc {
            conn.xtest_fake_input(KEY_PRESS, shift, 0, x11rb::NONE, 0, 0, 0)?;
        }
        conn.xtest_fake_input(KEY_PRESS, kc, 0, x11rb::NONE, 0, 0, 0)?;
        conn.xtest_fake_input(KEY_RELEASE, kc, 0, x11rb::NONE, 0, 0, 0)?;
        if needs_shift && let Some(shift) = shift_kc {
            conn.xtest_fake_input(KEY_RELEASE, shift, 0, x11rb::NONE, 0, 0, 0)?;
        }
    }
    conn.flush()?;
    Ok(())
}

async fn inject_wtype(key: &InjectedKey) -> Result<()> {
    let wtype = irori_core_io::host::find_program("wtype")
        .await
        .context("wtype is not installed")?;
    let spec = match key {
        InjectedKey::Backspace => CommandSpec::new(wtype).args(["-k", "BackSpace"]),
        InjectedKey::Enter => CommandSpec::new(wtype).args(["-k", "Return"]),
        InjectedKey::Tab => CommandSpec::new(wtype).args(["-k", "Tab"]),
        InjectedKey::Escape => CommandSpec::new(wtype).args(["-k", "Escape"]),
        InjectedKey::Text(text) => CommandSpec::new(wtype).arg("--").arg(text),
    };
    let spec = irori_core_io::host::command(spec);
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        bail!("wtype: {}", out.error_summary());
    }
    Ok(())
}

fn prefer_wtype_first(has_wayland: bool, in_gamescope: bool) -> bool {
    has_wayland && !in_gamescope
}

pub(super) async fn inject(key: InjectedKey) -> Result<()> {
    let has_display = std::env::var_os("DISPLAY").is_some();
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let in_gamescope = irori_core::platform::in_gamescope_session();

    // On non-gamescope Wayland (Sway, Hyprland, wlroots), try `wtype` first
    // because it injects into both native Wayland and XWayland surfaces, whereas
    // XTest succeeds silently against XWayland even when a native Wayland game
    // holds focus.
    if prefer_wtype_first(has_wayland, in_gamescope) {
        let wtype_res = inject_wtype(&key).await;
        if wtype_res.is_ok() {
            return Ok(());
        }
        if has_display {
            let key_clone = key.clone();
            let x11_res = irori_core::task::spawn_blocking(move || inject_x11(&key_clone))
                .await
                .context("XTest worker failed")?;
            if x11_res.is_ok() {
                return Ok(());
            }
        }
        return wtype_res;
    }

    if has_display {
        let key_clone = key.clone();
        let x11_res = irori_core::task::spawn_blocking(move || inject_x11(&key_clone))
            .await
            .context("XTest worker failed")?;
        if x11_res.is_ok() {
            return Ok(());
        }
        if has_wayland && inject_wtype(&key).await.is_ok() {
            return Ok(());
        }
        return x11_res;
    }

    if has_wayland {
        return inject_wtype(&key).await;
    }

    bail!("No active X11 or Wayland display for keyboard injection")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_all_x11_keycodes_atomically_or_fails_before_sending() {
        // Minimal 2-keysym-per-keycode map: kc 10 = 'a'/'A', kc 11 = 'b'/'B'.
        let map = [b'a' as u32, b'A' as u32, b'b' as u32, b'B' as u32];
        let ok = resolve_x11_keycodes(10, 2, &map, &InjectedKey::Text("aB".into())).unwrap();
        assert_eq!(ok, vec![(10, false), (11, true)]);

        // Unmapped character causes the whole text resolution to fail atomically.
        assert!(resolve_x11_keycodes(10, 2, &map, &InjectedKey::Text("aé".into())).is_err());

        // Wayland prefers wtype first except under gamescope.
        assert!(prefer_wtype_first(true, false));
        assert!(!prefer_wtype_first(true, true));
        assert!(!prefer_wtype_first(false, false));
    }
}

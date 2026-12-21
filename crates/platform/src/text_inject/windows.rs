//! Windows key injection via Win32 `SendInput` (`KEYEVENTF_UNICODE` + virtual
//! keys for Backspace, Enter, Tab, Escape).

#![cfg_attr(windows, expect(unsafe_code, reason = "Win32 SendInput keyboard FFI"))]

use anyhow::{Context as _, Result, bail};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
    VK_BACK, VK_ESCAPE, VK_RETURN, VK_TAB,
};

use super::InjectedKey;

fn key_event(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn inject_sync(key: &InjectedKey) -> Result<()> {
    let mut events = Vec::new();
    match key {
        InjectedKey::Backspace => {
            events.push(key_event(VK_BACK, 0, 0));
            events.push(key_event(VK_BACK, 0, KEYEVENTF_KEYUP));
        }
        InjectedKey::Enter => {
            events.push(key_event(VK_RETURN, 0, 0));
            events.push(key_event(VK_RETURN, 0, KEYEVENTF_KEYUP));
        }
        InjectedKey::Tab => {
            events.push(key_event(VK_TAB, 0, 0));
            events.push(key_event(VK_TAB, 0, KEYEVENTF_KEYUP));
        }
        InjectedKey::Escape => {
            events.push(key_event(VK_ESCAPE, 0, 0));
            events.push(key_event(VK_ESCAPE, 0, KEYEVENTF_KEYUP));
        }
        InjectedKey::Text(text) => {
            for unit in text.encode_utf16() {
                events.push(key_event(0, unit, KEYEVENTF_UNICODE));
                events.push(key_event(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
        }
    }
    if events.is_empty() {
        return Ok(());
    }
    let count = u32::try_from(events.len()).context("too many input events")?;
    let size = i32::try_from(std::mem::size_of::<INPUT>()).context("INPUT size overflow")?;
    // SAFETY: `events` is a valid contiguous array of `count` `INPUT` structs.
    let sent = unsafe { SendInput(count, events.as_ptr(), size) };
    if sent != count {
        bail!("Windows SendInput blocked or incomplete (sent {sent}/{count})");
    }
    Ok(())
}

pub(super) async fn inject(key: InjectedKey) -> Result<()> {
    irori_core::task::spawn_blocking(move || inject_sync(&key))
        .await
        .context("Windows key injection worker failed")?
}

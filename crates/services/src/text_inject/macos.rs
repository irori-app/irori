//! macOS key injection via CoreGraphics `CGEventKeyboardSetUnicodeString` and
//! `ApplicationServices` `AXIsProcessTrusted` (links only system frameworks).

#![cfg_attr(
    target_os = "macos",
    expect(unsafe_code, reason = "macOS CoreGraphics and Accessibility FFI")
)]

use std::ffi::c_void;

use anyhow::{Context as _, Result, bail};

use super::InjectedKey;

const K_CG_HID_EVENT_TAP: u32 = 0;
const KEYCODE_RETURN: u16 = 36;
const KEYCODE_TAB: u16 = 48;
const KEYCODE_DELETE: u16 = 51;
const KEYCODE_ESCAPE: u16 = 53;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    /// CoreFoundation `Boolean` (`unsigned char`): non-zero when trusted.
    fn AXIsProcessTrusted() -> u8;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateKeyboardEvent(
        source: *const c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> *mut c_void;
    fn CGEventKeyboardSetUnicodeString(
        event: *mut c_void,
        string_length: usize,
        unicode_string: *const u16,
    );
    fn CGEventPost(tap: u32, event: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

fn post_virtual_key(vk: u16) -> Result<()> {
    // SAFETY: CoreGraphics C APIs with null source (default system source);
    // both created events are released via `CFRelease`.
    unsafe {
        let down = CGEventCreateKeyboardEvent(std::ptr::null(), vk, true);
        let up = CGEventCreateKeyboardEvent(std::ptr::null(), vk, false);
        if down.is_null() || up.is_null() {
            if !down.is_null() {
                CFRelease(down);
            }
            if !up.is_null() {
                CFRelease(up);
            }
            bail!("CoreGraphics could not create keyboard event");
        }
        CGEventPost(K_CG_HID_EVENT_TAP, down);
        CGEventPost(K_CG_HID_EVENT_TAP, up);
        CFRelease(down);
        CFRelease(up);
    }
    Ok(())
}

fn post_unicode_text(text: &str) -> Result<()> {
    // Send in small UTF-16 chunks (CGEvent supports up to 20 UniChar per event).
    let units: Vec<u16> = text.encode_utf16().collect();
    for chunk in units.chunks(16) {
        // SAFETY: `chunk` is a valid UTF-16 slice alive during `CGEventKeyboardSetUnicodeString`.
        unsafe {
            let down = CGEventCreateKeyboardEvent(std::ptr::null(), 0, true);
            let up = CGEventCreateKeyboardEvent(std::ptr::null(), 0, false);
            if down.is_null() || up.is_null() {
                if !down.is_null() {
                    CFRelease(down);
                }
                if !up.is_null() {
                    CFRelease(up);
                }
                bail!("CoreGraphics could not create Unicode keyboard event");
            }
            CGEventKeyboardSetUnicodeString(down, chunk.len(), chunk.as_ptr());
            CGEventKeyboardSetUnicodeString(up, chunk.len(), chunk.as_ptr());
            CGEventPost(K_CG_HID_EVENT_TAP, down);
            CGEventPost(K_CG_HID_EVENT_TAP, up);
            CFRelease(down);
            CFRelease(up);
        }
    }
    Ok(())
}

fn inject_sync(key: &InjectedKey) -> Result<()> {
    // SAFETY: `AXIsProcessTrusted` has no preconditions.
    if unsafe { AXIsProcessTrusted() } == 0 {
        bail!(
            "Grant Accessibility permission to Irori in System Settings > Privacy & Security > Accessibility to send text to games"
        );
    }
    match key {
        InjectedKey::Backspace => post_virtual_key(KEYCODE_DELETE),
        InjectedKey::Enter => post_virtual_key(KEYCODE_RETURN),
        InjectedKey::Tab => post_virtual_key(KEYCODE_TAB),
        InjectedKey::Escape => post_virtual_key(KEYCODE_ESCAPE),
        InjectedKey::Text(text) => post_unicode_text(text),
    }
}

pub(super) async fn inject(key: InjectedKey) -> Result<()> {
    irori_core::task::spawn_blocking(move || inject_sync(&key))
        .await
        .context("macOS key injection worker failed")?
}

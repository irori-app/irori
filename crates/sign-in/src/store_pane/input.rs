//! Feed genuine GTK widget events to WebKit, including cross-origin frames.
//! Never interpolate input into a script or include it in diagnostics.

use gtk::{gdk, glib::translate::ToGlibPtr as _, prelude::*};
use serde_json::Value;

pub(super) fn dispatch(view: &webkit2gtk::WebView, msg: &Value) {
    use gdk::EventType as T;
    let kind = match msg["op"].as_str() {
        Some("down") => T::ButtonPress,
        Some("up") => T::ButtonRelease,
        Some("move") => T::MotionNotify,
        Some("scroll") => T::Scroll,
        Some("key") => T::KeyPress,
        Some("release") => T::KeyRelease,
        _ => return,
    };
    let (Some(window), Some(seat)) = (view.window(), view.display().default_seat()) else {
        return;
    };
    let mut event = gdk::Event::new(kind);
    let time = (gtk::glib::monotonic_time() / 1000) as u32;
    let x = msg["x"].as_f64().unwrap_or_default();
    let y = msg["y"].as_f64().unwrap_or_default();
    let state = msg["state"].as_u64().unwrap_or_default() as u32;
    let device = if matches!(kind, T::KeyPress | T::KeyRelease) {
        seat.keyboard()
    } else {
        seat.pointer()
    };
    event.set_device(device.as_ref());
    // Each event takes ownership of one GdkWindow reference.
    if let Some(e) = event.downcast_mut::<gdk::EventButton>() {
        let b = e.as_mut();
        b.window = window.to_glib_full();
        b.time = time;
        b.x = x;
        b.y = y;
        b.button = 1;
        b.state = state;
    } else if let Some(e) = event.downcast_mut::<gdk::EventMotion>() {
        let m = e.as_mut();
        m.window = window.to_glib_full();
        m.time = time;
        m.x = x;
        m.y = y;
        m.state = state;
    } else if let Some(e) = event.downcast_mut::<gdk::EventScroll>() {
        let s = e.as_mut();
        s.window = window.to_glib_full();
        s.time = time;
        s.x = x;
        s.y = y;
        s.state = state;
        s.direction = gdk::ffi::GDK_SCROLL_SMOOTH;
        s.delta_x = msg["dx"].as_f64().unwrap_or_default();
        s.delta_y = msg["dy"].as_f64().unwrap_or_default();
    } else if let Some(e) = event.downcast_mut::<gdk::EventKey>() {
        let Some(key) = msg["key"].as_str().and_then(keyval) else {
            return;
        };
        let k = e.as_mut();
        k.window = window.to_glib_full();
        k.time = time;
        k.state = state;
        k.keyval = *key;
    }
    view.event(&event);
}

fn keyval(key: &str) -> Option<gdk::keys::Key> {
    use gdk::keys::{Key, constants as k};
    Some(match key {
        "enter" | "\r" | "\n" => k::Return,
        "tab" | "\t" => k::Tab,
        "space" => k::space,
        "escape" => k::Escape,
        "backspace" => k::BackSpace,
        "delete" => k::Delete,
        "left" => k::Left,
        "right" => k::Right,
        "up" => k::Up,
        "down" => k::Down,
        "home" => k::Home,
        "end" => k::End,
        "pageup" => k::Page_Up,
        "pagedown" => k::Page_Down,
        _ if key.chars().count() == 1 => Key::from_unicode(key.chars().next()?),
        _ => return None,
    })
}

/// WebKit uses named theme cursors. Both GTK3 backends report these as
/// CursorIsPixmap, so compare against the display's cached named cursors.
/// Custom page images are never forwarded to the launcher as cursors.
pub(super) fn cursor_name(window: &gdk::Window) -> &'static str {
    let Some(cursor) = window.cursor() else {
        return "default";
    };
    let display = window.display();
    for name in [
        "default",
        "pointer",
        "text",
        "grab",
        "grabbing",
        "crosshair",
        "not-allowed",
        "no-drop",
        "vertical-text",
        "copy",
        "alias",
        "context-menu",
        "ew-resize",
        "e-resize",
        "w-resize",
        "ns-resize",
        "n-resize",
        "s-resize",
        "nwse-resize",
        "se-resize",
        "nw-resize",
        "nesw-resize",
        "ne-resize",
        "sw-resize",
        "col-resize",
        "row-resize",
    ] {
        if gdk::Cursor::from_name(&display, name).as_ref() == Some(&cursor) {
            return name;
        }
    }
    "default"
}

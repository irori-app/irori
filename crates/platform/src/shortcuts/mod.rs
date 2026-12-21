//! Global keyboard shortcuts via Linux XDG Desktop Portal (`GlobalShortcuts`) and X11 `XGrabKey`.

pub mod portal;
#[cfg(target_os = "linux")]
pub mod x11;

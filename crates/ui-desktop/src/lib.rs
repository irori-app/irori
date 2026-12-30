//! OS desktop theming, system accent colour, wallpaper palette sampling,
//! text-scaling and translucent window chrome ("glass") integration.
//!
//! Isolates platform-specific desktop bridges (Linux COSMIC, KDE, Omarchy,
//! XDG Settings Portal, Wayland/X11 blur, Windows WinRT/Mica, macOS AppKit)
//! below `irori-ui` so `irori-ui` stays focused on reactive models and UI
//! primitives with `#![forbid(unsafe_code)]`.

pub mod cosmic;
pub mod desktop_accent;
pub mod desktop_theme;
pub mod glass;
pub mod kde;
pub mod omarchy;
pub mod text_scale;
pub mod wallpaper;

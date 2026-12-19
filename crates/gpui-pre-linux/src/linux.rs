mod dispatcher;
mod display_connection;
mod headless;
mod keyboard;
mod platform;
mod system_notifications;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod text_system;
#[cfg(feature = "wayland")]
mod wayland;
#[cfg(feature = "x11")]
mod x11;

#[cfg(any(feature = "wayland", feature = "x11"))]
mod xdg_desktop_portal;

pub use dispatcher::*;
pub(crate) use display_connection::{Backend, DisplayConnection, select_backend};
pub(crate) use headless::*;
pub(crate) use keyboard::*;
pub(crate) use platform::*;
#[cfg(any(feature = "wayland", feature = "x11"))]
pub(crate) use text_system::*;
#[cfg(feature = "wayland")]
pub(crate) use wayland::*;
#[cfg(feature = "x11")]
pub(crate) use x11::*;

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gpui::WindowingModes;

thread_local! {
    static ACTIVE_PLATFORM: RefCell<Weak<LinuxPlatform>> = const { RefCell::new(Weak::new()) };
}

/// Replaces the pending Wayland `xdg-activation` startup token used when
/// opening or activating a window on the current UI thread, returning any
/// previous token so callers can restore it afterwards. Returns `None` on X11
/// or headless sessions.
pub fn replace_activation_token(token: Option<String>) -> Option<String> {
    ACTIVE_PLATFORM
        .with(|slot| slot.borrow().upgrade())
        .and_then(|platform| platform.replace_activation_token(token))
}

/// Attempts to initialize `gpu_context` with a Vulkan-only `wgpu::Instance` so
/// Linux Wayland/X11 windows do not eagerly initialize Mesa's OpenGL/EGL
/// backend (which spawns ~9 GL threads and maps `libLLVM.so`). Falls back to
/// `WgpuRenderer::new`'s default `VULKAN | GL` path on error.
#[cfg(any(feature = "wayland", feature = "x11"))]
pub(crate) fn try_init_vulkan_gpu_context<W>(
    gpu_context: &gpui_wgpu::GpuContext,
    window: &W,
    compositor_gpu: Option<gpui_wgpu::CompositorGpuHint>,
) where
    W: raw_window_handle::HasWindowHandle
        + raw_window_handle::HasDisplayHandle
        + std::fmt::Debug
        + Send
        + Sync
        + Clone
        + 'static,
{
    if gpu_context.borrow().is_some() {
        return;
    }
    let Ok(window_handle) = window.window_handle() else {
        return;
    };
    let instance = gpui_wgpu::wgpu::Instance::new(gpui_wgpu::wgpu::InstanceDescriptor {
        backends: gpui_wgpu::wgpu::Backends::VULKAN,
        flags: gpui_wgpu::wgpu::InstanceFlags::default(),
        backend_options: gpui_wgpu::wgpu::BackendOptions::default(),
        memory_budget_thresholds: gpui_wgpu::wgpu::MemoryBudgetThresholds::default(),
        display: Some(Box::new(window.clone())),
    });
    let target = gpui_wgpu::wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: None,
        raw_window_handle: window_handle.as_raw(),
    };
    // SAFETY: `window` holds live Wayland/X11 handles for the duration of this
    // temporary probe surface, which is dropped before this function returns.
    let Ok(surface) = (unsafe { instance.create_surface_unsafe(target) }) else {
        return;
    };
    match gpui_wgpu::WgpuContext::new(instance, &surface, compositor_gpu) {
        Ok(context) => {
            *gpu_context.borrow_mut() = Some(context);
        }
        Err(err) => {
            log::info!(
                "Vulkan-only wgpu initialization unavailable ({err:#}); falling back to Vulkan | GL"
            );
        }
    }
}

/// Returns the default platform implementation for the current OS.
///
/// A windowed platform connects to the display server the process environment names, or starts
/// headless when it names none, and can switch between those modes later. A headless platform
/// stays headless.
pub fn current_platform(headless: bool) -> Rc<dyn gpui::Platform> {
    if headless || std::env::var_os("ZED_HEADLESS").is_some() {
        linux_platform(WindowingModes::HEADLESS)
    } else {
        linux_platform(WindowingModes::all())
    }
}

/// Returns a platform that may switch among `allowed_modes`.
///
/// It starts windowed in the process's own environment, or headless if that names no allowed
/// display server. Set another initial mode with [`gpui::Application::with_windowing`].
pub fn linux_platform(allowed_modes: WindowingModes) -> Rc<dyn gpui::Platform> {
    let platform = Rc::new(LinuxPlatform::new(allowed_modes));
    ACTIVE_PLATFORM.with(|slot| *slot.borrow_mut() = Rc::downgrade(&platform));
    platform
}

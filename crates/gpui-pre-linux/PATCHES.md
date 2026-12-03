# gpui-pre-linux, patched

GPUI's Linux backend, copied unchanged from crates.io's `gpui-pre-linux` 0.3.9
(Apache-2.0, `LICENSE-APACHE`) and used through `[patch.crates-io]` in the root
`Cargo.toml`. The commit that added it holds the crate as published, so `git log`
on this folder shows only Irori's changes. It stays out of the workspace, so Irori's
fmt and clippy settings don't apply to it.

When `gpui-pre` moves to a new version, copy that version's crate here and apply the
patches below again, or drop this folder once upstream has the fix.

## Patches

### Release the shared Vulkan/wgpu `GpuContext` when all windows close

`WaylandClientState` and `X11ClientState` hold a shared `gpu_context: GpuContext`
(`Rc<RefCell<Option<WgpuContext>>>`) that `open_window` lazily initializes when
needed. When Irori closes its last window to the system tray (`closeToTray`),
`WaylandWindow::drop` and `X11Window::drop` destroy the window's renderer and
call `drop_window`, but upstream `drop_window` never cleared `gpu_context` when
`state.windows.is_empty()`. Keeping the Vulkan device alive while hidden in the
tray prevents discrete GPUs (such as NVIDIA Optimus) from powering down and
causes background driver wakeups.

Now:

- `WaylandClientStatePtr::drop_window` (`src/linux/wayland/client.rs`) and
  `X11ClientStatePtr::drop_window` (`src/linux/x11/client.rs`) clone the `Rc`
  handle when `state.windows.is_empty()`, drop the `RefMut` borrow on `state`
  (and `closed_window` on Wayland), and clear `*gpu_context.borrow_mut() = None`.
- Reopening a window from the tray recreates the `WgpuContext` on demand in
  `open_window`.

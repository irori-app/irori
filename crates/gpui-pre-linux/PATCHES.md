# gpui-pre-linux, patched

reviewed: 2026-12-23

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

### Vulkan-first `wgpu::Instance` initialization (`src/linux.rs`, `wayland/window.rs`, `x11/window.rs`)

Upstream `WgpuContext::instance` initialized `Backends::VULKAN | Backends::GL`
upfront, causing Mesa to load EGL/libGL, spawn ~9 GL worker threads, open an
extra DRM client, and permanently map `libLLVM.so` (~30 MiB) even when Vulkan
is selected.

Now:

- When `gpu_context` is empty, `try_init_vulkan_gpu_context` attempts to create
  a `Backends::VULKAN`-only `wgpu::Instance` (carrying the display handle) and
  `WgpuContext::new` against a temporary probe surface.
- If Vulkan initialization fails (e.g. systems without Vulkan), it falls back
  to upstream `WgpuRenderer::new` (`VULKAN | GL`).

### Wayland/X11 protocol leaks, `Suspended` handling, deferred cursor SHM, and minimize VRAM release

- `wayland/window.rs`: store the `WpFractionalScaleV1` proxy returned by
  `get_fractional_scale` and `.destroy()` it in `WaylandWindow::drop` before
  destroying `wl_surface`.
- `wayland/window.rs`: when entering `xdg_toplevel::State::Suspended` (hidden
  after initial configure), do not request a redraw or leave a frame callback
  armed; commit `ack_configure`, call `renderer.unconfigure_surface()` to
  release swapchain and intermediate/MSAA VRAM, and restore via
  `renderer.replace_surface(...)` on un-suspend (guarding `draw` while
  unconfigured). `reconfigure_surface` passes `preferred_present_mode: None`
  (matching `x11/window.rs`) so `WgpuRenderer::replace_surface` preserves the
  capability-validated present mode from `WgpuRenderer::new()` instead of
  forcing `PresentMode::Mailbox` unconditionally (which triggers `SIGABRT` in
  `wgpu` on GL fallback or FIFO-only Wayland surfaces).
- `x11/window.rs`: on `WindowVisibility::Hidden` (`UnmapNotify` /
  `FULLY_OBSCURED`), call `renderer.unconfigure_surface()` and restore via
  `renderer.replace_surface(...)` when visible again.
- The X11 test `unconfigure_clears_atlas_after_renderer_release` uses an
  unmapped window to check that cleanup drops atlas pages and tile keys
  after the renderer releases its core. Run it under Xvfb with `test-support`.
- Both backends skip surface replacement when the renderer has lost its device.
  The next draw runs the existing recovery path, even if the shared context
  is temporarily empty after a failed recovery attempt. X11 forces this
  redraw even when no Expose event follows a visibility change.
- Wayland checks for device loss again after drawing. A successful draw
  can still leave the surface without a committed frame. Treating that
  draw as a failed presentation lets the existing retry path wake recovery.
- `wayland/client.rs`: always call `token.destroy()` in
  `xdg_activation_token_v1::Event::Done` even when `get_window` returns `None`.
- `wayland/cursor.rs` & `wayland/clipboard.rs` & `wayland/client.rs`: defer
  `CursorTheme::load` when `wp_cursor_shape_manager_v1` is present (including
  across portal `CursorTheme`/`CursorSize` updates), and clear `loaded_theme`
  plus `cached_read`/`cached_primary_read` in `drop_window` when
  `windows.is_empty()`.
- `x11/window.rs`: destroy the XSync counter (`sync::destroy_counter`) and free
  custom 32-bit colormaps (`xcb.free_colormap`) on both `X11Window::drop` and
  `X11WindowState::new` error paths.
- `x11/client.rs`: lazily initialize `Clipboard::new(display)` on the first
  clipboard/primary read or write instead of unconditionally during
  `X11Connection::new`, avoiding two extra X11 connections, atom interning
  round-trips, a permanent `Clipboard` OS thread, and a shutdown
  `Clipboard handover` thread in sessions that never touch the clipboard.

### Pass `set_app_identity` identifier as notification icon and `desktop-entry` hint (`src/linux/platform.rs`, `src/linux/system_notifications.rs`)

Upstream `LinuxPlatform::set_app_identity` stored only `name` and dropped
`identifier`, so `SystemNotificationState::show` sent notifications with an
empty `app_icon` and no `desktop-entry` hint. Desktop notification servers
therefore showed no application icon and could not associate notifications with
the application's `.desktop` entry.

Now:

- `LinuxCommon` (`src/linux/platform.rs`) stores `app_identifier` alongside
  `app_name` in `set_app_identity` and passes both to
  `SystemNotificationState::show`.
- `SystemNotificationState::show` (`src/linux/system_notifications.rs`) sets
  both `builder.icon(desktop_id)` and
  `builder.hint(notify_rust::Hint::DesktopEntry(desktop_id.to_owned()))` when
  a non-empty identifier is configured (stripping a trailing `.desktop` suffix
  if present).

### Report fractional-scaled Wayland display bounds via `zxdg_output_manager_v1` (`src/linux/wayland/client.rs`)

Upstream `WaylandConnection::displays()` divides `wl_output` physical mode
dimensions by the integer `wl_output.scale` factor. Under fractional scaling
(such as 110% or 125% on KDE Plasma, GNOME, or wlroots), compositors report
`scale = 2`, which halves the logical display bounds reported to callers (for
example reporting a 3128x1310 ultrawide as 1720x720) and causes initial window
placement to shrink windows aggressively.

Now:

- `Globals` binds `zxdg_output_manager_v1` (versions `1..=3`), creates a
  `zxdg_output_v1` per `wl_output` before the initial startup roundtrip (and on
  hotplug `Global`), and destroys it on `GlobalRemove`.
- `Output::display_bounds()` returns the `xdg-output` logical position and size
  when reported, falling back to `wl_output` physical mode divided by integer
  scale on compositors without `zxdg_output_manager_v1`.

### Cap background worker pool and avoid spinning up `smol`'s global thread pool (`src/linux/dispatcher.rs`, `src/linux/platform.rs`)

Upstream `LinuxDispatcher::new` spawned `available_parallelism().max(2)` worker
threads (20+ on desktop CPUs), inflating per-thread allocator heaps and
concurrent image-decode peaks. `LinuxCommon::start_power_listener` also used
`smol::spawn`, lazily spawning a separate `smol-1` global executor thread solely
for one `login1` D-Bus signal listener.

Now:

- `LinuxDispatcher::new` (`src/linux/dispatcher.rs`) clamps the background
  worker pool to `available_parallelism().clamp(2, 4)`.
- `LinuxCommon::start_power_listener` (`src/linux/platform.rs`) spawns
  `listen_for_system_power_events` on `self.background_executor` (matching
  `XDPEventSource`), eliminating the extra `smol-1` thread, and skips opening
  `zbus::Connection::system()` unless `GPUI_ENABLE_SYSTEM_POWER_LISTENER` is
  set (since `gpui-pre` calls `on_system_sleep`/`on_system_wake`
  unconditionally even when no observers are registered, avoiding an unused
  permanent system-bus `zbus::Connection` thread).

### Demand-driven X11 frame scheduling via `schedule_frame` (`src/linux/x11/client.rs`, `src/linux/x11/window.rs`)

Upstream `X11Client::start_refresh_loop` inserted a permanent `calloop::timer::Timer`
ticking at the display refresh rate (or 60 Hz fallback on XWayland) for every visible
X11 window, waking the main thread continuously even when the window was completely
idle (~0.133% CPU at 60 Hz, higher on 144/240 Hz displays), while `X11Window` left
`PlatformWindow::schedule_frame` as a no-op.

Now:

- `X11Window` implements `PlatformWindow::schedule_frame()` (matching `WaylandWindow`)
  and schedules a frame on resize, surface restore, and GPU recovery (`device_lost` /
  `needs_redraw`).
- `X11ClientState` tracks `RefreshState::{Idle, Scheduled, Ticking}`: idle windows hold
  no armed calloop timer (`TimeoutAction::Drop`), first demand after idle schedules
  immediately, bursts/animations pace to the monitor refresh rate while reusing the
  active timer source (`TimeoutAction::ToInstant`), and hidden windows defer pending
  frames until mapped/visible again.
- `X11Client` releases its `RefCell` borrow before dispatching XDP `WindowAppearance`
  and `ButtonLayout` callbacks (`set_appearance` / `set_button_layout`) so GPUI
  callbacks can call `schedule_frame()` re-entrantly without panicking.

### Notification images, category and urgency hints, and tag replacement (`src/linux/system_notifications.rs`)

Upstream sent no `image-path`, `category` or `urgency` hints, and ignored
`SystemNotification::tag` for replacement: XDG servers replace a notification
so every post with the same tag stacked up.

Now:

- `LinuxPlatform` implements `show_styled_system_notification`; the plain
  `show_system_notification` posts with the default style.
- `build_notification` sends `image-path` from `SystemNotificationStyle::image`
  (beside the app icon and `desktop-entry` hint, which stay), `category`, and
  `urgency` (`Low` for `low_priority`, otherwise `Normal`; never `Critical`),
  and sends `SystemNotificationStyle::timeout` as `expire_timeout` (`0`,
  never expire, for `Duration::ZERO`).
- `LiveTags` keeps the handle of each tag's notification; posting the tag
  again or dismissing it closes the older notification (`CloseNotification`)
  before showing the new one. Passing the old id as `replaces_id` instead
  would, on KDE Plasma, silently update a notification whose popup had already
  timed out into its history. Each post bumps the tag's generation, so an
  older or superseded post closes itself if it arrives late and never answers a
  click or clears a newer entry.
- Showing, closing, and waiting with `show_async`, `close_async`, and
  `wait_for_action_async` run on GPUI's `BackgroundExecutor` over `zbus`
  (`async-io`), holding zero OS threads while notifications sit in history.
  Capability probing (`notify_rust::get_capabilities`) and portal icon reads
  run on short-lived one-shot threads (`spawn_oneshot_io`) instead of
  `smol::unblock`, avoiding `blocking` 1.7.0's persistent 500 ms idle-wakeup
  thread pool.
- Bodies are plain text. When the server reads markup (`body-markup` in
  `GetCapabilities`, asked once off the UI thread and cached on success),
  `&`, `<` and `>` are escaped (borrowing without allocation when absent) so a
  game called "Ratchet & Clank" or an error naming `<path>` shows as written.
- Inside sandboxed/Flatpak sessions (`FLATPAK_ID` set or `/.flatpak-info`
  present), notifications route through `org.freedesktop.portal.Notification`
  via `ashpd::desktop::notification::NotificationProxy` instead of talking to
  `org.freedesktop.Notifications` directly, so Flatpak manifests need no
  `--talk-name=org.freedesktop.Notifications`. Cover images are sent as
  `Icon::Bytes` (capped at 2 MiB), portal v2 fields (`category`, `display-hint`)
  are gated on `proxy.version() >= 2`, and a single `ActionInvoked` listener
  task dispatches body and button clicks back to GPUI.

### Implement `prompt_for_paths_in_dir` with XDG portal `current_folder` (`src/linux/platform.rs`)

- `LinuxPlatform::prompt_for_paths_in_dir` checks `starting_directory.is_dir()`
  on the background executor and passes `.current_folder(&dir)` to `ashpd`'s
  `OpenFileRequest` alongside `.identifier(window_identifier)` for proper modal
  parenting, falling back without `current_folder` if the portal rejects the path.

### Drop unused `oo7` Secret Service dependency (`Cargo.toml`, `src/linux/platform.rs`)

Irori stores all credentials through `irori-secrets` and never calls GPUI's
`Platform::{read,write,delete}_credentials` APIs. Keeping `oo7` linked ~240 to
280 KiB of unused Secret Service D-Bus proxy and crypto code into the Linux
binary.

Now:

- Removed `oo7` from `Cargo.toml` and dropped the unused `KEYRING_LABEL`
  constant.
- `LinuxPlatform::{read,write,delete}_credentials` return
  `Task::ready(Err(anyhow!("credentials unsupported")))`.

### Wayland `wp_presentation` frame pacing (`src/linux/wayland/client.rs`, `src/linux/wayland/window.rs`)

Backport of upstream Zed PR #65013 (`https://github.com/zed-industries/zed/pull/65013`,
Apache-2.0). Compositors that apply a commit only after the buffer finishes
rendering (KWin, Mutter, and Smithay-based compositors such as COSMIC) hold
the `wl_surface.frame` callback until that repaint completes, so a missed
repaint delays the next tick by a full refresh and halves the frame rate.

Now:

- `Globals` binds `wp_presentation` (`1..=2`) and dispatches
  `wp_presentation_feedback::Event::Presented` to record the compositor's
  reported `refresh_interval`.
- `WaylandWindowStatePtr::complete_frame` arms a one-shot calloop refresh timer
  at `tick_started_at + 1.25 * refresh_interval` (`FrameLoop::AwaitingCallbackUntil`)
  when `refresh_interval` is known, while `FrameCallback::PendingBehindNewerFrame`
  parks hidden/occluded windows in `AwaitingCallback` so they never spin.
- Existing `Suspended` VRAM-release handling resets `frame_callback` to
  `FrameCallback::None` and parks `FrameLoop::Parked`, cancelling any pending
  refresh timer. Drop this patch once upstream `gpui-pre-linux` includes PR #65013.

### Replaceable Wayland `xdg-activation` token (`src/gpui_linux.rs`, `src/linux.rs`, `src/linux/{platform,display_connection}.rs`, `src/linux/wayland/{client,window}.rs`)

Upstream reads `XDG_ACTIVATION_TOKEN` only once at process start. When a second
Irori process forwards a deep link, tray raise, or `--quick-launch` request to
the running instance over loopback IPC on Wayland (notably GNOME/Mutter), the
running instance has no activation token for the new or existing window, so the
compositor leaves it unfocused behind the active application.

Now:

- `linux_platform` records a thread-local `Weak<LinuxPlatform>` and exports
  `replace_activation_token(token: Option<String>) -> Option<String>` from the
  crate root, swapping `WaylandClientState::startup_activation_token` (returning
  `None` on X11 or headless sessions).
- Opening a new Wayland window consumes the token as before, and
  `WaylandWindow::activate` also consumes it first before falling back to a
  self-issued attention token, so raising an already-open window uses the
  caller's token too.

### Release temporary storage behind a running game

X11 and Wayland implement `trim_background_surface` only for an inactive,
mapped window with a configured renderer. Mark it unconfigured so the
normal draw path restores it on demand. A later hide must still clear
the atlas even if the presentation surface has already been dropped.

### Share a fullscreen activation frame with a matching Wayland configure

GPUI invalidates the window on focus. Dispatching a keyboard modifier event
can already build the scene to refresh key bindings. When the compositor
confirms unchanged fullscreen geometry before presentation, schedule the
frame without forcing a second build. Keep the configure acknowledgement,
geometry update, surface restoration and normal input dispatch intact.

The first configure or draw consumes the opportunity. Resizes, changes to
window controls, transitions out of suspended state, pending redraws and
presentation retries retain their existing behavior.

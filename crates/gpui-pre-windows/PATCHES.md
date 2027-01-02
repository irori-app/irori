# gpui-pre-windows, patched

reviewed: 2026-12-23

GPUI's Windows backend, copied unchanged from crates.io's `gpui-pre-windows` 0.3.9
(a snapshot of Zed's `gpui_windows` at `93d745668805029476e6d7fbb19652116fed51de`,
Apache-2.0, `LICENSE-APACHE`) and used through `[patch.crates-io]` in the root
`Cargo.toml`. The commit that added it holds the crate as published, so `git log`
on this folder shows only Irori's changes. It stays out of the workspace, so Irori's
fmt and clippy settings don't apply to it.

When gpui-pre moves to a new version, copy that version's crate here and apply the
patches below again, or drop this folder once upstream has the fix.

## Patches

### Keep magnified colour images inside their atlas tiles (`src/shaders.hlsl`)

The atlas packs images edge to edge. At magnification, linear filtering can
read a neighbouring image even when the sample position is inside the tile.
The vertex shader passes the first and last texel centres as flat bounds.
The fragment shader clamps the interpolated coordinates to those bounds,
preserving the interior scale and alpha without padding the atlas.

### Free a window the system destroyed, and drop it without errors

When the user closes a window (its close button, Alt+F4, the taskbar), Windows
destroys it before GPUI drops `WindowsWindow`. `Drop` then hid the window and queued
`RevokeDragDrop` and `DestroyWindow` on a handle that no longer exists:

- each call failed and logged `0x80040102` (`DRAGDROP_E_INVALIDHWND`) or
  `0x80070578` (`ERROR_INVALID_WINDOW_HANDLE`);
- OLE kept the drop target, whose handler holds an `Rc` to the window's inner state,
  so the renderer, swap chain and the rest of the window were never freed. Irori
  closes its window to the tray and opens a new one, so every close leaked one.

Now:

- `WM_DESTROY` revokes drag and drop while the handle is still valid and marks the
  window destroyed (`WindowsWindowInner::release_destroyed_handle`).
- `Drop` neither hides nor destroys a destroyed window. A flag, not `IsWindow`,
  because Windows may already have given the handle to another window.
- A window the app closes itself is hidden and destroyed as before; its
  `DestroyWindow` sends `WM_DESTROY`, which revokes, so each call still happens once.

### Preserve maximized state when closed while minimized (`WPF_RESTORETOMAXIMIZED`)

When a maximized window is minimized on Windows, `GetWindowPlacement` reports
`showCmd == SW_SHOWMINIMIZED` with `WPF_RESTORETOMAXIMIZED` set in `flags`.
`calculate_window_bounds` previously checked only `SW_SHOWMAXIMIZED`, so closing
a minimized-from-maximized window lost its maximized state on next launch.
`placement_is_maximized` now checks both `SW_SHOWMAXIMIZED` and
`SW_SHOWMINIMIZED` + `WPF_RESTORETOMAXIMIZED`.

### Avoid double-scaling on initial secondary-monitor placement and sync `display` on `WM_DPICHANGED`

When `SetWindowPlacement` moves a newly created window onto a secondary monitor
with a different DPI than the primary monitor, Windows emits `WM_DPICHANGED`
synchronously with a suggested `RECT` that double-scales the already-placed
bounds. `handle_dpi_changed_msg` also left `state.display` stale when moving
between monitors of different DPI.

Now:

- `set_window_placement` sets `in_initial_placement` around `SetWindowPlacement`,
  and `handle_dpi_changed_msg` updates scale factor, border offset, direct
  manipulation, and `display` without applying the redundant `SetWindowPos`
  `RECT` during initial placement.
- `handle_dpi_changed_msg` refreshes `state.display` from `MonitorFromWindow`.

### Dispatch `WM_GPUI_CLOSE_ONE_WINDOW` synchronously on `WM_DESTROY`

`handle_destroy_msg` now calls `SendMessageW` instead of asynchronous
`PostMessageW` to notify the platform window on the same UI thread, avoiding a
transient stale window entry while closing to the tray.

### Auto-detach DirectX GPU and stop `VSyncProvider` when the last window closes

Closing all windows to the tray kept `DirectXDevices` alive (~328 MiB of GPU
committed / write-combined memory) and left the `VSyncProvider` thread running
continuously.

Now:

- When `WM_GPUI_CLOSE_ONE_WINDOW` removes the last tracked window,
  `WindowsPlatformInner::detach_gpu` signals `VSyncProvider` to stop, releases
  `DirectWriteTextSystem`'s GPU state, calls `ClearState()` and `Flush()` on
  the D3D11 immediate context, and drops `DirectXDevices`.
- `DirectXRenderer::drop` releases `direct_composition` and `resources`, unbinds
  render targets (`OMSetRenderTargets(None, None)`), and calls `Flush()` so
  swap chains and textures free immediately without clearing shared rasterizer
  state for other open windows.
- `WindowsPlatform` tracks `explicit_headless` separately from an auto-detached
  GPU so `open_window()` transparently calls `attach_gpu()` for every window
  entry point while still rejecting windows in true headless mode.

### Release path intermediate and MSAA textures on `SIZE_MINIMIZED`

`DirectXResources` previously allocated full-resolution non-MSAA and 4x MSAA
path intermediate textures (~40 to 160 MiB) eagerly and kept them alive while
minimized.

Now:

- `DirectXResources` allocates `PathIntermediateResources` lazily on the first
  path draw (`ensure_path_intermediate`) and clears it on `resize`.
- `WM_SIZE` with `SIZE_MINIMIZED` calls
  `DirectXRenderer::release_intermediate_textures`, which drops the textures,
  unbinds shader resource slot 0, and flushes the D3D11 immediate context.

### Re-evaluate caption buttons on mouse down/up when `WM_NCHITTEST` was stale

GPUI's `on_hit_test_window_control` reads the cached `mouse_hit_test` from the
previous mouse event instead of the coordinates in `WM_NCHITTEST`'s `lparam`.
When a user clicks a custom title-bar minimize/maximize/close button rapidly
from outside the window, from an inactive window, or directly from the client
or drag area, the preceding `WM_NCHITTEST` can still return `HTCLIENT` or
`HTCAPTION`, causing Windows to send `WM_LBUTTONDOWN` or
`WM_NCLBUTTONDOWN(HTCAPTION)` and dropping the first click.

Now:

- After GPUI dispatches `MouseDown` or `MouseUp` (which updates
  `mouse_hit_test` to the exact click/release position), `handle_mouse_down_msg`,
  `handle_mouse_up_msg`, `handle_nc_mouse_down_msg`, and `handle_nc_mouse_up_msg`
  re-check `hit_test_window_control` for left-button clicks that GPUI did not
  consume, promoting stale `HTCLIENT`/`HTCAPTION` hits to
  `HTMINBUTTON`/`HTMAXBUTTON`/`HTCLOSE` without overriding resize edges
  (`HTTOP`, `HTTOPRIGHT`, etc.) and cancelling on release if the cursor moved
  off the pressed button.

### Toast inline image and optional sound (`src/system_notifications.rs`)

Upstream toasts held text and actions only and were always silent.

Now `WindowsPlatform` implements `show_styled_system_notification` (the plain
`show_system_notification` posts with the default style), and `toast_document`
adds an inline `<image>` (a `file:///` URI with any verbatim `\\?\` prefix
stripped and `%`, spaces, `#`, and `?` escaped in a single pass)
from `SystemNotificationStyle::image`, under the text rather
than as `appLogoOverride`, so the app's logo stays; and it omits the
`<audio silent="true"/>` element when `SystemNotificationStyle::sound` is set.
A `SystemNotificationStyle::timeout` past 7 seconds, or zero (until closed,
which ordinary toasts can't do), sets `duration="long"` (about 25 seconds
instead of 7).

### Implement `prompt_for_paths_in_dir` with `IFileOpenDialog::SetFolder` (`src/platform.rs`)

- `WindowsPlatform::prompt_for_paths_in_dir` passes `starting_directory` to
  `file_open_dialog`, which resolves an `IShellItem` via `shell_item_for_dir`
  and calls `SetFolder` before `Show`, falling back silently if the folder is
  missing or cannot be parsed.

### Isolate oversized (`> 1024 px`) atlas tiles (`src/directx_atlas.rs`)

Upstream `DirectXAtlasTextures::allocate` padded oversized tiles (`> 1024 px`)
to at least `1024 px` on both axes and packed subsequent small icons or covers
into those oversized pages, pinning multi-MiB D3D11 textures after a large hero
or screenshot was evicted.

Now:

- Tiles larger than `DEFAULT_ATLAS_SIZE` (`1024x1024`) allocate a dedicated
  `oversized` texture sized tightly to `min_size.min(&MAX_ATLAS_SIZE)` and are
  skipped when packing standard-sized tiles, matching `gpui-pre-wgpu`.

### Handle touchscreen `WM_POINTER*` scrolling and on-screen touch keyboard (`src/touch.rs`, `src/touch_keyboard.rs`, `src/events.rs`, `src/window.rs`)

Upstream `gpui-pre-windows` did not handle `WM_POINTER*` touchscreen messages
(letting `DefWindowProcW` promote `PT_TOUCH` into synthetic mouse events with no
touch scrolling or inertia) and left `PlatformWindow::show_soft_keyboard`,
`hide_soft_keyboard`, and `text_input_state_changed` as no-ops.

Now:

- `src/touch.rs` filters `WM_POINTERDOWN`, `WM_POINTERUPDATE`, `WM_POINTERUP`,
  `WM_POINTERCAPTURECHANGED`, `WM_POINTERENTER`, and `WM_POINTERLEAVE` strictly
  to `PT_TOUCH`, leaving physical mice (`PT_MOUSE`) and DirectManipulation
  precision touchpads (`PT_TOUCHPAD`) untouched, while non-client `WM_NCPOINTER*`
  messages continue through `DefWindowProcW` for titlebar drag/resize and
  caption buttons.
- Client-area `PT_TOUCH` contacts query `GetPointerTouchInfo` (falling back to
  `GetPointerInfo` and `lparam`), convert screen coordinates to logical client
  pixels, normalize optional contact pressure into `0.0..=1.0`, assign
  non-reused monotonic `TouchId`s, and dispatch `PlatformInput::Touch(TouchEvent)`
  into `gpui-pre`'s `TouchGestureRecognizer` while returning `Some(0)` to
  suppress synthetic mouse promotion.
- `src/touch_keyboard.rs` enables `Win32_System_WinRT` in `Cargo.toml` and
  implements `PlatformWindow::show_soft_keyboard`, `hide_soft_keyboard`, and
  `text_input_state_changed` via `IInputPaneInterop::GetForWindow` +
  `InputPane::TryShow`/`TryHide`, falling back to COM `ITipInvocation::Toggle`
  (`CLSID_UIHostNoLaunch`) only when safe against observed visibility.
- Opening the touch keyboard is gated strictly on single-finger touch taps
  over active editable inputs (`query_accepts_text_input()` after GPUI's
  synchronous post-tap draw) and dismissed on `TextInputStateChange::FocusLost`
  only when opened by touch, so physical mouse and keyboard focus never summon
  the on-screen keyboard.

### Trim unused Windows `image` crate formats (`Cargo.toml`)

`src/clipboard.rs` only converts `Png`, `Jpeg`, `WebP`, `Gif`, `Bmp`, and
`Tiff`, and `src/window.rs` / `src/directx_renderer.rs` use only
`image::RgbaImage`. Removed unused `dds`, `exr`, `ff`, `hdr`, `pnm`, `qoi`,
`rayon`, and `tga` features from the Windows `image` dependency.

# gpui-pre-wgpu, patched

reviewed: 2026-12-31

GPUI's cross-platform `wgpu` renderer, copied unchanged from crates.io's `gpui-pre-wgpu` 0.3.9
(a snapshot of Zed's `gpui_wgpu` at `93d745668805029476e6d7fbb19652116fed51de`,
Apache-2.0, `LICENSE-APACHE`) and used through `[patch.crates-io]` in the root
`Cargo.toml`. The commit that added it holds the crate as published, so `git log`
on this folder shows only Irori's changes. It stays out of the workspace, so Irori's
fmt and clippy settings don't apply to it.

When `gpui-pre` moves to a new version, copy that version's crate here and apply the
patches below again, or drop this folder once upstream has the fix.

## Patches

### Lazy `path_intermediate` and 4x `path_msaa` allocation (`src/wgpu_renderer.rs`)

Upstream `WgpuRendererCore::render_frame` called `ensure_intermediate_textures(size)`
unconditionally on every frame even when `scene.paths` was empty. On 4x MSAA adapters,
that kept five full-screen RGBA8 render targets resident in VRAM (about 21 MiB at
1280x800, 42 MiB at 1920x1080, 75 MiB at 2560x1440, and 165+ MiB at 4K/HiDPI) across
views that draw zero vector paths.

Now:

- `WgpuRendererCore::render_frame` calls `ensure_intermediate_textures(size)` only
  when `scene.paths` contains at least one path with non-empty vertices.
- Rendering a path-free frame calls `resources.invalidate_intermediate_textures()`,
  releasing `path_intermediate` and `path_msaa` back to `wgpu` once in-flight GPU work
  completes (matching `crates/gpui-pre-windows/src/directx_renderer.rs`).

### Tighter `wgpu::MemoryHints::Manual` slab cap (`src/wgpu_context.rs`)

Upstream `WgpuContext::create_device` passed `wgpu::MemoryHints::MemoryUsage`, which
configures `gpu-allocator` device blocks to escalate `8 -> 16 -> 32 -> 64 MiB`. A
single pinned atlas texture inside a 64 MiB slab prevented `vkFreeMemory` and caused
+64 MiB VRAM jumps across window resizes.

Now:

- `WgpuContext::create_device` passes `wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: (4 * 1024 * 1024)..(16 * 1024 * 1024) }`,
  capping suballocated Vulkan device blocks at 16 MiB so freed textures return memory
  to the OS more granularly.

### Clear atlas textures and bind groups on `unconfigure_surface` (`src/wgpu_renderer.rs`)

Upstream `WgpuRenderer::unconfigure_surface` dropped the swapchain and path
intermediates but left `WgpuAtlas` textures and `atlas_texture_bind_groups` alive,
pinning `gpu-allocator` device blocks while the window was minimized or suspended.

Now:

- `WgpuRenderer::unconfigure_surface` waits for in-flight device work, drops the
  surface, explicitly destroys and invalidates path intermediate/MSAA textures, clears
  `atlas_texture_bind_groups`, clears `self.atlas`, and polls the device so memory
  blocks can be freed immediately while hidden.
- Linux X11 and Wayland restore paths already trigger a forced full redraw
  (`force_render` -> `window.refresh()`) after `replace_surface`, repopulating the
  atlas on the first restored frame.

### Device loss during drawing, surface cleanup and resize (`src/wgpu_renderer.rs`)

If submission loses the device, wgpu 29.0.4 can reject both presentation
and discard before releasing the acquired image. Dropping the unpresented
frame can panic in discard. The renderer consumes the frame through
`present`, then uses the retained view to destroy the image on device loss.
This releases the Vulkan semaphore references before swapchain teardown.
The renderer requests a redraw so X11 also schedules recovery.

In wgpu 29.0.4, `Device::poll` can panic when a Vulkan fence wait or query
reports device loss. A check before the wait misses this case. Surface cleanup
and resize use the owning instance's `poll_all` and check the device loss
callback flag afterward. On loss, the renderer releases its surface and core
so the next visible draw can recover. The renderer still owns the sprite
atlas, so unconfigure clears its tiles and textures even after core release.

Recovery preserves the requested transparency. An opaque X11 window may use
`Inherit`. Inferring transparency from that mode can leave a premultiplied
pipeline in use when a later restore selects `Inherit` again.

### Isolate oversized (`> 1024 px`) atlas tiles (`src/wgpu_atlas.rs`)

Upstream `WgpuAtlasTextures::allocate` padded oversized tiles (`> 1024 px`) to at
least `1024 px` on both axes and scanned `textures.iter_mut().rev()` for subsequent
small tiles, packing long-lived icons, covers, or emojis into 5 to 8 MiB pages and
pinning them after a large hero or screenshot was evicted.

Now:

- Tiles larger than `DEFAULT_ATLAS_SIZE` (`1024x1024`) allocate a dedicated
  `oversized` texture sized tightly to `min_size.min(&max_atlas_size)` and are skipped
  when packing standard-sized tiles, so dropping the oversized image frees its GPU
  texture immediately.

### Request double-buffered swapchain latency (`src/wgpu_renderer.rs`)

Upstream `WgpuRenderer::new_internal` requested `desired_maximum_frame_latency: 2`
(`min_image_count = 3`). It now requests `1` (`min_image_count = 2` where the surface
capabilities allow, safely clamped by `wgpu-core` to the driver's supported range).

### Direct zero-copy atlas texture uploads (`src/wgpu_atlas.rs`)

Upstream `WgpuAtlasTextures::upload_texture` copied every uploaded glyph, SVG,
and image slice into a heap `Vec<u8>` inside `pending_uploads`, then copied it
again during `before_frame()` into `wgpu::Queue::write_texture` (which already
stages writes internally until submit).

Now:

- `WgpuAtlasTextures::upload_texture` calls `queue.write_texture(...)` directly,
  borrowing `bytes` zero-copy (`Cow::Borrowed`) for `Bgra8Unorm`/`R8Unorm` and
  allocating a temporary swizzle buffer only for `Rgba8Unorm` (GL fallback).
- `pending_uploads` is removed and `before_frame()` is kept as a no-op.

### Smaller initial `instance_buffer`, shrink on unconfigure, and drop dead `surfaces` pipeline (`src/wgpu_renderer.rs`)

Upstream `WgpuRendererCore::new` eagerly allocated a 2 MiB GPU instance buffer
per window that grew by 2x without ever shrinking on `unconfigure_surface`, and
compiled an unused `surfaces` pipeline (`vs_surface`/`fs_surface`).

Now:

- Initial instance buffer capacity starts at 256 KiB and grows via the existing
  `grow_instance_data` path when needed.
- `unconfigure_surface` destroys and resets oversized instance buffers back to
  256 KiB.
- The dead `surfaces` pipeline, bind group layout, and `SurfaceParams`/`PodBounds`
  types are removed.

### Clear transient glyph caches on `PlatformTextSystem::clear_caches` (`src/cosmic_text_system.rs`)

- `CosmicTextSystem` implements `PlatformTextSystem::clear_caches` to clear
  `pending_glyph_images` and reset `scratch` (`ShapeBuffer`) and
  `swash_scale_context` (`ScaleContext`) while keeping `fontdb` intact.

### Drop unused `metal`/`webgpu` `wgpu` features on Linux and unused optional `image` codecs (`Cargo.toml`)

- On Linux and FreeBSD, `wgpu` previously enabled `"metal"` and `"webgpu"`
  (activating `naga/wgsl-out` even though native Vulkan/GLES only needs
  `wgsl-in` plus SPIR-V/GLSL output). Removed `"metal"` and `"webgpu"` from
  the `cfg(any(target_os = "linux", target_os = "freebsd"))` `wgpu` dependency.
- Trimmed the optional `image` dependency features to match `gpui-pre`
  (`bmp`, `gif`, `ico`, `jpeg`, `png`, `qoi`, `webp`), avoiding unused
  `exr`/`tiff`/`rayon` codecs in test and bench builds.

### Error-scoped atlas/buffer creation and bounded device recovery on VRAM exhaustion (`src/wgpu_context.rs`, `src/wgpu_atlas.rs`, `src/wgpu_renderer.rs`)

In `wgpu-core` 29.0.4, `Device::create_texture` and `Device::create_buffer` treat
`OutOfMemory` as non-fatal, so `set_device_lost_callback` never runs when VRAM is
exhausted. Upstream `WgpuAtlasTextures::push_texture` cached the returned invalid
`"atlas"` texture and view, triggering cascading `Queue::write_texture` and
`Queue::submit` validation errors (`Texture with 'atlas' label is invalid` /
`TextureView with '' label is invalid`). Meanwhile `WgpuRenderer::draw` did not
observe synchronous errors after `render_frame` (presenting unrendered blank
frames), and its failure counter reset to `0` after 6 failures, looping forever
without escalating to `WgpuRenderer::recover()`.

Now:

- `wgpu_context.rs` formats `wgpu::Error::OutOfMemory` with its lower-level
  source context, exposes `capture_device_error` (synchronous `OutOfMemory`,
  `Validation`, and `Internal` error scopes on native `wgpu-core`), and adds
  `DeviceErrorState::{record_error, mark_device_lost}`.
- `WgpuAtlasTextures::push_texture` checks error scopes around `create_texture`
  and `create_view` on native targets, records failures in `DeviceErrorState`,
  latches per-frame OOM/internal failures to avoid repeated failing allocations
  within one paint pass, and returns `Err` without caching invalid textures or
  calling `Queue::write_texture`. `WgpuRendererCore::grow_instance_data` guards
  instance buffer/texture growth the same way so existing valid buffers stay
  intact on OOM.
- `WgpuRenderer::draw` observes pending errors before acquiring a surface frame
  and immediately after `render_frame` (discarding unrendered swapchain images
  when `!self.device_lost()` instead of presenting blank frames, while keeping
  PR #1007's present-and-destroy path on real wgpu device loss).
- `GpuErrorRecovery` replaces the looping `1..6 -> 0` counter with 2 bounded
  soft resets (clearing path intermediates, `atlas_texture_bind_groups`, and
  `self.atlas`, then polling the device) before escalating to
  `DeviceErrorState::mark_device_lost()` and `WgpuRenderer::recover()`.
- `WgpuRenderer::recover` clears the atlas before context recreation, exposes
  `recovery_backoff_remaining()` with exponential backoff (`1s -> 2s -> 4s -> 5s`
  cap, preserved across renderer replacement until a clean frame presents), and
  runs the `350 ms` stabilization sleep only on the first attempt.

# gpui-pre, patched

reviewed: 2026-12-23

GPUI's core UI crate, copied unchanged from crates.io's `gpui-pre` 0.3.9
(a snapshot of Zed's `gpui` at `93d745668805029476e6d7fbb19652116fed51de`,
Apache-2.0, `LICENSE-APACHE`) and used through `[patch.crates-io]` in the root
`Cargo.toml`. The commit that added it holds the crate as published (minus the
demo `examples/` tree), so `git log` on this folder shows only Irori's changes.
It stays out of the workspace, so Irori's fmt and clippy settings don't apply
to it.

When `gpui-pre` moves to a new version, copy that version's crate here and apply
the patches below again, or drop this folder once upstream has the fixes.

## Patches

### Drop unused image codecs and rayon feature (`Cargo.toml`)

Upstream `gpui-pre` enabled `dds`, `exr`, `ff`, `hdr`, `pnm`, `rayon`, `tga`,
and `tiff` on the `image` dependency, pulling OpenEXR (`exr`) and TIFF (`tiff`)
decoders into the release binary (~1.15 MiB of `.text`/`.rodata`) even though
Irori only decodes standard web/desktop artwork formats.

Now:

- `image` enables only `bmp`, `gif`, `ico`, `jpeg`, `png`, `qoi`, and `webp`
  with `default-features = false`.
- The unused `[[example]]` target declarations referencing the omitted
  `examples/` directory are removed from `Cargo.toml`.

### Shrink `TaffyLayoutEngine` and clear measured node contexts (`src/taffy.rs`)

Upstream `TaffyLayoutEngine::clear()` called `self.taffy.clear()` and
`.clear()` on its per-frame maps without shrinking backing buffers, so visiting
a dense route (Stores, Settings, or Game Page) permanently pinned multi-MiB
`SlotMap` capacity for the rest of the process lifetime. In addition, `taffy`
0.13's `TaffyTree::clear()` does not clear `node_context_data`, leaving
measured-node closures (`TextLayout` and `List` measure functions) retained
until slots are overwritten.

Now:

- `TaffyLayoutEngine` tracks `measured_nodes` registered via
  `request_measured_layout`.
- When `self.taffy.total_node_count() > 1024`, `clear()` replaces `self.taffy`
  with a fresh `TaffyTree::new()` (with `disable_rounding()` preserved) and
  resets oversized per-frame layout maps.
- Below the threshold, `clear()` explicitly removes each measured node's
  context (`set_node_context(node, None)`) before calling `self.taffy.clear()`.

### Avoid 32-element `DecorationRun` over-allocation per `WrappedLine` (`src/text_system.rs`)

Upstream `WindowTextSystem::shape_text` initialized `decoration_runs` with
`Vec::with_capacity(32)` (~1.8 KiB per line) for every wrapped line even though
most UI text lines carry a single `DecorationRun` (or none for empty lines).

Now:

- `WindowTextSystem::shape_text` allocates `Vec::with_capacity(1)` for
  non-empty lines and `Vec::new()` for empty lines.

### Styled system notifications: image, category, priority and sound (`src/platform.rs`, `src/app.rs`)

Upstream `SystemNotification` carried only a tag, a title, a body and actions,
so an app could not show the picture a notification is about (such as a game's
cover), tell Linux notification servers what kind of event it was, or ask for a
sound on Windows, where toasts were always silent.

Now:

- `SystemNotificationStyle` (`Default`) holds `image: Option<PathBuf>` (shown
  inside the notification; the app icon stays), `category` (XDG category name
  such as `transfer.complete`), `low_priority`, `sound`, and `timeout` (how
  long the popup stays up; `None` keeps the desktop's setting and
  `Duration::ZERO` keeps it until closed).
- `Platform::show_styled_system_notification` takes a notification and a style;
  its default posts the plain notification, so platforms without support (and
  the crates.io macOS backend) are unchanged. `App::show_styled_system_notification`
  calls it.
- `SystemNotification` itself is unchanged: `gpui-component` builds it with a
  struct literal, so new fields there would break that crate.

### Add `prompt_for_paths_in_dir` (`src/platform.rs`, `src/app.rs`, test harness)

Upstream `PathPromptOptions` has no starting-directory field. Adding a field to
`PathPromptOptions` would break struct-literal callers, so an additive default
method is provided instead:

- `Platform::prompt_for_paths_in_dir(options, starting_directory)` defaults to
  calling `self.prompt_for_paths(options)` so unpatched backends (such as
  `gpui-pre-macos`) continue to compile and fall back cleanly.
- `App::prompt_for_paths_in_dir` exposes it to application code.
- `TestPlatform` and `TestAppContext::simulate_path_prompt_response_with_dir`
  record and expose the requested starting directory for UI tests.

### Avoid redundant pixel-buffer clone on static image decode (`src/platform.rs`)

Upstream `decode_static_image_from_decoder` returned
`SmallVec::from_elem(Frame::new(data), 1)`, which cloned the decoded `Frame`
(deep-copying the full BGRA pixel buffer) and immediately dropped the original,
doubling peak heap during every JPEG/PNG/WebP/BMP/ICO decode.

Now:

- `decode_static_image_from_decoder` returns
  `SmallVec::from_const([Frame::new(data)])`, moving the buffer in place.

### Smaller arena chunks, spill cleanup, and idle shrink (`src/arena.rs`, `src/app.rs`)

Upstream `App` initialized `element_arena` and `event_arena` at 1 MiB each
(2 MiB upfront), and `Arena::force_clear()` reset offsets without dropping
spilled chunks or releasing memory when hidden to the tray.

Now:

- `App` initializes `element_arena` at 256 KiB and `event_arena` at 32 KiB.
- `Arena::allocate_next_chunk` sizes spilled chunks to
  `max(chunk_size, layout.size() + layout.align())` so oversized allocations
  never panic, and `Arena::force_clear()` drops spilled chunks beyond chunk 0

### Sprite atlas SVG prefix eviction (`src/platform.rs`, `src/window.rs`, `src/app.rs`)

Swapping declarative icon packs during `--pack-dev` or pack trials changes SVG
bytes behind existing `AssetSource` paths (`icons/*`). Without targeted
eviction, old rasterized SVG tiles stay pinned in the sprite atlas.

Now:

- `PlatformAtlas::evict_prefix(&self, prefix: &str) -> usize` defaults to a
  no-op so unpatched platform backends continue to compile, while
  `AtlasState::evict_prefix` and `HeadlessAtlas::evict_prefix` evict all
  matching `AtlasKey::Svg` tiles through `AtlasBackend::remove`.
- `Window` tracks painted `RenderSvgParams` keys and exposes
  `Window::evict_svg_prefix(&mut self, prefix: &str)` (plus `App::evict_svg_prefix`),
  removing matching keys via both `PlatformAtlas::evict_prefix` and
  `PlatformAtlas::remove` so every backend (`WgpuAtlas`, `DirectXAtlas`,
  `MetalAtlas`, `HeadlessAtlas`) frees VRAM tiles cleanly.
  (and oversized chunk 0).
- `Arena::shrink()` releases backing chunks when `scope_depth == 0` and no
  allocations are live, while `Arena::alloc` checks `chunks.get_mut(...)` so
  subsequent allocations after tray reopen recreate chunks cleanly.
- `App::shrink_arenas()` exposes idle shrinking for tray-hide cleanup.

### Lazy missing-glyph channel, text cache clearing, and oversized frame/scene shrink (`src/text_system.rs`, `src/platform.rs`, `src/scene.rs`, `src/window.rs`)

Upstream `TextSystem::new` eagerly allocated a 1024-slot `async_channel`
(~49 KiB) even when `on_missing_glyphs` was never used, text raster/pool caches
had no tray-hide clear hook, and `Scene`/`Frame` backing `Vec`s retained peak
capacity after dense routes.

Now:

- `TextSystem` initializes the missing-glyph channel lazily on first
  `take_missing_glyph_receiver()` or `enable_missing_glyph_reporting()`.
- `PlatformTextSystem::clear_caches(&self)` (default no-op for cross-platform
  compatibility) and `TextSystem::clear_caches(&self)` clear discardable glyph
  raster bounds, wrapper/font-run pools, and platform rasterizer caches.
- `Scene::clear()` and `Frame::clear()` release backing buffers exceeding 4096
  elements so peak capacity from dense routes is returned to the allocator.

### Grow worker stack during SVG parsing and rasterization (`Cargo.toml`, `src/svg_renderer.rs`, `tests/svg_stack.rs`)

On macOS, `gpui-pre-apple` dispatches `cx.background_executor()` tasks onto
Grand Central Dispatch global worker queues, whose pthreads have a 512 KiB
stack. Under fat-LTO release builds (`lto = "fat"`, `codegen-units = 1`,
`opt-level = "s"` with `resvg/raster-images`), LLVM inlines single-caller
`resvg::render::render_node` and `resvg::image::render` into recursive
`resvg::render::render_nodes`, giving each nested `<g>` group a ~31.5 KiB stack
frame and overflowing 512 KiB worker stacks on deeply nested SVGs.

Now:

- `Cargo.toml` adds `stack_grower` (`package = "stacker"`, `0.1`) on non-Wasm
  targets (renamed to avoid colliding with upstream's `stacker` feature flag).
- `SvgRenderer` wraps `usvg::Tree::from_data` and `resvg::render` in
  `stack_grower::maybe_grow(768 * 1024, 2 * 1024 * 1024, ...)`, switching
  512 KiB macOS worker threads onto a 2 MiB stack segment while leaving 1 MiB
  and 2 MiB worker stacks running in place without allocation.

### Respect child offsets, CSD insets, and submenu left-flipping in `Anchored` (`src/elements/anchored.rs`, `src/window.rs`)

Upstream `Anchored::prepaint` evaluated window collisions from `bounds.origin`
and `children_bounds.size` without adding the child's relative layout offset
(`children_bounds.origin - bounds.origin`), and tested `desired.right() > limits.right()`
against the raw viewport instead of `viewport - edges`. That let `gpui-component`
context menus invade the `20 px` Linux CSD shadow margin and prevented right-offset
`PopupMenu` submenus from flipping or clamping when opened near the right edge of
the window.

Now:

- `Anchored::prepaint` derives per-side `frame_insets` from
  `window.window_decorations()` and `window.client_inset` (skipping tiled sides),
  includes `child_offset = children_bounds.origin - bounds.origin`, and clamps
  against `[min_x, max_x]` and `[min_y, max_y]`.
- Relative right-opening submenus (`anchor_position.is_none()`, `TopLeft`/`BottomLeft`,
  `child_offset.x > 0`) flip to the symmetric left side of their parent menu when
  they overflow the right edge.
- `Window` and `DeferredDraw` carry a 1-byte `anchored_flipped_x` flag so nested
  submenus inside a left-flipped submenu keep cascading left while space remains.

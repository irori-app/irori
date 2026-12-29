# gpui-pre, patched

reviewed: 2026-12-29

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

### Rounded layers and transparent window outlines

Set the radius and `overflow_hidden()` on the container around artwork,
gradients and panel backgrounds. The rectangular content mask alone leaves
square corners. During paint, `window/rounded_clip.rs` propagates the radius
to matching corners of quads and images, including layers flush with the
inside of a border. Larger child radii survive. Inset content, arbitrary
paths and partially scrolled edges still use the ordinary rectangular mask.

In `elements/img.rs`, only infer an aspect ratio if a dimension is automatic.
With both dimensions set, `ObjectFit` must fit the source inside that box.
Otherwise a tall cover can push the bottom curve outside its viewport.

For transparent desktop windows, mark the visible root with
`.window_surface()`. Mark protruding badges separately. The scene records
their snapped outlines and replays them with cached paint operations.
See `gpui-pre-linux/PATCHES.md` for the X11 fallback. Regression coverage
lives in `ui-kit/src/surface/tests.rs` and the Discover mini and floating
window tests.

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

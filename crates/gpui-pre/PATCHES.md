# gpui-pre, patched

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

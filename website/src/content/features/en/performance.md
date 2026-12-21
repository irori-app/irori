---
title: Fast, light and quiet
seoTitle: 'A lightweight native Rust game launcher: 112 MiB empty, 85.6 MiB binary'
description: 'One native Rust GPU process: 112.4 MiB empty (1.6.5 baseline), 85.6 MiB 1.6.7 Linux binary, 0.00% idle CPU, 3x to 4x faster search and -23.6% startup heap.'
tag: Performance
summary: 'One native Rust GPU process: 112.4 MiB empty (1.6.5 baseline), 85.6 MiB 1.6.7 Linux binary, 3x to 4x faster search and 0.00% idle CPU.'
icon: gauge
screen: library-list
order: 15
updated: 2026-12-16
related: [library, bigpicture, downloads]
highlights:
  - title: One native Rust process
    body: Rendered directly on your GPU with GPUI, with zero Chromium or Electron browser processes inside the window.
  - title: 3x to 4x faster search in 1.6.7
    body: Library search latency dropped 68.5% to 78.4% on 1,000 games, with smart-collection indexing 73.9% faster.
  - title: -23.6% startup heap and 85.6 MiB binary
    body: Startup peak heap dropped 13.07 MiB with 54.5% fewer allocations, and compressed assets cut the stripped Linux release binary by 5.01 MiB down to 85.6 MiB.
  - title: 0.00% idle CPU and virtualized views
    body: Demand-driven Wayland and X11 frame loops keep idle CPU at 0.00%, while Library, Deals, Recomp, Mod Store and News virtualize long lists cleanly.
  - title: Bounded art and memory caches
    body: Covers decode once to disk thumbnails inside bounded LRU image caches across every view, dialog, mod grid and news feed.
  - title: Memory-safe by default
    body: First-party crates forbid unsafe Rust code by default (scoped strictly to platform/FFI crates), with fuzzing and release SBOMs.
---

## The numbers

Measured on the Irori `1.6.5` baseline on Linux (CachyOS, KDE Plasma Wayland `kwin_wayland --virtual 1920x1080`, AMD Radeon RX 9070 XT `radv`, official `docs/benchmarks/compare.py` 3 rounds, `--settle 45 --idle 30`, host overlays disabled; full method and historical baselines in [docs/BENCHMARKS.md](https://github.com/irori-app/irori/blob/main/docs/BENCHMARKS.md)):

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) | Binary size (`1.6.7`) |
| --- | --- | --- | --- | --- |
| 0 games (synthetic empty) | 112.4 MiB | 1 | 0.00 % | 85.6 MiB |
| 300 games (rich synthetic + art) | 127.6 MiB | 1 | 0.03 % | 85.6 MiB |
| 1,000 games (rich synthetic + art) | 130.9 MiB | 1 | 0.07 % | 85.6 MiB |
| 1,431 games (real multi-store library) | 145.5 MiB | 1 | 0.23 % (`0.00 %` settled) | 85.6 MiB |

In `1.6.7`, further engine and memory optimizations landed on top of that baseline:

- Library search runs **3x to 4x faster** (`-68.5%` to `-78.4%` latency on 1,000 games), and smart-collection indexing is **`-73.9%` faster**.
- Startup peak heap memory dropped **`-23.6%` (`-13.07 MiB`)** with **`-54.5%` fewer allocations**, and long lists across Library, Deals, Recomp, Mod Store and News scroll smoothly through virtualization without rendering off-screen rows.
- Tighter memory caches and compressed embedded assets shrank the stripped Linux release binary by **`-5.01 MiB`** (down to **`85.64 MiB`**).

On top of that, shipped Linux release builds apply 3-stage offline temporal LLVM PGO with `rust-lld` startup code ordering (`--bp-startup-sort=function`, `--call-graph-profile-sort=cdsort`), vendored `gpui-pre` layout and text memory patches, and out-of-line `GameEnrichment` overlays with interned `Arc<str>` Steam tags.

Empty-profile comparison (`--settle 45 --idle 30`; Irori `1.6.5` baseline measured on CachyOS Wayland RX 9070 XT, Heroic `2.22.4` reference from Nobara Linux RX 7900 XTX in `docs/BENCHMARKS.md`):

| | Irori (`1.6.5` baseline / `1.6.7` binary) | Heroic Games Launcher 2.22.4 |
| --- | --- | --- |
| Memory (empty profile) | `112.4 MiB` | `478.2 MiB` |
| Processes | `1` | `7` |
| CPU while idle | `0.00 %` | `6.6 %` (median) |
| Program size | `85.6 MiB` (`89.8 MB`) | `368 MB` |

## Built to stay out of your game’s way

Irori is written in Rust with GPUI and renders directly on your graphics card with no Electron or embedded web view in the main window. The optional `irori-sign-in` helper runs only while you sign in to a store and exits right after.

In shipped 1.6.0 release builds, Irori enables `mimalloc` with transparent huge pages (THP) disabled, caps background worker pools, builds with `fat` LTO, `opt-level = "s"` defaults (keeping rendering, decompression and download hot paths at full speed) and `--icf=safe` (plus `DT_RELR` on Flatpak and Nix), stores locales in key-split zstd catalogs and trims unused symbols and dependency features. That cuts the stripped Linux binary from `200.5 MiB` down to `81.1 MiB` (`77.8 MiB` on Flatpak/Nix, `-59.5%` to `-61.2%` with crash backtraces kept enabled) and cuts real-library open-window memory by `60.4%` (`424.8 MiB` to `168.3 MiB`, `148.9 MiB` at `1280x800`).

Irori 1.6.0 cuts cross-OS RAM, VRAM, thread count and CPU usage further:

- Byte-budgeted `LruImageCache` instances cover the shell, dialogs, Mod Store, Art Picker, News feeds and remote Markdown images, capping non-fullscreen decode widths, downsampling cached thumbnails and dropping GPU textures immediately when panels or media players reset.
- Inactive Stores, Settings and Downloads pages, Deals, Recomp catalog and Steam details evict automatically on route leave, window minimize and game launch while zero-timer executor sweeps drain `mimalloc` thread-local heaps across main, GPUI workers and Tokio pools.
- Linux X11 and XWayland frame loops run demand-driven via `schedule_frame` (`0.000%` idle CPU), 11 `notify-rs` watchers consolidate into one `WatchHub`, `irori-instance` runs as an async Tokio task, Linux gamepad initialization stays lazy via `/dev/input` watch (`17` tray threads, `20-21` open idle), and `gpui-pre-wgpu` uses lazy path MSAA, tighter VRAM slabs and minimize atlas clearing.
- Vendored `gpui-pre 0.3.9` releases retained `taffy` measure closures and shrinks oversized layout trees past `1,024` nodes, lowers `WrappedLine` `decoration_runs` capacity from `32` to `1`/`0`, drops unused `exr`/`tiff` decoders, and Linux release pipelines use 3-stage offline temporal LLVM PGO with clean `SIGTERM` exit and `lld` startup sorting so cold code pages never load at startup.

## Virtualized grids and event-driven wakeups

Cover art decodes once into disk thumbnails inside a bounded GPU cache, with at most two images decoded simultaneously. Every long grid and list (including Library, Mod Store, Art Picker, Gaming News and Releases) is virtualized so only on-screen rows exist, and filtered views rebuild only when inputs change.

Process watching uses event-driven OS primitives (`pidfd_open` and `poll` on Linux), file watchers track third-party launchers without polling, cached network monitors avoid repeated probes, and vendored `gilrs` controller threads sleep on idle across Linux, macOS and Windows.

## Hardened architecture and zero telemetry

Across Irori’s workspace, every active first-party crate inherits `unsafe_code = "deny"` and `undocumented_unsafe_blocks = "deny"` by default (`irori-services` enforces `#![forbid(unsafe_code)]`, scoping audited unsafe blocks strictly to nine platform and FFI crates), bare `.unwrap()` is denied in production code, parser paths run under `cargo-fuzz` harnesses, and tagged releases ship with an attached SBOM.

Irori sends zero telemetry, analytics or remote crash reports, and supports live switching across all 19 interface languages without restarting.

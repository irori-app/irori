---
title: Fast, light and quiet
seoTitle: 'A lightweight native Rust game launcher: -87.7% search time, -93.7% idle wakeups'
description: 'One native Rust GPU process: 112.4 MiB empty baseline, -87.7% prefix search time, -93.7% idle CPU wakeups, 14.14 MiB smaller Linux binaries and FUSE-free AppImage.'
tag: Performance
summary: 'One native Rust GPU process: 112.4 MiB empty baseline, -87.7% prefix search time, -93.7% fewer idle CPU wakeups and up to 14.14 MiB smaller Linux binaries in 1.7.0.'
icon: gauge
screen: library-list
order: 15
updated: 2026-12-28
related: [library, bigpicture, downloads]
highlights:
  - title: One native Rust process
    body: Rendered directly on your GPU with GPUI, with zero Chromium or Electron browser processes inside the window.
  - title: -87.7% faster search ranking in 1.7.0
    body: Ranking prefix search matches on a 1,000-game test library takes 87.7% less time, with search and smart-category updates 43% to 88% faster.
  - title: -93.7% fewer idle CPU wakeups
    body: Event-driven local save watchers, demand-driven Wayland and X11 frame loops and background I/O cut idle CPU wakeups by 93.7% while keeping the UI responsive.
  - title: Up to 14.14 MiB smaller Linux executables
    body: Together, the three Linux executables shrink by up to 14.14 MiB with DT_RELR (9.86 MiB without), and the Linux AppImage starts without FUSE.
  - title: Bounded art and memory caches
    body: Covers decode once to disk thumbnails inside bounded LRU image caches across every view, dialog, mod grid and news feed.
  - title: Memory-safe by default
    body: First-party crates forbid unsafe Rust code by default (scoped strictly to platform/FFI crates), with fuzzing, helper isolation and release SBOMs.
---

## The numbers

Measured on the Irori `1.6.5` baseline on Linux (CachyOS, KDE Plasma Wayland `kwin_wayland --virtual 1920x1080`, AMD Radeon RX 9070 XT `radv`, official `docs/benchmarks/compare.py` 3 rounds, `--settle 45 --idle 30`, host overlays disabled; full method and historical baselines in [docs/BENCHMARKS.md](https://github.com/irori-app/irori/blob/main/docs/BENCHMARKS.md)):

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) |
| --- | --- | --- | --- |
| 0 games (synthetic empty) | 112.4 MiB | 1 | 0.00 % |
| 300 games (rich synthetic + art) | 127.6 MiB | 1 | 0.03 % |
| 1,000 games (rich synthetic + art) | 130.9 MiB | 1 | 0.07 % |
| 1,431 games (real multi-store library) | 145.5 MiB | 1 | 0.23 % (`0.00 %` settled) |

In `1.7.0`, another round of runtime CPU, RAM, latency and binary-size optimizations landed on top of the `1.6.5` / `1.6.7` gains:

- **-87.7% prefix search ranking time** on a 1,000-game test library, with search and smart-category updates running **43% to 88% faster** overall.
- **-93.7% fewer idle CPU wakeups** while sitting open, paired with event-driven local emulator achievement watchers that eliminate idle background scans.
- **Up to 14.14 MiB saved** across the three Linux executables with `DT_RELR` enabled (**9.86 MiB** without `DT_RELR`).
- Background file I/O and helper process spawning keep browsing smooth, and the Linux AppImage starts without FUSE.

On top of that, shipped Linux release builds apply 3-stage offline temporal LLVM PGO with `rust-lld` startup code ordering (`--bp-startup-sort=function`, `--call-graph-profile-sort=cdsort`), vendored `gpui-pre` layout and text memory patches, and out-of-line `GameEnrichment` overlays with interned `Arc<str>` Steam tags.

Empty-profile comparison (`--settle 45 --idle 30`; Irori `1.6.5` baseline measured on CachyOS Wayland RX 9070 XT, Heroic `2.22.4` reference from Nobara Linux RX 7900 XTX in `docs/BENCHMARKS.md`):

| | Irori (`1.6.5` baseline) | Heroic Games Launcher 2.22.4 |
| --- | --- | --- |
| Memory (empty profile) | `112.4 MiB` | `478.2 MiB` |
| Processes | `1` | `7` |
| CPU while idle | `0.00 %` | `6.6 %` (median) |

## Built to stay out of your game's way

Irori is written in Rust with GPUI and renders directly on your graphics card with no Electron or embedded web view in the main window. The optional `irori-sign-in` helper runs only while you sign in to a store and exits right after, while extensions and GOG Galaxy run in isolated helper processes.

In shipped release builds, Irori enables `mimalloc` with transparent huge pages (THP) disabled, caps background worker pools, builds with `fat` LTO, `opt-level = "s"` defaults (keeping rendering, decompression and download hot paths at full speed) and `--icf=safe` (plus `DT_RELR` on Flatpak and Nix), stores locales in key-split zstd catalogs and trims unused symbols and dependency features.

- Byte-budgeted `LruImageCache` instances cover the shell, dialogs, Mod Store, Art Picker, News feeds and remote Markdown images, capping non-fullscreen decode widths, downsampling cached thumbnails and dropping GPU textures immediately when panels or media players reset.
- Inactive Stores, Settings and Downloads pages, Deals, Recomp catalog and Steam details evict automatically on route leave, window minimize and game launch while zero-timer executor sweeps drain `mimalloc` thread-local heaps across main, GPUI workers and Tokio pools.
- Linux X11 and XWayland frame loops run demand-driven via `schedule_frame` (`0.000%` idle CPU), file watchers consolidate into one `WatchHub`, `irori-instance` runs as an async Tokio task, Linux gamepad initialization stays lazy via `/dev/input` watch, and `gpui-pre-wgpu` uses lazy path MSAA, tighter VRAM slabs and minimize atlas clearing.

## Virtualized grids and event-driven wakeups

Cover art decodes once into disk thumbnails inside a bounded GPU cache, with at most two images decoded simultaneously. Every long grid and list (including Library, Mod Store, Art Picker, Gaming News and Releases) is virtualized so only on-screen rows exist, and filtered views rebuild only when inputs change.

Process watching uses event-driven OS primitives (`pidfd_open` and `poll` on Linux), file watchers track third-party launchers and local emulator achievement saves without polling, cached network monitors avoid repeated probes, and vendored `gilrs` controller threads sleep on idle across Linux, macOS and Windows.

## Hardened architecture and zero telemetry

Across Irori's workspace, every active first-party crate inherits `unsafe_code = "deny"` and `undocumented_unsafe_blocks = "deny"` by default (`irori-services` enforces `#![forbid(unsafe_code)]`), bare `.unwrap()` is denied in production code, parser paths run under `cargo-fuzz` harnesses, and tagged releases ship with an attached CycloneDX SBOM and build provenance attestations.

Irori sends zero telemetry, analytics or remote crash reports, and supports live switching across all 19 interface languages without restarting.

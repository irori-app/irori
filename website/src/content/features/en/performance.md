---
title: Fast, light and quiet
seoTitle: 'A lightweight native Rust game launcher: 116 MiB empty, 81 MiB binary'
description: 'One native Rust GPU process: 116.5 MiB empty, 148.9 MiB on 1,416 games at 1280x800, 0.00% idle CPU, and an 81.1 MiB release binary (77.8 MiB Flatpak/Nix).'
tag: Performance
summary: 'One native Rust GPU process: 116.5 MiB empty, 148.9 MiB on 1,416 games (Deck), 0.00% idle CPU, 81.1 MiB binary.'
icon: gauge
screen: library-list
order: 15
updated: 2026-12-08
related: [library, bigpicture, downloads]
highlights:
  - title: One native Rust process
    body: Rendered directly on your GPU with GPUI, with zero Chromium or Electron browser processes inside the window.
  - title: Cross-OS tray GPU release
    body: Closing windows to tray releases Linux Vulkan and Windows D3D11 GPU contexts and drops minimized VRAM textures.
  - title: Linux temporal PGO, LTO and 81.1 MiB binary
    body: Uses fat LTO, opt-level=s defaults, --icf=safe, key-split zstd locales and Linux temporal LLVM PGO with startup code ordering, cutting binary size by 59.5% and resident .text to 50%.
  - title: 0.00% idle CPU and low VRAM
    body: Demand-driven Wayland and X11/XWayland frames, consolidated WatchHub and tighter VRAM slabs cut desktop VRAM up to 79.8% minimized and idle threads to 17-21.
  - title: Bounded art and virtual grids
    body: Covers decode once to disk thumbnails inside bounded LRU image caches across every view, dialog, mod grid and news feed.
  - title: Memory-safe by default
    body: First-party crates forbid unsafe Rust code by default (scoped strictly to platform/FFI crates), with fuzzing and release SBOMs.
---

## The numbers

Measured on Irori 1.6.0 on Linux (CachyOS, KDE Plasma Wayland, AMD Radeon RX 9070 XT `radv`, `81.12 MiB` stripped release binary / `77.77 MiB` Flatpak & Nix, official `docs/benchmarks/compare.py` 3 rounds with cool binary cache, `--settle 45 --idle 30`, host overlays disabled; full method and historical 1.1.0 reference in [docs/BENCHMARKS.md](https://github.com/irori-app/irori/blob/main/docs/BENCHMARKS.md)):

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) | Binary size |
| --- | --- | --- | --- | --- |
| 0 games (synthetic empty) | 116.5 MiB | 1 | 0.00 % | 81.1 MiB |
| 300 games (rich synthetic + art) | 132.4 MiB | 1 | 0.00 % | 81.1 MiB |
| 1,000 games (rich synthetic + art) | 136.6 MiB | 1 | 0.00 % | 81.1 MiB |
| 1,416 games (real multi-store library) | 168.3 MiB (`148.9 MiB` at `1280x800`) | 1 | 0.00 % | 81.1 MiB |

In five-state runtime testing on the same real library (`1,416` games, XWayland RADV, `SwapPss = 0.00 MiB`), open-window memory stays at `198.6 MiB` after navigating 10 game pages, Game Settings, App Settings, all 5 Stores tabs and Downloads (`195.0 MiB` after 60s open idle with `21` threads and `0.000%` CPU, down `66.1%` from `585.7 MiB` before the 1.6.0 optimization passes), drops to `157.2 MiB` (`17` threads, `0.000%` CPU, `0 MiB` VRAM) when hidden to tray, and keeps peak `VmHWM` at `245.7 MiB` (`212.0 MiB` before opening the 2,445-entry Recomp catalog, down `63.5%` from `673.5 MiB`). Desktop VRAM drops from `170.8 / 234.9 MiB` to `78.8 / 78.8 MiB` at 1080p Grid and post-resize (`-53.9% / -66.5%`), from `145.6 MiB` to `29.5 MiB` minimized (`-79.8%`), and to `52.1 MiB` on `1280x800` Steam Deck Game Page (`-31.0%`).

On top of that, Round 3 adds Linux temporal LLVM PGO with `rust-lld` startup code ordering (`--bp-startup-sort=function`, `--call-graph-profile-sort=cdsort`), vendored `gpui-pre 0.3.9` layout and text memory patches, and out-of-line `GameEnrichment` overlays with interned `Arc<str>` Steam tags. In side-by-side cold-cache Linux x86_64 Wayland benchmarks (`POSIX_FADV_DONTNEED`, 10s settle + 15s idle), `Pss` drops another `-10.03 MiB` empty (`105.60 -> 95.57 MiB`), `-13.36 MiB` on 300 games (`121.60 -> 108.24 MiB`, `VmHWM` `-18.09 MiB`), and `-14.27 MiB` on 1,000 games (`124.94 -> 110.67 MiB`, `VmHWM` `-18.23 MiB`), while resident `.text` drops from `69.0%` to `50.0%` (`-12.54 MiB`) and ELF `.text` shrinks another `-1.20 MiB` with `.eh_frame` crash backtraces intact.

Empty-profile comparison (`--settle 45 --idle 30`; Irori 1.6.0 measured on CachyOS Wayland RX 9070 XT, Heroic 2.22.4 reference from Nobara Linux RX 7900 XTX in `docs/BENCHMARKS.md`):

| | Irori 1.6.0 | Heroic Games Launcher 2.22.4 |
| --- | --- | --- |
| Memory (empty profile) | `116.5 MiB` (`95.6 MiB` cold-cache PGO) | `478.2 MiB` |
| Processes | `1` | `7` |
| CPU while idle | `0.00 %` | `6.6 %` (median) |
| Program size | `81.1 MiB` (`77.8 MiB` Flatpak/Nix) | `368 MB` |

## Built to stay out of your game’s way

Irori is written in Rust with GPUI and renders directly on your graphics card with no Electron or embedded web view in the main window. The optional `irori-sign-in` helper runs only while you sign in to a store and exits right after.

In shipped 1.6.0 release builds, Irori enables `mimalloc` with transparent huge pages (THP) disabled, caps background worker pools, builds with `fat` LTO, `opt-level = "s"` defaults (keeping rendering, decompression and download hot paths at full speed) and `--icf=safe` (plus `DT_RELR` on Flatpak and Nix), stores locales in key-split zstd catalogs and trims unused symbols and dependency features. That cuts the stripped Linux binary from `200.5 MiB` down to `81.1 MiB` (`77.8 MiB` on Flatpak/Nix, `-59.5%` to `-61.2%` with crash backtraces kept enabled) and cuts real-library open-window memory by `60.4%` (`424.8 MiB` to `168.3 MiB`, `148.9 MiB` at `1280x800`).

Irori 1.6.0 cuts cross-OS RAM, VRAM, thread count and CPU usage further:

- Byte-budgeted `LruImageCache` instances cover the shell, dialogs, Mod Store, Art Picker, News feeds and remote Markdown images, capping non-fullscreen decode widths, downsampling cached thumbnails and dropping GPU textures immediately when panels or media players reset.
- Inactive Stores, Settings and Downloads pages, Deals, Recomp catalog and Steam details evict automatically on route leave, window minimize and game launch while zero-timer executor sweeps drain `mimalloc` thread-local heaps across main, GPUI workers and Tokio pools.
- Linux X11 and XWayland frame loops run demand-driven via `schedule_frame` (`0.000%` idle CPU), 11 `notify-rs` watchers consolidate into one `WatchHub`, `irori-instance` runs as an async Tokio task, Linux gamepad initialization stays lazy via `/dev/input` watch (`17` tray threads, `20-21` open idle), and `gpui-pre-wgpu` uses lazy path MSAA, tighter VRAM slabs and minimize atlas clearing.
- Vendored `gpui-pre 0.3.9` releases retained `taffy` measure closures and shrinks oversized layout trees past `1,024` nodes, lowers `WrappedLine` `decoration_runs` capacity from `32` to `1`/`0`, drops unused `exr`/`tiff` decoders, and Linux release pipelines use 3-stage offline temporal LLVM PGO with clean `SIGTERM` exit and `lld` startup sorting so cold code pages never load at startup.

## Releases your GPU in the tray on Linux and Windows

When all Irori windows close to the system tray on Linux (Wayland and X11) or Windows, Irori tears down its Vulkan or D3D11 GPU context completely and releases path textures on minimize. That stops background driver wakeups and lets discrete GPUs such as NVIDIA Optimus drop into low-power sleep states until you reopen the window.

## Virtualized grids and event-driven wakeups

Cover art decodes once into disk thumbnails inside a bounded GPU cache, with at most two images decoded simultaneously. Every long grid and list (including Library, Mod Store, Art Picker, Gaming News and Releases) is virtualized so only on-screen rows exist, and filtered views rebuild only when inputs change.

Process watching uses event-driven OS primitives (`pidfd_open` and `poll` on Linux), file watchers track third-party launchers without polling, cached network monitors avoid repeated probes, and vendored `gilrs` controller threads sleep on idle across Linux, macOS and Windows.

## Hardened architecture and zero telemetry

Across Irori’s workspace, first-party crates enforce `unsafe_code = "forbid"` by default (scoping unsafe blocks strictly to platform and FFI crates), bare `.unwrap()` is denied in production code, parser paths run under `cargo-fuzz` harnesses, and tagged releases ship with an attached SBOM.

Irori sends zero telemetry, analytics or remote crash reports, and supports live switching across all 19 interface languages without restarting.

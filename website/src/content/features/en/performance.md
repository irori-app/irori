---
title: Fast, light and quiet
seoTitle: 'A lightweight native Rust game launcher: 141 MiB empty, 173 MiB on 1,416 games'
description: 'One native Rust GPU process: 141.5 MiB empty, 172.9 MiB on a 1,416-game real library, 0.00% idle CPU, and a 92.4 MiB stripped release binary.'
tag: Performance
summary: 'One native Rust GPU process: 141.5 MiB empty, 172.9 MiB on 1,416 real games, 0.00% idle CPU, 92.4 MiB binary.'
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
  - title: mimalloc, fat LTO and 92.4 MiB binary
    body: Disables mimalloc THP, uses fat LTO with opt-level=s defaults and zstd locales, cutting the stripped binary by 53.9% to 92.4 MiB.
  - title: Event-driven idle loop
    body: Uses pidfd_open and poll on Linux, cached network monitors and idle-sleeping controller threads to keep idle CPU near zero.
  - title: Bounded art and virtual grids
    body: Covers decode once to disk thumbnails inside bounded LRU image caches across every view, dialog, mod grid and news feed.
  - title: Memory-safe by default
    body: First-party crates forbid unsafe Rust code by default (scoped strictly to platform/FFI crates), with fuzzing and release SBOMs.
---

## The numbers

Measured on Irori 1.6.0 on Linux (CachyOS, KDE Plasma Wayland, AMD Radeon RX 9070 XT `radv`, `92.41 MiB` stripped release binary, official `docs/benchmarks/compare.py --rounds 2 --settle 45 --idle 30`, host overlays disabled; full method and historical 1.1.0 reference in [docs/BENCHMARKS.md](https://github.com/irori-app/irori/blob/main/docs/BENCHMARKS.md)):

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) | Binary size |
| --- | --- | --- | --- | --- |
| 0 games (synthetic empty) | 141.5 MiB | 1 | 0.00 % | 92.4 MiB |
| 300 games (rich synthetic + art) | 151.7 MiB | 1 | 0.00 % | 92.4 MiB |
| 1,000 games (rich synthetic + art) | 156.6 MiB | 1 | 0.00 % | 92.4 MiB |
| 1,416 games (real multi-store library) | 172.9 MiB | 1 | 0.00 % | 92.4 MiB |

In five-state runtime testing on the same real library (`1,413` active games, `SwapPss = 0.0 MiB`), open-window memory stays at `199.3 MiB` even after navigating 10 game pages, Game Settings, Stores and Downloads (down `66.0%` from `585.7 MiB` before the 1.6.0 optimization pass), drops to `161.8 MiB` (`0.00%` CPU) when hidden to tray, and keeps peak `VmHWM` at `247.5 MiB` (down `63.3%` from `673.5 MiB`).

Historical 0.2.0 empty-profile baseline (`--settle 45 --idle 30`, Nobara Linux, RX 7900 XTX):

| | Irori 0.2.0 | Heroic Games Launcher 2.22.4 |
| --- | --- | --- |
| Memory | 87.5 MiB | 478.2 MiB |
| Processes | 1 | 7 |
| CPU while idle | 0.0 % | 6.6 % (median) |
| Program size | 76 MB | 368 MB |

## Built to stay out of your game’s way

Irori is written in Rust with GPUI and renders directly on your graphics card with no Electron or embedded web view in the main window. The optional `irori-sign-in` helper runs only while you sign in to a store and exits right after.

In shipped 1.6.0 release builds, Irori enables `mimalloc` with transparent huge pages (THP) disabled, caps background worker pools, builds with `fat` LTO and `opt-level = "s"` defaults (keeping rendering, decompression and download hot paths at full speed), compresses embedded locales with zstd and trims unused dependency features. That cuts the stripped Linux binary from `200.5 MiB` down to `92.4 MiB` (`-53.9%`, with crash backtraces kept enabled) and cuts real-library open-window memory by `59.3%` (`424.8 MiB` to `172.9 MiB`).

Irori 1.6.0 cuts cross-OS RAM, GPU and CPU usage further:

- Bounded `LruImageCache` instances cover the shell, dialogs, Mod Store, Art Picker, News feeds and remote Markdown images, right-sizing image decodes and dropping GPU textures immediately when panels or media players reset.
- Volatile UI caches (Deals, Steam store details, kept game panels) clear on tray hide while a coordinated single-flight sweep drains `mimalloc` thread-local heaps across idle GPUI background workers, the main thread and Tokio blocking pools.
- The Recomp catalog loads lazily on demand, startup library rebuild storms are eliminated, store caches deduplicate and stream JSON cleanly, linked GOG DLCs sort deterministically, HTTP clients are shared, and global `MANGOHUD` is isolated from Irori itself while preserving child inheritance for games.

## Releases your GPU in the tray on Linux and Windows

When all Irori windows close to the system tray on Linux (Wayland and X11) or Windows, Irori tears down its Vulkan or D3D11 GPU context completely and releases path textures on minimize. That stops background driver wakeups and lets discrete GPUs such as NVIDIA Optimus drop into low-power sleep states until you reopen the window.

## Virtualized grids and event-driven wakeups

Cover art decodes once into disk thumbnails inside a bounded GPU cache, with at most two images decoded simultaneously. Every long grid and list (including Library, Mod Store, Art Picker, Gaming News and Releases) is virtualized so only on-screen rows exist, and filtered views rebuild only when inputs change.

Process watching uses event-driven OS primitives (`pidfd_open` and `poll` on Linux), file watchers track third-party launchers without polling, cached network monitors avoid repeated probes, and vendored `gilrs` controller threads sleep on idle across Linux, macOS and Windows.

## Hardened architecture and zero telemetry

Across Irori’s workspace, first-party crates enforce `unsafe_code = "forbid"` by default (scoping unsafe blocks strictly to platform and FFI crates), bare `.unwrap()` is denied in production code, parser paths run under `cargo-fuzz` harnesses, and tagged releases ship with an attached SBOM.

Irori sends zero telemetry, analytics or remote crash reports, and supports live switching across all 19 interface languages without restarting.

---
title: Fast, light and quiet
seoTitle: 'A lightweight native Rust game launcher: 122 MiB empty, no Electron'
description: 'One native Rust GPU process: 122.4 MiB empty, 147.7 MiB with 1,000 games, mimalloc by default, and Linux Vulkan GPU context release when closed to tray.'
tag: Performance
summary: 'One native Rust GPU process: 122.4 MiB empty, 147.7 MiB with 1,000 games, mimalloc, and tray GPU release on Linux.'
icon: gauge
screen: library-list
order: 15
updated: 2026-12-03
related: [library, bigpicture, downloads]
highlights:
  - title: One native Rust process
    body: Rendered directly on your GPU with GPUI, with zero Chromium or Electron browser processes inside the window.
  - title: Linux tray GPU release
    body: Closing all windows to tray on Linux releases the Vulkan GPU context so discrete GPUs sleep cleanly.
  - title: mimalloc and flat memory
    body: Shipped release builds enable mimalloc and fat LTO by default, returning unused heap pages after refreshes.
  - title: Event-driven idle loop
    body: Uses pidfd_open and poll on Linux plus a blocking controller thread so idle CPU stays near 0.02 %.
  - title: Bounded art and virtual grids
    body: Covers decode once to disk thumbnails inside a bounded GPU cache, and only visible rows exist in memory.
  - title: Memory-safe by default
    body: 42 of 48 first-party crates forbid unsafe Rust code, paired with fuzz harnesses and release SBOMs.
---

## The numbers

Measured on Irori 1.1.0 on Linux (CachyOS, KDE Wayland, AMD Radeon RX 9070 XT, Mesa 26.3.1, 108.1 MB binary, `--settle 45 --idle 30` across 2 rounds, host overlays disabled; full method and limits in [docs/BENCHMARKS.md](https://github.com/irori-app/irori/blob/main/docs/BENCHMARKS.md)):

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) | Binary size |
| --- | --- | --- | --- | --- |
| 0 games (synthetic empty) | 122.4 MiB | 1 | 0.02 % | 108.1 MB |
| 300 games (rich synthetic + art) | 146.8 MiB | 1 | 0.00 % | 108.1 MB |
| 1,000 games (rich synthetic + art) | 147.7 MiB | 1 | 0.02 % | 108.1 MB |
| 1,440 games (real multi-store library) | 385.1 MiB | 1 | 0.03 % | 108.1 MB |

Historical 0.2.0 empty-profile baseline (`--settle 45 --idle 30`, Nobara Linux, RX 7900 XTX):

| | Irori 0.2.0 | Heroic Games Launcher 2.22.4 |
| --- | --- | --- |
| Memory | 87.5 MiB | 478.2 MiB |
| Processes | 1 | 7 |
| CPU while idle | 0.0 % | 6.6 % (median) |
| Program size | 76 MB | 368 MB |

## Built to stay out of your game’s way

Irori is written in Rust with GPUI and renders directly on your graphics card with no Electron or embedded web view in the main window. The optional `irori-sign-in` helper runs only while you sign in to a store and exits right after.

In 1.5.0, shipped release builds enable `mimalloc` as the default global allocator, build with `fat` LTO (`codegen-units = 1`) and optimize cold helper crates (D-Bus, SQLite, YAML, XML and tray SVG helpers) for compact code size while keeping rendering, decompression and download hot paths at full speed.

Periodic background library refreshes skip redundant Epic update checks when nothing changed, reuse unchanged `Arc<GameRecord>` entries in memory and return unused heap pages to Linux after finishing.

## Releases your GPU in the tray on Linux

When all Irori windows close to the system tray on Linux (Wayland and X11), Irori tears down its Vulkan GPU context completely. That stops background driver wakeups and lets discrete GPUs such as NVIDIA Optimus drop into low-power sleep states until you reopen the window.

## Virtualized grids and event-driven wakeups

Cover art decodes once into disk thumbnails inside a bounded GPU cache, with at most two images decoded simultaneously. Every long grid and list is virtualized so only on-screen rows exist, and filtered views rebuild only when inputs change.

Process watching uses event-driven OS primitives (`pidfd_open` and `poll` on Linux), file watchers track third-party launchers without polling, and controller input blocks on its own thread until you press a button.

## Hardened architecture and zero telemetry

Across Irori’s workspace, 42 of 48 first-party crates enforce `unsafe_code = "forbid"` (limiting unsafe blocks strictly to the 6 platform and FFI crates), bare `.unwrap()` is denied in production code, parser paths run under `cargo-fuzz` harnesses, and tagged releases ship with an attached SBOM.

Irori sends zero telemetry, analytics or remote crash reports, and supports live switching across all 19 interface languages without restarting.

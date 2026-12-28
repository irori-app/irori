<p align="center">
  <img alt="Irori" src="../assets/brand/irori-glyph.svg" height="56">
</p>

<h1 align="center">Benchmarks</h1>

<p align="center"><b>Measured on real hardware, reproducible on yours.</b></p>

<p align="center">
  <img alt="1 native process" src="https://img.shields.io/badge/processes-1%20native-ff6b2c">
  <img alt="0.00% idle CPU" src="https://img.shields.io/badge/idle%20CPU-0.00%25-ff6b2c">
  <img alt="0 MiB tray VRAM" src="https://img.shields.io/badge/tray%20VRAM-0%20MiB-ff6b2c">
</p>

<p align="center">
  <a href="#irori-165-current"><b>1.6.5 Numbers</b></a> ·
  <a href="#vram-and-runtime-states"><b>VRAM & Tray</b></a> ·
  <a href="#empty-profile-comparison"><b>Comparison</b></a> ·
  <a href="#historical-baselines"><b>History</b></a> ·
  <a href="#method"><b>Method</b></a> ·
  <a href="#limits"><b>Limits</b></a>
</p>

How the performance numbers in [README.md](../README.md) and [irori.app](https://irori.app) were measured, so anyone can verify them.

## Irori 1.6.5 (Current)

Measured on Linux (CachyOS, KDE Plasma Wayland `kwin_wayland --virtual 1920x1080`, AMD Radeon RX 9070 XT `radv`) using the stripped `86.71 MiB` (`90.92 MB`) release binary and [`docs/benchmarks/compare.py`](benchmarks/compare.py) (3 rounds, `--settle 45 --idle 30`, host overlays stripped):

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) | Binary size |
| --- | --- | --- | --- | --- |
| 0 games (synthetic empty) | `112.4 MiB` | `1` | `0.00 %` | `86.7 MiB` |
| 300 games (rich synthetic + art) | `127.6 MiB` | `1` | `0.03 %` | `86.7 MiB` |
| 1,000 games (rich synthetic + art) | `130.9 MiB` | `1` | `0.07 %` | `86.7 MiB` |
| 1,431 games (real multi-store library) | `145.5 MiB` | `1` | `0.23 %` (`0.00 %` settled) | `86.7 MiB` |

> [!NOTE]
> The stripped binary increased from `81.1 MiB` in 1.6.0 to `86.7 MiB` in 1.6.5 because Big Picture bundles zstd-compressed startup splash frames and a 12-cue tactile soundscape. Open-window PSS dropped `-4.1 MiB` empty (`116.5` to `112.4 MiB`) and `-22.8 MiB` on the real multi-store library (`168.3` to `145.5 MiB`).
>
> In 1.6.7 ([#784](https://github.com/irori-app/irori/pull/784)), pre-release optimizations trimmed the plain stripped Linux release binary by `-5.01 MiB` down to `85.64 MiB`, cut `heaptrack` startup peak heap by `-23.6%` (`55.33` to `42.26 MiB`) with `-54.5%` fewer allocations, sped up 1,000-game library search by 3x to 4x (`-68.5%` to `-78.4%` latency) and smart-collection indexing by `-73.9%`, while keeping idle CPU at `0.00%`.

> [!TIP]
> Shipped Linux release builds also apply 3-stage offline temporal LLVM PGO with `rust-lld` startup sorting (`--bp-startup-sort=function`, `--call-graph-profile-sort=cdsort`). In 1.6.0 cold-cache Wayland launches (`POSIX_FADV_DONTNEED`, 10s settle + 15s idle), PGO trimmed PSS further to `95.57 MiB` (empty), `108.24 MiB` (300 games), and `110.67 MiB` (1,000 games), with resident `.text` at `50.0%`.

## VRAM and Runtime States

Five-state runtime measurements from the `1.6.0` reference run on the real `1,416`-game library (XWayland `radv`, `SwapPss = 0.00 MiB`):

| State | Memory / VRAM | Notes |
| --- | --- | --- |
| Active browsing (10 game pages, Settings, all 5 Stores tabs, Downloads) | `198.6 MiB` RAM | Settles to `195.0 MiB` after 60s open idle (`21` threads, `0.000%` CPU) |
| Hidden to system tray | `157.2 MiB` RAM, `0 MiB` VRAM | Releases Vulkan / D3D11 GPU contexts (`17` threads, `0.000%` CPU) |
| Peak `VmHWM` | `245.7 MiB` | `212.0 MiB` before opening the 2,445-entry Recomp catalog |
| Desktop 1080p Grid & post-resize | `78.8 MiB` VRAM | Down `53.9%` / `66.5%` vs. pre-1.6.0 (`170.8 / 234.9 MiB`) |
| Minimized desktop window | `29.5 MiB` VRAM | Down `79.8%` vs. pre-1.6.0 (`145.6 MiB`) |
| Steam Deck (`1280x800`) Game Page | `52.1 MiB` VRAM | Down `31.0%` vs. pre-1.6.0 |

## Empty-Profile Comparison

Empty profile (`--settle 45 --idle 30`). Irori 1.6.5 measured on CachyOS Wayland (RX 9070 XT); Heroic 2.22.4 reference from the Nobara Linux (RX 7900 XTX) run below:

| Metric | Irori 1.6.5 | Heroic 2.22.4 |
| --- | --- | --- |
| Memory PSS (empty profile) | `112.4 MiB` | `478.2 MiB` |
| Processes | `1` | `7` |
| Idle CPU (% of one core) | `0.00 %` | `6.6 %` (median) |
| Program size | `86.7 MiB` (`90.9 MB`) | `368 MB` |

## Measuring game activity

Set `IRORI_ACTIVITY_METRICS=1` on the launcher process and keep the
`irori_activity` tracing target at `info`. The setting is off by default.
Use an isolated test profile and extract only this target from the output.
Other logging targets can contain local paths.

- Compare the same build profile, library, media, resolution and input
  sequence. Alternate the reference and candidate. Keep first runs separate
  from launches with a populated cache.
- Compare cumulative counter differences between `bp_hidden` and `bp_visible`.
  For the desktop, use `window_hidden` and `window_visible`. Count visible
  overlay work separately. `frames` counts Big Picture view renders and
  `shell_frames` counts root shell renders. Neither measures the game's
  frame rate. `decoded_bytes` counts decoded pixels over time.
  The image retention record reports bytes held by the two view caches,
  not process memory or VRAM.
- Correlate the session generation with the snapshot revision and first
  composition on each surface. `first_input` measures receipt of an input.
  Use an external frame or display probe for the actual response.
- Repeat with both optional detectors off and each enabled independently.
  Distinguish full scans from liveness checks while a match exists. Record
  memory and CPU for the launcher and its helpers separately from the game.
  An observation that only duplicates an owned session should wait for
  the owner to release it instead of periodically checking the same PID.
- On Linux, sample `Pss_Anon` and `SwapPss` alongside PSS at 5, 20, 60
  and 300 seconds. Check major faults on restore. Memory pressure can
  push idle pages out of RAM without the launcher freeing those allocations.
  Confirm input, save completion and game frame times on real hardware.

## Historical Baselines

<details>
<summary><b>Irori 1.6.0 (9 December 2026, CachyOS KDE Wayland, RX 9070 XT)</b></summary>

Measured with stripped `81.12 MiB` release binary (`77.77 MiB` on Flatpak and Nix), 3 rounds, `--settle 45 --idle 30`:

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) | Binary size |
| --- | --- | --- | --- | --- |
| 0 games (synthetic empty) | `116.5 MiB` | `1` | `0.00 %` | `81.1 MiB` |
| 300 games (rich synthetic + art) | `132.4 MiB` | `1` | `0.00 %` | `81.1 MiB` |
| 1,000 games (rich synthetic + art) | `136.6 MiB` | `1` | `0.00 %` | `81.1 MiB` |
| 1,416 games (real multi-store library) | `168.3 MiB` (`148.9 MiB` at `1280x800`) | `1` | `0.00 %` | `81.1 MiB` |

</details>

<details>
<summary><b>Irori 1.1.0 (25 November 2026, CachyOS KDE Wayland, RX 9070 XT)</b></summary>

Measured with `/usr/bin/irori` (`108.1 MB`), 2 rounds, `--settle 45 --idle 30`:

| Scenario | Memory PSS (median) | Rounds | Processes | Idle CPU (median) |
| --- | --- | --- | --- | --- |
| 0 games (synthetic empty) | 122.4 MiB | 122.5, 122.2 MiB | 1 | 0.02 % |
| 300 games (rich synthetic + art) | 146.8 MiB | 155.4, 138.1 MiB | 1 | 0.00 % |
| 1,000 games (rich synthetic + art) | 147.7 MiB | 150.3, 145.0 MiB | 1 | 0.02 % |
| 1,440 games (real Focus view) | 385.1 MiB | 336.3, 433.9 MiB | 1 | 0.03 % |

![Empty library benchmark screenshot](benchmarks/bench-0-games.webp)

![300 games benchmark screenshot](benchmarks/bench-300-games.webp)

![1,000 games benchmark screenshot](benchmarks/bench-1000-games.webp)

</details>

<details>
<summary><b>Irori 0.2.0 vs. Heroic 2.22.4 (30 October 2026, Nobara KDE Wayland, RX 7900 XTX)</b></summary>

| Metric | Irori 0.2.0 | Heroic 2.22.4 |
| --- | --- | --- |
| Memory PSS (median of 3 rounds) | 87.5 MiB (87.4 to 92.2 MiB) | 478.2 MiB (472.7 to 483.4 MiB) |
| Processes | 1 | 7 |
| Idle CPU (% of one core) | 0.0, 0.0, 0.0 | 6.6, 0.2, 7.1 |
| Program size | 76 MB | 368 MB (`/usr/lib64/heroic`) |

</details>

## Method

[`benchmarks/compare.py`](benchmarks/compare.py) launches each app in a new session with a throwaway `IRORI_HOME` (or your real profile with `--real-profile`), strips overlay variables (`MANGOHUD`, `ENABLE_VKBASALT`, `OBS_VKCAPTURE`, `GALLIUM_HUD`), settles for `--settle 45`, measures CPU over `--idle 30`, sums process PSS from `/proc/<pid>/smaps_rollup`, and exits.

```bash
# Synthetic suite (0, 300, 1,000 games)
python3 docs/benchmarks/compare.py --irori /usr/bin/irori --irori-only \
  --library-sizes 0,300,1000 --rounds 3 --settle 45 --idle 30 --output results.csv

# Your own profile (aggregate memory and CPU only)
python3 docs/benchmarks/compare.py --irori /usr/bin/irori --irori-only \
  --real-profile --rounds 3 --settle 45 --idle 30 --output real.csv

# Side-by-side comparison when both are installed
python3 docs/benchmarks/compare.py --irori irori --heroic heroic
```

## Limits

- Synthetic 300- and 1,000-game runs measure cold open and virtualized rendering with local art, not continuous scrolling or live store sync.
- `compare.py` measures process RAM (PSS) and CPU only; VRAM figures come from separate five-state GPU measurements.
- Numbers vary across GPUs, drivers, compositors, and window resolutions.

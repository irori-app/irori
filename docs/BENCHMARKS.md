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
  <a href="#limits"><b>Limits</b></a> ·
  <a href="#add-on-comparisons"><b>Add-ons</b></a>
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

## Appearance export

Run `cargo test --locked --profile ci -p irori-packs measure_share -- --ignored --nocapture` on Linux. Set `IRORI_SHARE_FIXTURES` to an empty directory to keep the three illustrations for comparison. The fixture refuses to overwrite previous images. These are medians of three unoptimized runs per case using the same two palettes. Build includes drawing, writing, compression and strict validation. The earlier implementation drew every background pixel and evaluated each ridge per pixel. The second pass fills rows and reuses ridge heights by column.

| Scope | First build (ms) | Refined build (ms) | Isolated import (ms) | Compressed bytes |
| --- | ---: | ---: | ---: | ---: |
| Desktop | 304.9 | 220.6 | 5.9 | 142230 |
| Big Screen | 339.4 | 231.8 | 6.1 | 146614 |
| Both | 332.0 | 247.7 | 7.6 | 187956 |

The prior main had no visual snapshot export. The comparison measures two iterations of the new operation. Both run on demand without a window or GPU. Disk cache, release builds and Steam Deck performance can differ.

## Add-on comparisons

Three isolated comparisons answer different questions. Retain the individual runs when investigating a regression. This Linux x86-64 environment reported an i5-14600K with shared load. Absolute timings depend on the scheduler, compiler profile and OS caches. No Steam Deck, compositor, VRAM, battery, real download or input-to-photon measurement was available.

### Catalog trial

[All 30 runs](benchmarks/preview-linux.csv) compare main at `0dfabcf61aff16c77965f27d21db620062c6c910` with a local integration of the add-on changes through #1165 on that revision. Rust 1.95.0, quick profile with level 2 optimization and debug assertions enabled for GPUI selectors. These numbers predate the optional-build guards and test-only changes. The test sets up a fictional store, waits for the exact library count and opens a verified local catalog in a 1280 × 800 test window.

Five alternating rounds per library size and revision, fresh process and temporary profile each time. Five warm-ups then 30 measured preview/discard cycles per run. Each entry below is the median across rounds of a within-run percentile, in milliseconds, before → after. Nearest rank gives samples 15 and 29 out of 30.

| Games | Click p50 | Click p95 | Draw p50 | Draw p95 | Discard p95 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 8.903 → 9.520 | 10.719 → 12.391 | 2.564 → 2.779 | 2.961 → 4.016 | 15.442 → 18.240 |
| 300 | 8.366 → 8.564 | 9.955 → 10.715 | 2.415 → 2.621 | 2.734 → 3.138 | 12.953 → 15.337 |
| 1000 | 8.985 → 9.664 | 10.221 → 10.954 | 2.569 → 2.789 | 2.911 → 3.442 | 13.925 → 16.065 |

Click includes both simulated mouse events, drained GPUI work, checking the trial state and a forced draw. Draw measures a separate forced frame. Discard includes asynchronous teardown, waiting for the cleared state and a draw. The simulated clock advances six seconds between cycles. The additional controls and recovery work have a measurable cost. In particular, the empty-library discard p95 exceeded 16.7 ms in this run. This operation spans multiple tasks and can take longer than one frame. The harness cannot certify a refresh rate.

| Games | Median process RSS at cycle 30, KiB | File-backed at 30, KiB | Anonymous at cycles 0 / 15 / 30, KiB, before | Anonymous, after |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 45044 → 46640 | 36944 → 37644 | 8020 / 8064 / 8092 | 8860 / 8928 / 8964 |
| 300 | 46824 → 49640 | 37960 → 39920 | 8780 / 8816 / 8864 | 9588 / 9680 / 9728 |
| 1000 | 47384 → 51208 | 36688 → 39684 | 10580 / 10608 / 10656 | 11388 / 11456 / 11524 |

Linux procfs samples include the whole test executable and backend. File-backed pages account for part of the increase. Anonymous memory also grows. All sampled processes had 13 descriptors and zero children at all three checkpoints. In a one-second pause after the final cycle, 29 runs recorded zero CPU ticks. One baseline run with 1000 games recorded one tick. That pause observes the process with the test event loop parked.

#### Reproduce the comparison

In two separate checkouts, use the same [Linux probe](../crates/feature-extensions/src/preview_benchmark_tests.rs). For older checkouts copy it to `crates/feature-extensions/src/` and insert this module before `fn large_localized_catalog` in `catalog_tests.rs` in that directory.

```rust
#[cfg(target_os = "linux")]
#[path = "preview_benchmark_tests.rs"]
mod preview_benchmark;
```

Run this in each checkout with distinct target directories. Keep the two executable paths printed by the last command.

```sh
export CARGO_TARGET_DIR="$PWD/target"
export CARGO_PROFILE_QUICK_DEBUG_ASSERTIONS=true CARGO_PROFILE_QUICK_OPT_LEVEL=2
cargo test --locked --profile quick -p irori-extensions-ui preview_cycle_timings \
  --no-run --message-format=json > artifacts.jsonl
python3 -c 'import json
for line in open("artifacts.jsonl"):
    row = json.loads(line)
    if row.get("executable") and row["target"]["name"] == "irori_extensions_ui":
        print(row["executable"])'
```

From the checkout with the [comparison runner](benchmarks/preview.py), set BEFORE and AFTER to those paths, then run the following. Use a fresh output path. The runner sets HOME, IRORI_HOME and XDG roots to separate temporary folders and checks the test marker and actual game count.

```sh
python3 docs/benchmarks/preview.py "$BEFORE" "$AFTER" results.csv
```

#### Longer memory check

[The extended probe](benchmarks/soak-linux.csv) ran once per candidate library size with 300 extra warm-up cycles and the same final 30 cycles. After the initial five warm-ups, anonymous memory rose by 376, 360 and 368 KiB respectively in the three test processes. At the 120-cycle checkpoint it had reached 9244, 10028 and 11820 KiB for 0, 300 and 1000 games. Every sample through cycle 330 stayed at those levels with 13 descriptors and zero children. This is a bounded observation under synthetic load. Repeat in a fresh disposable account or profile with the current probe for each size.

```sh
IRORI_PREVIEW_SOAK=1 IRORI_SAMPLE_GAMES=300 "$AFTER" preview_cycle_timings \
  --ignored --nocapture --test-threads=1
```

### Inventory

[Raw reads and timings](benchmarks/inventory-linux.csv) compare the original root-path loader at `a472cbed` with the shared inventory in #1119. Five processes per revision using the unoptimized CI profile. Each count starts on a newly populated root with seed and sound packs. The OS page cache stays warm. Each process measures one first call then five repeated calls. Reported warm values are medians of those five per-process medians. Linux syscr counts include counter reads and do not measure physical I/O.

| Packs | First µs | Warm µs | Warm read calls | Warm RSS KiB |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 147 → 129 | 55 → 18 | 4 → 4 | 38368 → 38736 |
| 1 | 212 → 166 | 88 → 20 | 9 → 4 | 40676 → 40120 |
| 10 | 1266 → 459 | 1257 → 24 | 454 → 4 | 41632 → 40696 |
| 100 | 107221 → 2681 | 94642 → 41 | 45004 → 4 | 42608 → 41072 |

Run `cargo test --locked --profile ci -p irori-ui-bigpicture measure_big_screen_inventory -- --ignored --nocapture` in a fresh temporary IRORI_HOME. To instrument the older loader, use the same fixture with the root path in place of the service and omit the new original-side argument. Record the counters before the regression assertions.

### Event routing and real idle deadlines

[Event samples](benchmarks/events-linux.csv) compare dispatch before and after #1128. Five processes per revision register 0, 1, 10 and 100 generated badge providers, then request metadata. The transport uses an in-memory scripted worker. With 100 badges, the median fell from 22940 µs to 1 µs and 100 irrelevant requests and simulated starts fell to zero. Values of 0 µs fall below the timer reporting precision. Reproduce with `cargo test --locked --profile ci -p irori-extensions generated_badges_do_not_receive_metadata -- --nocapture` on a checkout including #1128. The original code fails the final no-calls assertion.

The separate Linux integration test uses real helper processes. It needs a matching host binary in the same profile. Use a disposable profile and check the isolation policy of the test environment separately.

```sh
cargo build --locked --profile ci -p irori-ext-host
cargo test --locked --profile ci -p irori-extensions --test idle -- --ignored --nocapture
```

Registration alone left zero workers and 10 descriptors. Two invocations started two workers with 18 descriptors. At 32 seconds one worker and 14 descriptors remained. At 62 seconds both had exited with 10 descriptors, followed by zero CPU ticks in two seconds. A later invocation restarted a worker. This exercises the actual 30 and 60 second deadlines. OS-level wrapper validation remains separate.

### Follow-up after profiling

The follow-up measurements below use the code and data from #1169 and #1170. Each link pins the samples to the implementation measured.

Palette previews on the built-in desktop and icon set now close on the same event. No archive exists to release, and this path never sets a boot sentinel. Custom assets and full trials still use the worker. Card actions now keep a release key and resolve the complete entry against the retained verified snapshot on demand.

[Isolated change](https://github.com/irori-app/irori/blob/de32d5dcea918ad0548d39d440b78292788143e2/docs/benchmarks/discard-linux.csv) compares the pre-optimization candidate with just the palette discard change, five rounds per case. Median discard p95 in ms moved from 15.552 to 13.167 for 0 games, 17.748 to 14.577 for 300 games and 17.913 to 13.965 for 1000 games.

[Unrestricted CPU comparison](https://github.com/irori-app/irori/blob/de32d5dcea918ad0548d39d440b78292788143e2/docs/benchmarks/revised-linux.csv) measures main at `0dfabcf6` against the revised candidate including both changes. Five rounds showed substantial scheduling variation. In particular, median discard p95 was 13.946 → 25.925 ms with zero games, 26.515 → 11.846 ms with 300 games and 16.750 → 14.137 ms with 1000 games. Keep those samples when evaluating the change. There is no universal wall-clock improvement.

[A second comparison](https://github.com/irori-app/irori/blob/de32d5dcea918ad0548d39d440b78292788143e2/docs/benchmarks/affinity-linux.csv) used the same two executables and harness with seven rounds and the same four logical CPUs for both processes. Choose a valid set on your machine. This limits CPU migration but does not reserve cores.

```sh
taskset -c 0,2,4,6 python3 docs/benchmarks/preview.py "$BEFORE" "$AFTER" affinity.csv --rounds 7
```

| Games | Click p95 ms | Draw p95 ms | Discard p95 ms | Anonymous KiB at cycle 30 | Process RSS KiB at cycle 30 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 4.626 → 4.899 | 1.337 → 1.453 | 6.196 → 5.159 | 8096 → 8908 | 44856 → 47904 |
| 300 | 4.634 → 4.845 | 1.336 → 1.453 | 6.211 → 5.085 | 8864 → 9656 | 45424 → 49284 |
| 1000 | 4.656 → 4.830 | 1.338 → 1.416 | 6.248 → 5.062 | 10652 → 11512 | 47644 → 50628 |

On this CPU set closing the palette took less time across all three sizes. Opening and drawing still cost more than on main, and anonymous memory increased by 792 to 860 KiB. All 42 processes kept 13 descriptors and zero children at each checkpoint. One candidate pause with 1000 games recorded a single CPU tick, the other 41 pauses recorded zero. Check longer idle traces and physical-device frame pacing before setting release budgets.

#### Archive to palette handoff

The signed-archive regression `switching_an_archive_to_a_palette_retires_files_off_the_window_thread` starts a real trial in a temporary profile. It rejects a revoked replacement, verifies the previous directory still exists, switches to an allowed palette and checks cleanup thread identity, removal and rollback. This exercises a different path from the color-only timings.

[Seven further alternating rounds](https://github.com/irori-app/irori/blob/0169320ff2e9deb9bed393982b256ee7d7c1c60c/docs/benchmarks/handoff-linux.csv) repeat the pinned comparison with the production handoff change included. They measure ordinary palette use, where there is no archive, against the same main binary. CPU set and procedure are unchanged.

| Games | Click p95 ms | Draw p95 ms | Discard p95 ms | Anonymous KiB at 30 | Process RSS KiB at 30 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 4.683 → 4.780 | 1.353 → 1.421 | 6.227 → 5.069 | 8092 → 8984 | 44444 → 50400 |
| 300 | 4.665 → 4.804 | 1.343 → 1.413 | 6.239 → 5.066 | 8848 → 9676 | 47000 → 52052 |
| 1000 | 4.674 → 4.843 | 1.344 → 1.435 | 6.242 → 5.122 | 10644 → 11516 | 48028 → 53660 |

All 42 pauses recorded zero CPU ticks. Every checkpoint observed 13 descriptors and no children. Draw and click time still exceed the original baseline. File-backed pages contributed most of the additional RSS of the larger test executable. The test does not estimate the installed application's graphics memory.

#### Desktop surface and palette integration

[Raw measurements](benchmarks/surfaces-linux.csv) repeat the same seven alternating rounds against `0dfabcf6` with the game accent, palette reuse, cover edge and panel changes in the combined application tree. Both harnesses used the optimized quick profile at level 2, debug assertions, and CPUs 0, 2, 4 and 6. Each process uses five warmups and thirty measured cycles. This probes color previews in the catalog. It does not exercise game art downloads or measure GPU time. The later split button helper extraction affects only the game page.

| Games | Click p95 ms | Draw p95 ms | Discard p95 ms | Anonymous KiB at 30 | Process RSS KiB at 30 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 4.661 → 4.874 | 1.345 → 1.437 | 6.256 → 5.204 | 8088 → 8996 | 46812 → 50312 |
| 300 | 4.710 → 4.814 | 1.348 → 1.421 | 6.244 → 5.121 | 8864 → 9732 | 48064 → 51680 |
| 1000 | 4.694 → 4.831 | 1.352 → 1.430 | 6.273 → 5.129 | 10624 → 11504 | 49888 → 53308 |

Median discard improved for all sizes. Median click and draw still cost more, with 868 to 908 KiB of additional anonymous memory after thirty cycles. The candidate at zero games recorded one CPU tick during its sixth one-second pause. The remaining 41 pauses recorded zero. Every checkpoint reported 13 descriptors and zero children. These are Linux test-process figures. Repeat on the handheld before drawing conclusions about battery, display latency or VRAM.

#### Big Screen keyboard and footer

[Raw timings](benchmarks/keyboard-linux.csv) cover the same integrated Linux
checkout immediately before and after enabling the optional key and glass
colors. The change also keeps the Back hint inside a narrow window.
The table uses the isolated run after the builds and tests finished.

| Width | Palette | Median CPU draw ms | Draw p95 ms |
| ---: | --- | ---: | ---: |
| 960 | stock | 6.737 → 6.911 | 7.054 → 7.281 |
| 960 | dark | 6.530 → 6.980 | 6.817 → 7.788 |
| 1280 | stock | 6.989 → 7.213 | 7.668 → 7.663 |
| 1280 | dark | 6.953 → 7.289 | 7.246 → 7.469 |

Run the `open_at_size` Big Screen harness with the CI profile and a headless
WGPU window. The reference host used an i5-14600K, SwiftShader, DejaVu Sans,
2× backing scale and affinity to logical CPUs 2 to 5. Set Portuguese, 150%
Big Screen scale and reduced motion. Use 960 × 600 and 1280 × 800 windows
with the standard three fictional games. Mount a local Big Screen manifest
with Shelves, compact density and this seed.

```json
{"background":"#181219","surface":"#422748","foreground":"#FFF6FF","accent":"#FA9B58"}
```

Open the library keyboard. First omit both overrides (`stock`), then reopen
with `"osk_key":"#054452","glass_opacity":0.2` in `bigpicture` (`dark`).
For each case, advance the test clock four times by 100 ms with a draw each
time. Warm up with ten more draws. Time 75 consecutive window refresh and
draw calls with a monotonic clock. Sort durations in microseconds. Record
the 38th and 72nd values. Use a fresh process per width and revision.
Alternate which revision starts each of seven rounds. Report the median
of the seven per-process statistics.

The initial series used the first rendering patch. The busy series repeated
the test during compilation after separating palette helpers and the hint
bar. Concurrent work amplified scheduling noise. Use the isolated series
for comparison and retain the other rows to expose that variability.
Durations include time waiting for CPU and exclude screen presentation.
They cannot establish hardware input latency, battery use or frame pacing.

### Big Screen focus colors

Use the Linux CI profile on the same host as the keyboard run. This probe
times CPU work when resolving one palette, excluding file reads and paint.
Start with the Aurora example, replace its Big Screen block with the default
and use the `ember_seed()` fixture. Set the highlight to each value below.
Call `ResolvedBpPack::from_manifest` with `base_dark_colors()`, default
preferences and overrides, dark system mode and no game art. Reuse the inputs,
pass the manifest and result through `std::hint::black_box` and warm up 200
times. Divide elapsed nanoseconds over another 4,000 calls by 4,000.
Alternate the two binaries for seven rounds, reversing order each round.

| Highlight | Before, median ns | After, median ns |
| --- | ---: | ---: |
| Inherited | 31,846 | 31,656 |
| `#5AEED5` | 31,743 | 32,102 |
| `#141016` | 39,529 | 44,814 |

The dark color needs additional contrast correction against the final panels.
These are medians of per-round averages on a development machine. They do
not measure frame time, display latency or battery consumption.

| Round | Inherit before | After | Teal before | After | Dark before | After |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 31696 | 31701 | 31898 | 32102 | 39627 | 44737 |
| 2 | 32264 | 31491 | 31695 | 32151 | 39477 | 44814 |
| 3 | 31843 | 33088 | 31679 | 32114 | 39561 | 44826 |
| 4 | 33609 | 31661 | 31794 | 32008 | 39529 | 44728 |
| 5 | 31683 | 31549 | 31653 | 32216 | 39520 | 44841 |
| 6 | 31846 | 31656 | 31743 | 32059 | 40128 | 44759 |
| 7 | 32365 | 31379 | 31786 | 32011 | 39422 | 44826 |

### External palette compatibility

Use a fresh service for each trial with 100 already extracted local packs.
Each has a single Desktop target. Compare 100 v1 external palettes to a
control of 100 v2 inline seeds with the same colors. In each pass select
each ID with `PackSlotKind::Primary.set`, then call
`PackComposition::saved(&service, &slots).get(PackSlotKind::Desktop)`.
Count the resolved seeds. Record elapsed time with `Instant` and `syscr` in
`/proc/self/io` outside the timer. Run three consecutive passes per process
and alternate the two binaries over seven trials. Linux CI profile,
unoptimized, shared host. Cold means an empty application cache.
The kernel file cache was not flushed.

| 100 IDs | Cold median ms | Second warm pass ms | Cold read calls | Warm read calls | Palettes applied |
| --- | ---: | ---: | ---: | ---: | ---: |
| External before | 3.653 | 0.204 | 504 | 4 | 0 |
| External after | 6.261 | 0.251 | 904 | 4 | 100 |
| Inline before | 5.139 | 0.245 | 504 | 4 | 100 |
| Inline after | 5.679 | 0.221 | 504 | 4 | 100 |

[Raw trials](benchmarks/external-palettes-linux.csv) include the first warm
pass and the probe's four read calls. Opening a v1 palette incurs its first
file read on demand. Revisiting all 100 IDs in the same revision causes
no additional file reads. Timing differences on the shared host include
compiler contention. Avoid using them as absolute performance targets.

The Big Screen check uses the Dock layout, square covers, an amber accent
and a teal highlight. Compare the [previous fallback](benchmarks/palette-pre.webp)
with the [external palette](benchmarks/palette-post.webp). At 960 × 600 and
1280 × 800, both text scales (100 and 150 percent) matched the inline v2
palette pixel for pixel below the clock. Removing the file reference
restored the fallback. The fixtures contain fictional games.

### On-demand installed preview

Install a theme that declares a local screenshot, then open its details.
Compare the same Solstice fixture [before](benchmarks/preview-pre.webp)
and [after](benchmarks/preview-post.webp) at 1280 × 800. Both images show
the same library, locale and display scale. Also check 960 × 600 with longer
German labels in light mode and 1920 × 1080 in dark mode. On Linux the
software renderer kept both actions visible at all three sizes. The
declared image reserves ten rem while loading. The fallback keeps the color
sample when the image is unavailable or safe mode is active.

There is no per-card thumbnail decode. Only opening an installed detail
sheet schedules the read. An inventory revision invalidates the result.
Closing the sheet releases its window image. The normalized image is at
most 768 × 432, or 1,327,104 bytes of RGBA pixels before renderer overhead.
Decoder and GPU memory are separate costs.

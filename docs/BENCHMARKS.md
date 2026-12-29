<p align="center">
  <img alt="Irori" src="../assets/brand/irori-glyph.svg" height="56">
</p>

<h1 align="center">Benchmarks</h1>

<p align="center"><b>Measured on real hardware, reproducible on yours.</b></p>

<p align="center">
  <a href="#library-search"><b>Search</b></a> ·
  <a href="#linux-optimization-results"><b>Linux</b></a> ·
  <a href="#irori-165"><b>1.6.5 Numbers</b></a> ·
  <a href="#vram-and-runtime-states"><b>VRAM & Tray</b></a> ·
  <a href="#empty-profile-comparison"><b>Comparison</b></a> ·
  <a href="#historical-baselines"><b>History</b></a> ·
  <a href="#method"><b>Method</b></a> ·
  <a href="#limits"><b>Limits</b></a>
</p>

How the performance numbers in [README.md](../README.md) and [irori.app](https://irori.app) were measured, so anyone can verify them.

## Library search

How long does it take Irori to check a query against 1,000 games? The [library benchmark](../crates/services/benches/library_index.rs) builds a synthetic collection from five stores. It times scoring every entry against an existing search index. Drawing the results, typing and loading artwork are outside the timer.

| Task | Median | Range across runs |
| --- | ---: | ---: |
| Prefix query (`shadow ody`) | 149.11 µs | 112.20 to 164.80 µs |
| Developer query (`supergiant`) | 192.46 µs | 192.06 to 274.07 µs |
| Fuzzy query (`shdwo`) | 310.86 µs | 309.36 to 457.39 µs |
| Build the search index | 1,096.06 µs | 909.98 to 1,429.25 µs |
| Build the Smart Collection index | 246.23 µs | 164.46 to 289.14 µs |

We tested [`cc962ea8`](https://github.com/irori-app/irori/commit/cc962ea8413fb3b60a91ef37ed1803d4f5ce3dc1) on Linux x86-64, Intel Core i5-14600K and Rust 1.95.0. Each value is the median of three Criterion run medians. The build used the optimized `quick` profile. Index construction and query scoring are separate measurements. Other builds ran on the same host, so the ranges include variation from shared system load.

To repeat the test from the repository root, choose an available CPU in place of `6` and run the following commands.

```bash
cargo bench --locked --profile quick -p irori-services --bench library_index --no-run
for run in 1 2 3; do
  CRITERION_HOME="$PWD/target/search-$run" taskset -c 6 cargo bench --locked \
    --profile quick -p irori-services --bench library_index -- \
    'search_index_score_1000|search_index_build/1000|category_index_build_1000' \
    --sample-size 40 --measurement-time 2 --warm-up-time 1 --nresamples 20000 --noplot
done
```

Use `median.point_estimate` in each run's `new/estimates.json`. Criterion stores durations in nanoseconds.

### Memory used by library data

A separate Linux test on the same revision measured how much anonymous memory the game records and the search index add. These figures exclude the rest of the running app, including the window and cover art.

| Synthetic games | Library snapshot | Additional search index |
| --- | ---: | ---: |
| 300 | 0.73 MiB | 0.23 MiB |
| 1,000 | 2.46 MiB | 0.78 MiB |

The test used the same synthetic games as the search benchmark and the system allocator. In a fresh process, read `Pss_Anon` from `/proc/self/smaps_rollup` before creating any snapshots, after constructing independent [library snapshots](../crates/services/src/library.rs) and after calling `search()` once on each. Divide each increase by the number of snapshots. The table reports the median of nine values per library size, using 8, 16 and 32 copies in three runs each.

## Linux optimization results

The release builds in [#1104](https://github.com/irori-app/irori/pull/1104) were tested on Linux x86-64 with an Intel Core i5-14600K. Each value is the median of three runs. Compare the two columns within this test. The separate library test above uses a different build profile.

| Measurement | Before (`ab8a6939`) | After (`42b8e790` with DT_RELR) |
| --- | ---: | ---: |
| Score a prefix query over 1,000 games | 781.42 µs | 104.21 µs |
| Idle wakeups per second across four Xvfb scenarios | 4.26 to 4.27 | 0.27 |
| Combined size of Irori, the extension host and the sign-in helper | 109.33 MiB | 95.19 MiB |
| Process memory (PSS), 1,000 games in Grid view | 277.98 MiB | 279.18 MiB |

Idle CPU rounded to 0.0% in both builds. The 93.7% reduction measures how often the process woke up. Without DT_RELR, the three executables together saved 9.86 MiB.

## Irori 1.6.5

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

### Linux game session with the launcher still mapped

Test Desktop and Big Picture separately. Record the launcher's
`drm-memory-vram` once per distinct `drm-client-id` in its own
`/proc/<pid>/fdinfo`. Keep the game, compositor and overlay separate.
Compare identical profiles and window sizes before and after the change.

1. Start a native game from Irori, then repeat with an externally started
   Windows game under Proton. Check that activity reaches playing, the
   launcher loses focus and its window stays mapped.
2. Expect `game_surface_trim` after two quiet seconds. Let a Big Picture
   clock update cross a minute boundary. A redraw may recreate the surface,
   which should be released again once quiet. A quick focus switch should
   cancel a pending trim.
3. Return during gameplay and check the first presentation, Ctrl+K or
   Big Picture navigation, then switch back. Repeat after hiding and
   restoring the window, and after exiting the game without a focus event.
   Check that no scene is blank, the game session is released once and
   the launcher still responds. Record the compositor and graphics driver.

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
- Add IRORI_ACTIVITY_TRACE=1 to the activity counters for targeted debugging.
  It records the originating window and visibility epoch for shell renders,
  the cache generation and source window for decode requests and completions,
  and separate speculative starts. Disable this extra trace for comparisons.
  Count a new request separately from a decode already in flight. Exercise
  Ctrl+K both immediately on focus and after 700 ms. The palette_open marker
  measures event handling, not the first visible pixel.
- Correlate the session generation with the snapshot revision and first
  composition on each surface. `first_input` measures receipt of an input.
  Use an external frame or display probe for the actual response.
- Use a profile with both detection keys absent, then set both
  `iroriObserveSteam` and `iroriObservePrograms` to false for the baseline.
  Test each source independently. Verify that a library without eligible
  installations triggers neither process scans nor Steam log reads.
  Distinguish full scans from liveness checks while a match exists. Record
  memory and CPU for the launcher and its helpers separately from the game.
  An observation that only duplicates an owned session should wait for
  the owner to release it instead of periodically checking the same PID.
- Launch a second indexed executable that never creates a window and keep
  the launcher's focus unchanged. Check both Desktop and Big Picture. Record
  the time from process creation to observation, then verify release. An
  ordinary file open, an excluded title and disabled detection must never
  create a session. Repeat after replacing the watched file and with more
  than 512 eligible files to exercise incomplete coverage.
- Compare identical Linux builds and window sizes. Record the linker and
  ELF RELR status. Native GNU/Linux quick builds can pack relocations on
  glibc 2.36 or newer. Measure visible and hidden PSS separately. Verify
  clipped vector graphics after moving and resizing the window.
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

For offline theme, icon, audio and badge tests, see [Offline add-on profiles](#offline-add-on-profiles).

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

## Offline add-on profiles

Build the desktop binary, then prepare a new directory for each revision and game count. The command below runs without signing in. It uses the same synthetic sideload art and metadata as the PGO driver. The Linux CI packaging job runs the small fixture whenever it builds the desktop executable.

```sh
cargo build --locked --profile ci -p irori
python3 scripts/extension_profiles.py --bin target/ci/irori --games 300 --measure-list --output target/addons-300
```

Omit `--output` for a temporary run that cleans up automatically. The generator refuses an existing directory. Keep saved output local. Game artwork and the launch descriptions contain absolute paths. Use the same revision of the fixture script with both binaries. Record the result of `git rev-parse HEAD` in each checkout before building.

### Choose a profile

Use the environment and arguments in `launch.json` for the selected profile. Quit any running Irori process first, including the tray. Local store discovery uses the operating system home as well as `IRORI_HOME`. Linux examples must set both and the XDG paths from the launch description. Do not point the generator at an existing Irori installation.

| Profile | Expected result |
| --- | --- |
| clean | Offline library with no add-ons or saved pack choices |
| old | Warm v1 Ember pack selected through the older emberUi settings key |
| conflict | Ember as primary, cool Ocean desktop, double-arrow Play icon and short click from separate packs |
| safe | The same choices as conflict, launched with `--safe-mode`. Built-in visuals and no extension processes. Restart without the flag to check that choices survived. |

On Linux, launch the conflict case from the repository root as follows.

```sh
python3 - <<'PY'
from pathlib import Path
import json, os, subprocess
spec = json.loads(Path("target/addons-300/launch.json").read_text())["conflict"]
subprocess.run(["target/ci/irori", *spec["args"]], env={**os.environ, **spec["env"]}, check=True)
PY
```

### Check the same changes on both revisions

1. In clean profiles, import Ocean from its folder and from its ZIP in separate runs. Confirm the same colors and ID. Try importing the duplicate and check that the first install survives.
2. Import the legacy TV JSON. Compare its colors with the converted copy. Hash the source before and after. The original must stay intact.
3. In the conflict profile, switch between two previews. Compare the original, discard and restart. Verify the pinned Play icon, sound and restored keyboard or controller focus. Repeat with Keep, with a window close and with an interrupted download using the local test catalog.
4. Review the generated badge ZIP. The generator packages and validates the extension without executing it or approving permissions. Use only a test profile for a separate consent and activation run.

### Record results

For each of 0, 300 and 1000 games, alternate the two builds across at least five rounds on the same machine. Keep power mode, compositor, resolution, scaling and graphics backend fixed. Record cold and warm samples separately and report the median of the per-round medians. Use fresh profile directories for cold starts and explain whether the OS page cache was flushed.

On Linux, `--measure-list` times one initial and five subsequent invocations per profile. Every returned game ID must match the synthetic input. The script refuses results when other games appear. The resulting `list.json` is a CLI control for process startup and catalog enumeration. It excludes GPUI, preview rendering and safe-mode recovery. Use the pack runtime benchmark for inventory reads, and measure actual input latency separately.

For the GUI pass, save matched screenshots before and after. Record device, OS, theme, text scaling, input method, motion and transparency settings. Include 960x600, 1280x800, 1920x1080, 21:9 and 32:9. Measure frame and input-to-first-visible-change p95, plus RSS, GPU memory, open files and child processes before and after 30 preview cycles. Use `scripts/idle_cost.py` for the separate Linux idle pass. Mark unavailable hardware or counters as untested.

## Limits

- Synthetic 300- and 1,000-game runs measure cold open and virtualized rendering with local art, not continuous scrolling or live store sync.
- `compare.py` measures process RAM (PSS) and CPU only; VRAM figures come from separate five-state GPU measurements.
- Numbers vary across GPUs, drivers, compositors, and window resolutions.

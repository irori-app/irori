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

The README graphic uses the release builds tested in [#1104](https://github.com/irori-app/irori/pull/1104). These are medians of three runs on Linux x86-64 with an Intel Core i5-14600K. Compare the two columns within this test. The separate library test above uses a different build profile.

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

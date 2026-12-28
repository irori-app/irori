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

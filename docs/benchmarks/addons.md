# Add-on comparisons

Three isolated comparisons answer different questions. Retain the individual runs when investigating a regression. This Linux x86-64 environment reported an i5-14600K with shared load. Absolute timings depend on the scheduler, compiler profile and OS caches. No Steam Deck, compositor, VRAM, battery, real download or input-to-photon measurement was available.

## Catalog trial

[All 30 runs](preview-linux.csv) compare main at `0dfabcf61aff16c77965f27d21db620062c6c910` with a local integration of the add-on changes through #1165 on that revision. Rust 1.95.0, quick profile with level 2 optimization and debug assertions enabled for GPUI selectors. These numbers predate the optional-build guards and test-only changes. The test sets up a fictional store, waits for the exact library count and opens a verified local catalog in a 1280 × 800 test window.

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

### Reproduce the comparison

In two separate checkouts, use the same [Linux probe](../../crates/feature-extensions/src/preview_benchmark_tests.rs). For older checkouts copy it to `crates/feature-extensions/src/` and insert this module before `fn large_localized_catalog` in `catalog_tests.rs` in that directory.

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

From the checkout with the [comparison runner](preview.py), set BEFORE and AFTER to those paths, then run the following. Use a fresh output path. The runner sets HOME, IRORI_HOME and XDG roots to separate temporary folders and checks the test marker and actual game count.

```sh
python3 docs/benchmarks/preview.py "$BEFORE" "$AFTER" results.csv
```

### Longer memory check

[The extended probe](soak-linux.csv) ran once per candidate library size with 300 extra warm-up cycles and the same final 30 cycles. After the initial five warm-ups, anonymous memory rose by 376, 360 and 368 KiB respectively in the three test processes. At the 120-cycle checkpoint it had reached 9244, 10028 and 11820 KiB for 0, 300 and 1000 games. Every sample through cycle 330 stayed at those levels with 13 descriptors and zero children. This is a bounded observation under synthetic load. Repeat in a fresh disposable account or profile with the current probe for each size.

```sh
IRORI_PREVIEW_SOAK=1 IRORI_SAMPLE_GAMES=300 "$AFTER" preview_cycle_timings \
  --ignored --nocapture --test-threads=1
```

## Inventory

[Raw reads and timings](inventory-linux.csv) compare the original root-path loader at `a472cbed` with the shared inventory in #1119. Five processes per revision using the unoptimized CI profile. Each count starts on a newly populated root with seed and sound packs. The OS page cache stays warm. Each process measures one first call then five repeated calls. Reported warm values are medians of those five per-process medians. Linux syscr counts include counter reads and do not measure physical I/O.

| Packs | First µs | Warm µs | Warm read calls | Warm RSS KiB |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 147 → 129 | 55 → 18 | 4 → 4 | 38368 → 38736 |
| 1 | 212 → 166 | 88 → 20 | 9 → 4 | 40676 → 40120 |
| 10 | 1266 → 459 | 1257 → 24 | 454 → 4 | 41632 → 40696 |
| 100 | 107221 → 2681 | 94642 → 41 | 45004 → 4 | 42608 → 41072 |

Run `cargo test --locked --profile ci -p irori-ui-bigpicture measure_big_screen_inventory -- --ignored --nocapture` in a fresh temporary IRORI_HOME. To instrument the older loader, use the same fixture with the root path in place of the service and omit the new original-side argument. Record the counters before the regression assertions.

## Event routing and real idle deadlines

[Event samples](events-linux.csv) compare dispatch before and after #1128. Five processes per revision register 0, 1, 10 and 100 generated badge providers, then request metadata. The transport uses an in-memory scripted worker. With 100 badges, the median fell from 22940 µs to 1 µs and 100 irrelevant requests and simulated starts fell to zero. Values of 0 µs fall below the timer reporting precision. Reproduce with `cargo test --locked --profile ci -p irori-extensions generated_badges_do_not_receive_metadata -- --nocapture` on a checkout including #1128. The original code fails the final no-calls assertion.

The separate Linux integration test uses real helper processes. It needs a matching host binary in the same profile. Use a disposable profile and check the isolation policy of the test environment separately.

```sh
cargo build --locked --profile ci -p irori-ext-host
cargo test --locked --profile ci -p irori-extensions --test idle -- --ignored --nocapture
```

Registration alone left zero workers and 10 descriptors. Two invocations started two workers with 18 descriptors. At 32 seconds one worker and 14 descriptors remained. At 62 seconds both had exited with 10 descriptors, followed by zero CPU ticks in two seconds. A later invocation restarted a worker. This exercises the actual 30 and 60 second deadlines. OS-level wrapper validation remains separate.

## Follow-up after profiling

Palette previews on the built-in desktop and icon set now close on the same event. No archive exists to release, and this path never sets a boot sentinel. Custom assets and full trials still use the worker. Card actions now keep a release key and resolve the complete entry against the retained verified snapshot on demand.

[Isolated change](discard-linux.csv) compares the pre-optimization candidate with just the palette discard change, five rounds per case. Median discard p95 in ms moved from 15.552 to 13.167 for 0 games, 17.748 to 14.577 for 300 games and 17.913 to 13.965 for 1000 games.

[Unrestricted CPU comparison](revised-linux.csv) measures main at `0dfabcf6` against the revised candidate including both changes. Five rounds showed substantial scheduling variation. In particular, median discard p95 was 13.946 → 25.925 ms with zero games, 26.515 → 11.846 ms with 300 games and 16.750 → 14.137 ms with 1000 games. Keep those samples when evaluating the change. There is no universal wall-clock improvement.

[A second comparison](affinity-linux.csv) used the same two executables and harness with seven rounds and the same four logical CPUs for both processes. Choose a valid set on your machine. This limits CPU migration but does not reserve cores.

```sh
taskset -c 0,2,4,6 python3 docs/benchmarks/preview.py "$BEFORE" "$AFTER" affinity.csv --rounds 7
```

| Games | Click p95 ms | Draw p95 ms | Discard p95 ms | Anonymous KiB at cycle 30 | Process RSS KiB at cycle 30 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 4.626 → 4.899 | 1.337 → 1.453 | 6.196 → 5.159 | 8096 → 8908 | 44856 → 47904 |
| 300 | 4.634 → 4.845 | 1.336 → 1.453 | 6.211 → 5.085 | 8864 → 9656 | 45424 → 49284 |
| 1000 | 4.656 → 4.830 | 1.338 → 1.416 | 6.248 → 5.062 | 10652 → 11512 | 47644 → 50628 |

On this CPU set closing the palette took less time across all three sizes. Opening and drawing still cost more than on main, and anonymous memory increased by 792–860 KiB. All 42 processes kept 13 descriptors and zero children at each checkpoint. One candidate pause with 1000 games recorded a single CPU tick, the other 41 pauses recorded zero. Check longer idle traces and physical-device frame pacing before setting release budgets.

### Archive to palette handoff

The signed-archive regression `switching_an_archive_to_a_palette_retires_files_off_the_window_thread` starts a real trial in a temporary profile. It rejects a revoked replacement, verifies the previous directory still exists, switches to an allowed palette and checks cleanup thread identity, removal and rollback. This exercises a different path from the color-only timings.

[Seven further alternating rounds](handoff-linux.csv) repeat the pinned comparison with the production handoff change included. They measure ordinary palette use, where there is no archive, against the same main binary. CPU set and procedure are unchanged.

| Games | Click p95 ms | Draw p95 ms | Discard p95 ms | Anonymous KiB at 30 | Process RSS KiB at 30 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 4.683 → 4.780 | 1.353 → 1.421 | 6.227 → 5.069 | 8092 → 8984 | 44444 → 50400 |
| 300 | 4.665 → 4.804 | 1.343 → 1.413 | 6.239 → 5.066 | 8848 → 9676 | 47000 → 52052 |
| 1000 | 4.674 → 4.843 | 1.344 → 1.435 | 6.242 → 5.122 | 10644 → 11516 | 48028 → 53660 |

All 42 pauses recorded zero CPU ticks. Every checkpoint observed 13 descriptors and no children. Draw and click time still exceed the original baseline. File-backed pages contributed most of the additional RSS of the larger test executable. The test does not estimate the installed application's graphics memory.

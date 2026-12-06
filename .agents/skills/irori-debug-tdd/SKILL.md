---
name: irori-debug-tdd
description: Diagnose bugs from root cause and fix them with offline Red-Green-Refactor regression tests across Rust crates, GPUI views, stores, and packaging scripts without flaky timing assumptions.
---

# Root-Cause Debugging and Offline Regression TDD

Load this skill whenever fixing a bug, regression, flaky test, or cross-OS CI failure in Irori. It turns the offline testing contract in `AGENTS.md` into a repeatable sequence so fixes prove the cause before changing production code.

## Four-step protocol

### 1. Reproduce and isolate root cause first
- Read the exact failing code path and `docs/GRAPHS.md` before proposing edits. Never apply speculative multi-crate changes hoping the symptom disappears.
- Gather concrete evidence: exact error message, failing test output, `tracing` logs, or minimal input state. Check whether the defect lives in state normalization, async ordering, `#[cfg(target_os = "...")]` gating, UTF-8 handling, or UI rendering.
- If a debugging thread hits repeated dead ends, summarize the verified facts and file paths in five lines and continue from a clean context (see `docs/PROMPTING_PLAYBOOK.md`).

### 2. Red: write a failing offline regression test first
- Add a focused test reproducing the exact bug and run it before editing production code (`cargo test --locked -p <package> --profile ci <test_name>`). Confirm it fails for the expected reason.
- Keep every test 100% offline, hermetically isolated, and cross-platform:
  - Filesystem state: use `tempfile::tempdir()` with `with_paths` / `with_layout` constructors or `Paths::init(Paths::under(tmp))`. Never read or mutate real `$HOME`, real user accounts, or real system keyrings.
  - Cross-OS portability: never rely on POSIX-only host binaries such as `/usr/bin/true` or `/bin/sh` in cross-platform Rust unit tests (they fail Windows CI); test pure helpers directly or use platform-portable fixtures. Gate OS-specific `packaging/test_*.py` cases with `@unittest.skipUnless(sys.platform == "linux", ...)` or `shutil.which`.
  - Domain harnesses: follow `.agents/skills/irori-store-protocol/SKILL.md` (`irori_depot::test_server::TestServer` in `crates/depot/src/test_server.rs`) for HTTP/store suites and `.agents/skills/irori-gpui-ui/SKILL.md` (`#[gpui_kit::test]` under `xvfb-run -a`, following `crates/feature-library/src/ui_tests.rs`) for GPUI views.
  - Parsers and text: when fixing string, HTML, BBCode, archive, or path parsing, include multibyte UTF-8 inputs (Japanese, Cyrillic, accented characters) and add a matching regression case when touching parsers covered by `fuzz/README.md`.

### 3. Green: apply the smallest sound fix
- Fix the root cause with the minimum diff needed and re-run the targeted regression test until it passes.
- Keep production code panic-free (`unwrap_used = "deny"`, zero `.expect()`, zero unchecked `[i]` indexing, and zero raw UTF-8 byte slicing `&s[a..b]` or `split_at` outside `#[cfg(test)]`), non-blocking on the GPUI UI thread, and compliant with crate layering in `docs/ARCHITECTURE.md`.
- Preserve Heroic-compatible settings keys (`crates/core/src/settings.rs`), `fs_guard::ensure_deletable` (`crates/core/src/fs_guard.rs`), and `!game.is_dlc` filtering when touching shared paths.

### 4. Refactor, de-flake, and verify across targets
- Check for shared-state test races: serialize mutations on process-global `Paths::init` files (such as `userdata.json`) with cleanup on `Drop` (see `crates/feature-bigpicture/src/view/tests.rs`), and acquire `lock_tour_test()` in `crates/irori/src/shell.rs` whenever rendering title-bar or tour markers.
- Replace timing guesses (`std::thread::sleep`) with deterministic signals, channels, or synchronous helper unit tests so slow CI runners never flake.
- Audit inactive `#[cfg(target_os = "...")]` and `cfg!(windows)` branches for dead code, unused imports, and Wine prefix vs host Windows isolation.
- Run formatting, clippy, and crate/workspace tests before finishing:
  ```bash
  cargo fmt --all -- --check
  cargo clippy --locked -p <package> --all-targets --profile ci -- -D warnings
  xvfb-run -a cargo test --locked -p <package> --profile ci
  ```

## Anti-rationalization guardrails

| Excuse | Required response |
| --- | --- |
| "It is a tiny one-line fix, so a regression test is overkill." | One-line fixes regress most easily during future refactors. Write the offline failing test first unless the path is strictly unreachable without hardware, and explain any gap honestly in the PR body. |
| "The test only fails intermittently on CI, so I will raise the sleep duration." | Sleeping hides races and slows the suite. Find the shared global state or unsynchronized background worker and serialize or await a deterministic signal. |
| "I can patch the symptom in the UI view instead of the service crate." | Fix the bug at its source layer so Big Picture, CLI/IPC, and desktop views all stay consistent. |
| "An existing test broke after my change, so I will delete or loosen the assertion." | Never weaken or remove a valid test to reach green. Verify whether the old test caught a real regression in your fix. |

## Few-shot examples

<example>
<input>
Task: Fix a bug where `crates/services/src/copies.rs` merges two copies of the same game incorrectly when a store returns an empty install path string.
</input>
<output>
1. Read `crates/services/src/copies.rs` and confirm how install paths are normalized during copy deduplication.
2. Red: add an offline unit test in `crates/services/src/copies.rs` passing `Some("")` alongside a valid installed copy path, run `cargo test --locked -p irori-services --profile ci`, and observe the exact assertion failure.
3. Green: treat empty or whitespace-only install paths as uninstalled in the normalization helper without `.unwrap()`, then re-run `cargo test --locked -p irori-services --profile ci` to confirm the new test and all existing tests pass.
4. Verify: run `cargo fmt --all -- --check` and `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings` since `irori-services` is a shared crate.
</output>
</example>

<example>
<input>
Task: Fix a flaky GPUI test in `crates/feature-bigpicture/src/view/tests.rs` that intermittently fails when run in parallel with other tests mutating `userdata.json`.
</input>
<output>
1. Inspect `crates/feature-bigpicture/src/view/tests.rs` and identify the unguarded write under process-global `Paths::init`.
2. Reproduce under parallel execution with `xvfb-run -a cargo test --locked -p irori-bigpicture --profile ci -- --test-threads=8`.
3. Serialize access to the shared file with a `Mutex` guard and restore or remove the mutated file inside a `Drop` guard so panics cannot poison subsequent tests.
4. Re-run `xvfb-run -a cargo test --locked -p irori-bigpicture --profile ci` multiple times and run `cargo clippy --locked -p irori-bigpicture --all-targets --profile ci -- -D warnings`.
</output>
</example>

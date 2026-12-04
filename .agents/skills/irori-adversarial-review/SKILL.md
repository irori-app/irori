---
name: irori-adversarial-review
description: Run zero-context Elephant/Goldfish spec reviews and five-axis adversarial diff audits on high-risk Irori changes across concurrency, security, cross-OS parity, and Click-and-Play UX before merging.
---

# Adversarial Spec and Diff Review (Elephant / Goldfish)

Load this skill before implementing high-risk designs and before opening or merging non-trivial pull requests in Irori. It complements `.agents/skills/irori-pr-checks/SKILL.md` (mechanical CI gates) and `docs/PROMPTING_PLAYBOOK.md` (Section 6 traps) by separating context-rich authoring from zero-context review.

## When to run this workflow

1. Before coding changes that touch high-risk boundaries: `crates/runtime`, `crates/secrets`, `crates/scripts`, `crates/msixvc`, `crates/core/src/fs_guard.rs`, `crates/irori/src/shell.rs`, store auth/session handling, or GPUI and Tokio lifecycle races.
2. Before opening or approving any PR with stateful UI logic, cross-OS `#[cfg]` branches, lock ordering changes, or multi-crate edits.

## Phase 1: Elephant and Goldfish spec check (before coding)

Split authoring and review into two isolated contexts so unstated assumptions surface before code is written:

1. Elephant (context-rich author): inspect `AGENTS.md`, `docs/GRAPHS.md`, and the target files, then write a concise design note covering scope, touched paths, data flow, failure modes, and offline verification commands. Do not write production code yet.
2. Goldfish (zero-context reviewer): hand only the design note and target file paths to a fresh subagent or clean session with no prior conversation history. Ask it to assume the design has bugs and list every missing edge case, lock or thread-safety hazard, platform mismatch, or silent UX failure.
3. Resolution: address every verified Goldfish finding in the design note (or document why a trade-off is accepted) before editing `.rs` files.

## Phase 2: Five-axis cold diff audit (`git diff origin/main...HEAD`)

Review the full diff from a clean context against five Irori axes, reading surrounding file lines whenever a hunk hides invariants:

### 1. Correctness, error handling, and bounds
- Zero `.unwrap()`, `.expect()`, or unchecked slice indexing (`[i]`) outside `#[cfg(test)]`.
- Actionable `Result`/`Option` errors using `.context(...)` or `.with_context(...)` formatted with `{e:#}`, and `tracing::warn!` on unexpected failures instead of silent `let _ = ...`.
- Explicit timeouts and `MAX_*_BYTES` caps on every HTTP, TCP, or WebSocket read; explicit size caps or TTLs on caches; `Task` and child-process cleanup on `Drop`.
- Callers of `store.games()` filter `!game.is_dlc` when counting, listing, or summing playtime; Epic release logic inspects every `releaseInfo` entry.

### 2. Concurrency and GPUI thread safety
- Zero blocking filesystem, SQLite, keyring, network, or subprocess calls on the GPUI UI thread or inside `Render::render` (route through `irori_ui::run` or `backend.spawn_blocking`).
- Zero `parking_lot` mutex or rwlock guards held across `.await`.
- Dialog and sheet callbacks wrap same-window updates in `cx.defer`; UI models wait for `Event::LibraryUpdated` rather than `Event::LibraryChanged`.
- Event-driven OS primitives (`pidfd_open`, `notify`, async channels) instead of polling loops, preserving 0% idle CPU.

### 3. Security, data safety, and compatibility
- `#![forbid(unsafe_code)]` crates listed in `SECURITY.md` remain unsafe-free; OS-API `unsafe` elsewhere has an accurate `// SAFETY:` comment.
- Every recursive delete calls `fs_guard::ensure_deletable` (`crates/core/src/fs_guard.rs`), and credentials stay strictly inside `crates/secrets/src/lib.rs` with zero tokens or cookies logged.
- Heroic-compatible settings keys in `crates/core/src/settings.rs` (including `enviromentOptions`) are never renamed.
- Any new external domain, helper binary, or path outside `Paths` updates `SECURITY.md` in the same PR.

### 4. Cross-OS parity and CI hygiene
- Every `#[cfg(target_os = "...")]` and `cfg!(windows)` block leaves zero dead code or unused imports on Linux, macOS, and Windows under `-D warnings`.
- Wine and Proton prefix logic never inspects host Windows `SystemRoot` or host registry when `prefix.is_some()`.
- Large async futures stay under `clippy.toml` (`future-size-threshold = 12288`) using `Box::pin(...)` before Windows MSVC hits 16 KiB.
- Every new `#[allow(...)]` has a concrete inline justification comment.

### 5. Click-and-Play UX and visual craft
- Changes pass the 1-Click UX Litmus Test in `AGENTS.md`: safe auto-detected defaults, plain-language errors with a direct 1-click recovery action, expert controls tucked under progressive disclosure.
- Destructive operations, third-party install scripts, and heavy downloads require an explicit 1-click user action and never run silently.
- UI changes honor `docs/UI_CONVENTIONS.md` across `16:9`, `21:9`, `16:10`, `32:9`, and narrow viewports with zero raw hex colors in GPUI code, zero card-in-card cages, and zero decorative static badges.

## Anti-rationalization guardrails

| Excuse | Required response |
| --- | --- |
| "I wrote this diff carefully, so a self-check in the same chat is enough." | Author memory hides unstated assumptions. Run a fresh Goldfish pass on the raw diff or spec before declaring ready. |
| "Clippy and Linux tests passed, so macOS and Windows are fine." | Audit every `#[cfg]` gate, path separator, and `packaging/test_*.py` skip guard by reading the inactive branches directly. |
| "Adding `#[allow(dead_code)]` or skipping an assertion unblocks CI faster." | Never weaken tests or silence warnings to get green. Fix the ownership, cfg boundary, or underlying bug instead. |
| "This edge case is unlikely in practice." | If it can corrupt user data, delete wrong files, panic the UI thread, or lock out a store session, report it as a blocking defect. |

## Output format

Report only verified defects or untested high-risk edge cases, ordered by severity (Critical, High, Medium). Format every finding as:

`file:line: input -> expected -> actual -> root cause`

If no defects are found after inspecting all five axes, state explicitly which files and axes were audited and note any platforms or runtime paths not exercised directly.

## Few-shot examples

<example>
<input>
Task: Run a cold Goldfish diff review on a PR touching `crates/runtime` and `crates/irori/src/shell.rs` before opening it on GitHub.
</input>
<output>
Findings ordered by severity:

1. High: `crates/irori/src/shell.rs`:412: user clicks Confirm in a dialog callback -> window refreshes after backend call without failing -> `WindowHandle::update` returns a re-entrancy error discarded by `let _ =` -> callback called `handle.update` synchronously instead of wrapping it in `cx.defer`.
2. High: `crates/runtime/src/env.rs`:198: macOS build under `cargo clippy --all-targets -- -D warnings` -> clean compilation -> `unused import: std::os::unix::fs::PermissionsExt` -> import sits outside `#[cfg(target_os = "linux")]` while its sole caller is Linux-only.

Checked axes: correctness/bounds, GPUI thread safety, security/fs_guard, cross-OS `#[cfg]` parity, and Click-and-Play UX. Not verified interactively on Windows or macOS hardware.
</output>
</example>

<example>
<input>
Task: Stress-test a design note for adding automatic cleanup of orphaned Wine prefixes in `crates/runtime` before writing Rust code.
</input>
<output>
Goldfish spec review findings before implementation:

1. Critical: automation safety boundary violation -> `AGENTS.md` forbids silent deletion of user prefixes -> the draft runs cleanup automatically on startup -> change to a non-blocking prompt or explicit 1-click "Clean unused prefixes" action listing exact paths and sizes.
2. High: missing delete guard -> recursive prefix removal can follow symlinks or target non-prefix folders -> draft calls `std::fs::remove_dir_all` directly -> route every recursive deletion through `fs_guard::ensure_deletable` (`crates/core/src/fs_guard.rs`) and add an offline `tempfile` regression test covering symlinks and guarded roots.
</output>
</example>

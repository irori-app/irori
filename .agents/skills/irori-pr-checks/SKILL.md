---
name: irori-pr-checks
description: Validate branch naming, PR titles, diff budgets, agent documentation sync, formatting, clippy lints, offline tests, cross-OS cfg gates, and honest PR descriptions before opening or updating a pull request.
---

# Pull Request Verification and Hygiene

Use this skill before committing, pushing, or opening a pull request against `irori-app/irori`.

## Automated verification sequence

Run the checks matching your change from the repository root:

```bash
# 1. Mandatory pre-PR gate: save the PR body from .github/pull_request_template.md,
#    validate branch, title, base, body headings, and Rust diff size BEFORE `gh pr create`
python3 .github/scripts/pr_rules.py \
  --title "<type>(<scope>): <imperative lower-case summary>" \
  --head "<type>/<short-kebab-name>" \
  --base "main" \
  --base-sha "$(git merge-base origin/main HEAD)" \
  --head-sha HEAD \
  --body-file /tmp/pr_body.md
# Only run `gh pr create --body-file /tmp/pr_body.md ...` after step 1 prints `OK`.

# 2. PR rule tests and agent documentation/graph sync
python3 -m unittest discover -s .github/scripts -p "test_*.py"
python3 .github/scripts/check_agent_docs.py

# 3. Packaging scripts and dependency policy (when packaging/, Cargo.toml, Cargo.lock, or deny.toml change)
python3 -m unittest discover -s packaging -p "test_*.py"
cargo deny check

# 4. Rust formatting, workspace clippy guardrails, and offline test suite
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings
xvfb-run -a cargo test --locked --workspace --no-fail-fast --profile ci
```

For fast local manual runs on Linux, build both binaries with the same profile so store sign-in uses the helper window instead of falling back to the browser:

```bash
cargo build --locked --profile quick -p irori -p irori-sign-in
```

## Pre-PR audit rules

- Match branch prefix and Conventional Commit PR title `<type>` (`feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `i18n`, `build`, `ci`, `chore`, `revert`), keep the title at 72 characters or fewer, start the summary in lower case (except leading acronyms like `GOG` or `UI`), and omit trailing periods. Never use agent branch prefixes such as `claude/` or `codex/`.
- Keep pull requests focused and small. `.github/scripts/pr_rules.py` emits a non-blocking advisory warning when a pull request adds more than 1,500 lines across `*.rs` files (and `.github/workflows/pr-large-label.yml` applies the `large-pr` label automatically), and emits a non-blocking warning when any added or modified `.rs` file exceeds 800 lines. Separately, `.github/scripts/check_agent_docs.py` (and `test_check_agent_docs.py`) hard-fails CI if any new non-test `.rs` file exceeds 800 lines, if any legacy file exceeds its line count in `.github/scripts/large_rs_baseline.json`, or if a baseline file drops to 800 lines or fewer without removing its entry from `.github/scripts/large_rs_baseline.json`. Put `#[cfg(test)] mod tests;` in `<module>/tests.rs` early for modules past roughly 300 lines so unit tests never push production files over the ratchet.
- Audit every `#[cfg(target_os = "...")]` and `cfg!(windows)` block so imports, helper functions, and struct fields compile cleanly across Linux, macOS, and Windows without dead-code or unused-import warnings (`-D warnings`). Prefer placing OS-only helper functions inside a dedicated `#[cfg(target_os = "...")]` submodule or grouped block instead of free functions scattered across a cross-platform module so Linux-only helpers cannot trigger dead-code failures on macOS/Windows CI. For Windows-only host checks (such as `SystemRoot` DLL probing), guard them so Wine/Proton prefix scans (`prefix.is_some()`) never read the host Windows environment.
- Watch `clippy::large_futures` on async runtime and service chains: `clippy.toml` sets `future-size-threshold = 12288` so Linux CI catches borderline futures before Windows MSVC exceeds 16 KiB; wrap oversized `.await` calls in `Box::pin(...)`.
- Audit every `packaging/test_*.py` file for cross-platform CI: `.github/workflows/ci.yml` runs `python -m unittest discover -s packaging -p "test_*.py"` on Linux, macOS, and Windows, so tests that execute OS-specific shell scripts, POSIX symlinks, or Linux-only binaries must use `@unittest.skipUnless(sys.platform == "linux", ...)` (or `os.name` / `shutil.which` guards).
- Audit new parallel tests for shared-state and timing races: serialize and clean up on `Drop` when mutating files under shared `Paths::init` (such as `userdata.json` or welcome markers), lock process-global UI state (such as `lock_tour_test()` in `crates/irori/src/shell.rs` whenever rendering `title_bar::content` or `tour::mark`), and guard synthetic queue rows against background workers on slower runners.
- Check that new or changed UI text exists in `crates/<crate>/locales/en.json` and that `SECURITY.md` reflects any new external domain or helper process.
- Verify user-facing changes against the 1-Click UX Litmus Test and automation safety boundary in `AGENTS.md`: safe smart defaults, progressive disclosure for advanced knobs, plain-language errors with 1-click recovery, and explicit user actions for destructive operations, third-party scripts, or heavy downloads.
- Write the PR description using `.github/pull_request_template.md` and pass the exact validated `--body-file` to `gh pr create`: CI enforces that every non-bot PR opens with `## Plain-language summary` (2 to 4 clear sentences for end users, zero fenced code blocks, optional leading Draft blockquote allowed; never `## Summary` or `## Changes`) followed by `## Technical details`, exact verification commands run, and honest notes on which platforms or themes were not visually exercised. Never claim to have inspected a screen you did not render.
- For visual PRs touching `crates/ui/`, `crates/feature-*/`, `crates/irori/src/shell*`, or `website/src/`, verify dark and light themes across affected aspect ratios (`16:9`, `21:9` ultrawide, `16:10` portable/laptop, `32:9` super-ultrawide, and narrow/half-screen tiling, for example via `website/scripts/screenshots/pr_shot.sh --preset matrix` into `/tmp/irori-pr-shots/`) and inspect them visually without committing PNGs or mockup HTML files to the PR branch. Confirm the screen upholds `docs/UI_CONVENTIONS.md` (hybrid ultrawide vs readable max-width layout, zero card-in-card cages, zero button walls, zero decorative static chips). When you have an authenticated GitHub browser session, attach the images directly inside `## Screenshots`. When operating via `gh` CLI only (which has no image-upload API), open the PR as a Draft (`gh pr create --draft`) and give the contributor the exact local paths under `/tmp/irori-pr-shots/` to drag into `## Screenshots` before marking the PR ready for review, stating honestly any aspect ratios or platforms not rendered directly. `.github/scripts/pr_rules.py` emits a non-blocking warning on non-draft UI PRs that lack an image (`![...]` or `<img>`) in the PR body unless labeled `no-visual-change`.
- When opening GitHub Issues (via browser or `gh issue create`), follow `.github/ISSUE_TEMPLATE/bug_report.yml` or `.github/ISSUE_TEMPLATE/feature_request.yml`: lead with the user-visible impact in plain language, include Irori version, OS, install channel, and reproduction steps, and strip any tokens, cookies, or account IDs from logs.

## Few-shot examples

<example>
<input>
Task: Prepare branch name, PR title, and verification commands for fixing an Epic DLC playtime double-count in `crates/services` and `crates/feature-library`.
</input>
<output>
- Branch: `fix/epic-dlc-playtime`
- PR title: `fix(stats): exclude DLC entries from store playtime totals` (58 chars, matches `fix/`)
- Verification commands:
  1. `python3 .github/scripts/pr_rules.py --title "fix(stats): exclude DLC entries from store playtime totals" --head "fix/epic-dlc-playtime" --base "main"`
  2. `python3 .github/scripts/check_agent_docs.py`
  3. `cargo fmt --all -- --check`
  4. `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings` (use `--workspace` whenever touching shared crates like `irori-core`, `irori-services`, `irori-ui`, or `irori-runtime`, and before opening the PR)
  5. `xvfb-run -a cargo test --locked -p irori-services -p irori-library --profile ci` (then `--workspace --no-fail-fast --profile ci` for the final pre-PR pass)
</output>
</example>

<example>
<input>
Task: Write an honest `Plain-language summary` and `How it was checked` section for a headless Linux UI bug fix where macOS, Windows, and live desktop screenshots were not run manually.
</input>
<output>
```markdown
## Plain-language summary

Fixes an issue where scrolling the library list left the Filters popover open at its old position. The Filters popover now closes automatically when you scroll the game list and sizes itself to stay inside the window.

## Technical details

Updated `crates/feature-library/src/filters_panel.rs` and `crates/feature-library/src/view.rs` to measure trigger bounds via `style::visible_bounds` and dismiss the popover on virtual-list scroll events, with a GPUI regression test in `crates/feature-library/src/ui_tests.rs`.

## How it was checked

- [x] `cargo fmt --all -- --check`
- [x] `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings`
- [x] `xvfb-run -a cargo test --locked -p irori-library --profile ci`
- [ ] Ran Irori interactively on a desktop display (verified via headless `xvfb-run` GPUI test only; did not capture manual light/dark screenshots)

Platforms tried: Headless Linux (`xvfb-run`); not tested manually on Wayland/X11 desktop, macOS, or Windows.
```
</output>
</example>

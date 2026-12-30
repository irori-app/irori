# AGENTS.md

Canonical entry rulebook for humans and AI coding agents working on Irori (`Rust 1.95+`, edition `2024`, `gpui-kit = "0.8.0"`). Source code on disk is ground truth.

## Pre-Coding Protocol

1. Read the target module and its `Cargo.toml` first. Directory and Cargo package names differ (`crates/store-epic` -> `irori-epic`, `crates/feature-game` -> `irori-game`); query `python3 .github/scripts/catalog.py crate <name>` and pass the package name to `cargo -p`.
2. Priority order: correctness and user-data safety > low hardware footprint > 1-click defaults and recovery > progressive disclosure.
3. Automate safe defaults silently (Proton/Wine/umu builds, default prefix, controllers, emulators, ROM folders, free-space drives). Require an explicit 1-click action for destructive operations, Lutris scripts (`crates/scripts/src/consent.rs`), and large downloads.
4. Load the matching skill or reference below before editing a domain instead of duplicating rules here.
5. Run `python3 .github/scripts/catalog.py search <term> [--layer core|ui|services|all]` before adding any helper, widget, data type, or service method; reuse existing primitives or lift shared logic to the lowest valid DAG layer instead of copying across crates.
6. New optional integrations without native OS/FFI needs default to extensions (`irori-ext-host`) or declarative packs ([docs/EXTENSIONS.md](docs/EXTENSIONS.md)) rather than growing core Rust crates.
7. Capture before-and-after measurements for performance/footprint changes, preserve existing JSON keys and public contracts (never edit existing `tests/compat_corpus/v*` snapshots), and convert recurring lessons into executable checks instead of adding prose.

## References and On-Demand Skills

| Document | Read when changing |
| --- | --- |
| [docs/FEATURE_MAP.md](docs/FEATURE_MAP.md) | Routes, `irori://` deep links, shell surfaces, shortcuts, or locale catalog prefixes |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Five-layer workspace DAG, Hub vs Leaf budgets, or UI/EventBus loop |
| [docs/EXTENSIONS.md](docs/EXTENSIONS.md) | Unified theme/layout packs, `--safe-mode`, `irori-ext-host`, or Extension-First policy |
| [docs/UI_REVAMP.md](docs/UI_REVAMP.md) | Screen revamp planning, comparison worksheets, component audits, and Portuguese UI guide |
| [SECURITY.md](SECURITY.md) | External hosts, local sockets, `unsafe_code`, `irori-secrets`, or `fs_guard` |
| [fuzz/README.md](fuzz/README.md) | Fuzz targets under `fuzz/fuzz_targets/` and `fuzz/Cargo.toml` |
| [.agents/skills/irori-gpui-ui/SKILL.md](.agents/skills/irori-gpui-ui/SKILL.md) | GPUI views, theming, `crates/ui-kit/` and `crates/ui/src/components/`, viewports, focus zones, UI copy, or 19-locale i18n. Follow [UI review](CONTRIBUTING.md#ui-review). |
| [.agents/skills/irori-headless-state/SKILL.md](.agents/skills/irori-headless-state/SKILL.md) | Async dispatch, 0% idle CPU, caches, `models(cx)`, headless state extraction, or offline tests |
| [.agents/skills/irori-store-protocol/SKILL.md](.agents/skills/irori-store-protocol/SKILL.md) | Store adapters, protocol clients, `irori_core_io::http`, persistence, runtime/sandbox, or Linux/macOS invariants |
| [.agents/skills/irori-packaging/SKILL.md](.agents/skills/irori-packaging/SKILL.md) | External programs, system libraries, `-sys` crates, test deps, `flake.nix`, `nix/`, or `packaging/` |

## Architecture and Core Invariants

Dependencies flow strictly downward ([docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)), enforced by `.github/scripts/check_architecture.py`:

1. Foundation (`crates/{core,core-io,settings-schema,secrets,helper-ipc,rich-text,depot}`): zero workspace deps on root crates (`core-io` and `settings-schema` -> `irori-core`; `depot` -> `irori-core`, `irori-core-io`).
2. Protocol crates (`crates/{epic,gog,amazon,steam,msixvc,tact,launchers}` and sibling protocol crates): never depend on `irori-core`, `irori-core-io`, `irori-settings-schema`, domain engines, stores, services, or UI.
3. Domain/runtime engines (`crates/{runtime,engines,extensions,packs,mods,platform}` and sibling engines): never depend on `store-*`, `services*`, or UI.
4. Stores and backend facade: `crates/store-*` implement `irori_core::Store` (Fan-In <= 1, only `crates/irori`); `crates/services*` have zero compile-time `store-*` or UI deps (`DynStore = Arc<dyn Store>`). `MultiAccountStore` wrapping lives only in `crates/irori/src/stores.rs`.
5. UI, features, and binaries: `crates/ui-kit` (`gpui-kit` only), `crates/ui` (reactive bridge), `crates/ui-bigpicture`, independent `crates/feature-*` leaves (zero sibling `feature-*`, `store-*`, or protocol deps; Fan-Out <= 10; deps via `[workspace.dependencies]`), shell `crates/irori`, and isolated helpers `crates/{sign-in,ext-host,bnet-gamelogin,session}`.

Always-on rules:

- Never link WebKitGTK or GTK3 into `irori` on Linux (`irori-sign-in` runs out-of-process), and never embed a web engine in the main window.
- Keep `[lints] workspace = true` on every active crate (`unsafe_code`, `unwrap_used`, `expect_used`, `string_slice`, `undocumented_unsafe_blocks`, `allow_attributes_without_reason`, `await_holding_lock`, `dbg_macro`, `todo`, `unimplemented` are `deny`). Restrict `unsafe` (with `// SAFETY:` and `#[expect(unsafe_code, reason = "...")]`) to OS FFI crates; contracted crates enforce `#![forbid(unsafe_code)]`.
- Outside `#[cfg(test)]`, forbid `.unwrap()`, `.expect()`, unchecked `[i]`, and raw UTF-8 byte slicing (`&s[a..b]`, `split_at`; use `.get(a..b)` or `.char_indices()`). Build static regexes with `lazy_regex::lazy_regex!`.
- Use `anyhow::Context` (`{e:#}`), `tracing::warn!` instead of silent `let _ = ...` (`.github/scripts/silent_discard_baseline.json`), and inline justifications on `#[allow]`/`#[expect]` (`.github/scripts/lint_suppressions_baseline.json`).
- Never run blocking FS, SQLite, keyring, network, subprocess, sorts, JSON/TOML parsing, or unmanaged `tokio::time::interval`/`thread::spawn`/`tokio::spawn` in GPUI views; dispatch cancellable work via `irori_ui::{run,run_infallible}` (`crates/ui/src/state.rs`).
- Keep `.rs` modules <= 800 lines (`.github/scripts/large_rs_baseline.json`), functions <= 200 lines (`.github/scripts/large_fn_baseline.json`), new crates <= 25,000 lines (`.github/scripts/crate_loc_baseline.json`), <= 1 integration test binary per crate (`crates/*/tests/*.rs`), Hub coupling/API within budgets, and `//!` overviews on every `crates/*/src/{lib,main}.rs`. Re-verify `MI_OPTION_*` in `crates/irori/src/allocator.rs` when `libmimalloc-sys` changes.
- Never hardcode user-facing strings in Rust; keep all 19 locale files synced (`python3 .github/scripts/pr_rules.py --check-i18n`).
- Never write em/en dashes or `- **Label:**` bold inline list headers in normative docs, skills, or READMEs (`check_agent_docs.py`).
- Every bug fix needs a failing offline regression test. Never touch live networks, `$HOME`, real accounts, or OS keyrings.

## Verification Commands and Pull Request Gate

Local builds, clippy, tests, and `rust-analyzer` share one unified `target/debug` cache (omit `--profile ci` locally; reserve `--profile ci` for GitHub Actions). Scope iteration to affected crates with `ci_affected.py --local`, share `CARGO_TARGET_DIR` across parallel worktrees, and reclaim stale hashes via `scripts/prune_target.py --dry-run` instead of `cargo clean`.

| Check | Command |
| --- | --- |
| Formatting | `cargo fmt --all -- --check` |
| Affected local scope | `python3 .github/scripts/ci_affected.py --local` (pass `-p <pkg>` output to `clippy`/`nextest` while iterating) |
| Workspace lints | `cargo clippy --locked --workspace --all-targets -- -D warnings` |
| Offline tests | `xvfb-run -a cargo nextest run --locked --workspace --no-fail-fast` (omit `xvfb-run -a` outside headless Linux; use `cargo test --locked -p <pkg>` if `nextest` is absent) |
| Local binaries | `cargo build --locked --profile quick -p irori -p irori-sign-in` (use `--profile dbg` for full GDB/WinDbg symbols) |
| Supply chain and deps | `cargo deny check` and `cargo machete` (new `Cargo.lock` packages require the `deps-approved` PR label) |
| Nix flake | `nix build .#default` and `nix build .#checks.x86_64-linux.irori-unwrapped` when changing `flake.nix`, `nix/`, Cargo manifests, `.cargo/config.toml`, or packaging inputs |
| Guardrail & script tests | `python3 -m unittest discover -s .github/scripts -p "test_*.py"` and `python3 -m unittest discover -s scripts -p "test_*.py"` and `python3 -m unittest discover -s packaging -p "test_*.py"` |
| Architecture & docs | `python3 .github/scripts/check_architecture.py`, `check_agent_docs.py`, `check_duplication.py`, `check_unused_pub.py`, `check_security_domains.py`, `catalog.py --check-index`, `pr_rules.py --check-i18n` |
| Disk hygiene | `python3 scripts/prune_target.py --dry-run` (add `--drop-local-ci` to remove obsolete `target/ci`) |
| UI captures | `website/scripts/screenshots/pr_shot.sh --preset matrix target/quick/irori irori://library /tmp/irori-shots` (never commit PNGs) |

### Pull Request Metadata Rules

- Follow `.github/workflows/pr-rules.yml` and `.github/scripts/pr_rules.py`: branch `<type>/<short-kebab>` matching `<type>(<scope>): <summary>` or `<type>: <summary>` (`<= 72` chars, lowercase summary, no trailing period; types `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `i18n`, `build`, `ci`, `chore`, `revert`) into `main`.
- Start PR bodies with `## Plain-language summary` (plain prose, no code fences) then `## Technical details`, list checks run and unverified targets, and validate via `python3 .github/scripts/pr_rules.py --title "<title>" --head "<branch>" --base main --base-sha "$(git merge-base origin/main HEAD)" --head-sha HEAD --body-file <file>`.

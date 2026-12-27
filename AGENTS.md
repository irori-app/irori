# AGENTS.md

Canonical entry rulebook for humans and AI coding agents working on Irori (`Rust 1.95+`, edition `2024`, `gpui-kit = "0.8.0"`). Source code on disk is ground truth.

## Pre-Coding Protocol

1. Read the target module and its `Cargo.toml` first. Directory and Cargo package names differ
   (`crates/store-epic` -> `irori-epic`, `crates/epic` -> `irori-epic-api`,
   `crates/launchers` -> `irori-launchers-data`, `crates/feature-game` -> `irori-game`). Pass the
   package name to `cargo -p`.
2. Priority order: correctness and user-data safety > low hardware footprint > 1-click defaults and
   recovery > progressive disclosure.
3. Automate safe defaults silently (Proton/Wine/umu builds, default prefix, controllers, emulators,
   ROM folders, free-space drives). Require an explicit 1-click action for destructive operations,
   Lutris scripts (`crates/scripts/src/consent.rs`), and large downloads.
4. Load the matching skill or reference below before editing a domain instead of duplicating rules
   here.
5. Search existing primitives (`docs/FEATURE_MAP.md`, `crates/core/src/`,
   `crates/ui-kit/src/components/`, `crates/ui/src/components/`) before adding a new helper, widget,
   or data type; lift shared logic to the lowest valid DAG layer instead of copying across crates.
6. Capture a before-and-after measurement for performance or footprint changes, and preserve existing
   behavior, JSON keys, and public contracts on refactors unless asked otherwise.
7. When a mistake repeats or could silently recur, convert the lesson into an executable check
   (Clippy lint, `clippy.toml` disallowed method, `.github/scripts/check_architecture.py` invariant,
   or regression test) instead of adding prose.

## References and On-Demand Skills

| Document | Read when changing |
| --- | --- |
| [docs/FEATURE_MAP.md](docs/FEATURE_MAP.md) | Routes, `irori://` deep links, shell surfaces, shortcuts, or locale catalog prefixes |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Crate map (active and excluded vendored crates), dependency DAG, or UI/EventBus flow |
| [docs/EXTENSIONS.md](docs/EXTENSIONS.md) | Unified declarative theme/layout packs, `--safe-mode`, or `irori-ext-host` extension contracts |
| [docs/UI_REVAMP.md](docs/UI_REVAMP.md) | Screen revamp planning, comparison worksheets, component audits, and Portuguese UI guide |
| [SECURITY.md](SECURITY.md) | External hosts, local sockets, `unsafe_code`, `irori-secrets`, or `fs_guard` |
| [fuzz/README.md](fuzz/README.md) | Fuzz targets under `fuzz/fuzz_targets/` and `fuzz/Cargo.toml` |
| [.agents/skills/irori-gpui-ui/SKILL.md](.agents/skills/irori-gpui-ui/SKILL.md) | GPUI views, theming, `crates/ui-kit/` and `crates/ui/src/components/`, viewports, focus zones, UI copy, or 19-locale i18n. Follow the [UI review rules](CONTRIBUTING.md#ui-review) for component behavior, task comparisons and exceptions. |
| [.agents/skills/irori-headless-state/SKILL.md](.agents/skills/irori-headless-state/SKILL.md) | Async dispatch, 0% idle CPU, caches, `models(cx)`, headless state extraction, or offline tests |
| [.agents/skills/irori-store-protocol/SKILL.md](.agents/skills/irori-store-protocol/SKILL.md) | Store adapters, protocol clients, `irori_core::http`, persistence, runtime/sandbox, or Linux/macOS invariants |
| [.agents/skills/irori-packaging/SKILL.md](.agents/skills/irori-packaging/SKILL.md) | External programs, system libraries, `-sys` crates, test dependencies, `flake.nix`, `nix/`, or `packaging/` |

## Architecture and Core Invariants

Dependencies flow strictly downward (`docs/ARCHITECTURE.md`):

1. Foundation: `crates/secrets` (`irori-secrets`), `crates/core` (`irori-core`),
   `crates/helper-ipc` (`irori-helper-ipc`), and `crates/rich-text` (`irori-rich-text`) have zero
   workspace deps; `crates/depot` (`irori-depot`) depends only on `irori-core`.
2. Protocol, archive, and companion crates:
   `crates/{epic,gog,amazon,itch,steam,retroachievements,xbox,msstore,msixvc,recomp,psn,romm,gog-galaxy,launchers}`
   never depend on `irori-core`, `Paths`, `EventBus`, settings, or UI crates.
3. Domain and runtime engines:
   `crates/{runtime,engines,extensions,scripts,mods,reshade,app-update,ludusavi,media-hls,sunshine,web-downloads,file-achievements,sync,troubleshoot,extras,rtss,windows-sandbox,platform,gamepad}`
   never depend on `crates/store-*` or UI crates.
4. Store adapters and backend facade: `crates/store-*` implement `irori_core::Store`;
   `crates/services` (`irori-services`) and its optional extension satellites
   `crates/services-{backups,mods,discover,media-tuning}` have zero compile-time `crates/store-*` deps
   (`DynStore = Arc<dyn Store>`). `MultiAccountStore` wrapping lives only in
   `crates/irori/src/stores.rs`.
5. UI primitives, bridge, features, and binaries: `crates/ui-kit` (`irori-ui-kit`, `gpui-kit` only,
   zero workspace deps), `crates/ui` (`irori-ui`, re-exports `irori-ui-kit`), `crates/ui-bigpicture`
   (`irori-ui-bigpicture`, Layer 5b Big Screen UI foundation),
   `crates/feature-{backups-ui,library,import-dialogs,stats,game,manage,downloads,onboarding,mods,discover,emulators,wine,settings,hud,graphics-tuning,controller,bp-overlay,bp-tuning,bp-store,bigpicture}`, shell `crates/irori` (`irori`), and standalone helpers `crates/sign-in` (`irori-sign-in`), `crates/bnet-gamelogin` (`irori-bnet-gamelogin`, zero workspace deps), and `crates/ext-host` (`irori-ext-host`, `irori-helper-ipc` only). Feature crates stay strictly
   independent and have zero `crates/store-*` or protocol deps (enforced at zero by
   `check_architecture.py` via `.github/scripts/feature_store_deps_baseline.json`); store-specific
   UI flows use narrow capability ports in `crates/ui/src/store_ports/` wired in
   `crates/irori/src/store_ports/`, and cross-feature flows use `irori_ui::{gamepad,hooks}` and
   events.

Always-on rules:

- Never link WebKitGTK or GTK3 into `irori` on Linux (`irori-sign-in` runs out-of-process on Linux), and never embed a web engine in the main window.
- Keep `[lints] workspace = true` on every active first-party crate (`unsafe_code = "deny"`,
  `unwrap_used = "deny"`, `expect_used = "deny"`, `string_slice = "deny"`,
  `undocumented_unsafe_blocks = "deny"`, `allow_attributes_without_reason = "deny"`,
  `dbg_macro = "deny"`, `todo = "deny"`, `unimplemented = "deny"`). Restrict `unsafe` (with `// SAFETY:` and explicit `#[expect(unsafe_code, reason = "...")]`)
  to the 10 OS FFI crates (`crates/{bnet-gamelogin,core,feature-bp-overlay,gamepad,irori,platform,rtss,sign-in,ui,windows-sandbox}`); `crates/rich-text`, `crates/media-hls`, `crates/tact`, `crates/battlenet`, `crates/store-battlenet`, `crates/services`, `crates/services-*`, `crates/ui-bigpicture`, `crates/feature-bigpicture`, `crates/feature-bp-tuning`, and `crates/feature-bp-store` enforce `#![forbid(unsafe_code)]`.
- Outside `#[cfg(test)]`, forbid `.unwrap()`, `.expect()`, unchecked `[i]`, and raw UTF-8 byte slicing
  (`&s[a..b]`, `split_at`; use `.get(a..b)` or `.char_indices()`). Build static regexes with
  `lazy_regex::lazy_regex!`, which rejects invalid patterns at compile time.
- Use `anyhow::Context` (`{e:#}`), `tracing::warn!` instead of silent `let _ = ...` (ratcheted in
  `.github/scripts/silent_discard_baseline.json`), and inline justifications on any `#[allow(...)]`
  or `#[expect(...)]` (ratcheted in `.github/scripts/lint_suppressions_baseline.json`).
- Never run blocking FS, SQLite, keyring, network, or subprocess work on the GPUI UI thread; dispatch
  via `irori_ui::{run,run_infallible}` (`crates/ui/src/state.rs`).
- Split `.rs` files before 600 to 800 lines into `<module>.rs` + `<module>/*.rs`
  (`check_agent_docs.py` enforces an 800-line ceiling on new production `.rs` files via
  `.github/scripts/large_rs_baseline.json`), keep production functions at or below 200 lines
  (`check_architecture.py` ratchets `.github/scripts/large_fn_baseline.json`), keep new crates at or
  below 25,000 production lines (`.github/scripts/crate_loc_baseline.json`) and ratchet
  `crates/services` public functions downward (`.github/scripts/services_api_baseline.json`), and
  re-verify `MI_OPTION_*` in `crates/irori/src/allocator.rs` whenever `libmimalloc-sys` changes in `Cargo.lock`.
- Keep `//!` module overviews at every first-party crate entrypoint (`crates/*/src/{lib,main}.rs`, enforced by `check_agent_docs.py`).
- Never hardcode user-facing strings in Rust; keep all 19 locale files synchronized when editing UI keys (`python3 .github/scripts/pr_rules.py --check-i18n`).
- Never write em/en dashes or `- **Label:**` bold inline list headers in normative docs, skills, or READMEs (`check_agent_docs.py`).
- Every bug fix needs a failing offline regression test. Never touch live networks, `$HOME`, real accounts, or OS keyrings.

## Verification Commands and Pull Request Gate

| Check | Command |
| --- | --- |
| Formatting | `cargo fmt --all -- --check` |
| Workspace lints | `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings` |
| Offline tests | `xvfb-run -a cargo nextest run --locked --workspace --no-fail-fast --cargo-profile ci` (omit `xvfb-run -a` outside headless Linux; plain `cargo test` shares one `Paths` root across tests) |
| Local binaries | `cargo build --locked --profile quick -p irori -p irori-sign-in` |
| Supply chain and deps | `cargo deny check` and `cargo machete` |
| Nix flake | `nix build .#default` and `nix build .#checks.x86_64-linux.irori-unwrapped` (sandboxed tests) when changing `flake.nix`, `nix/`, Cargo manifests, packaging inputs, external programs, or system libraries |
| Packaging tests | `python3 -m unittest discover -s packaging -p "test_*.py"` |
| Guardrail tests | `python3 -m unittest discover -s .github/scripts -p "test_*.py"` |
| Docs, routes, and skills | `python3 .github/scripts/check_agent_docs.py` |
| Architecture invariants | `python3 .github/scripts/check_architecture.py` |
| Host inventory | `python3 .github/scripts/check_security_domains.py` |
| Locale parity | `python3 .github/scripts/pr_rules.py --check-i18n` |
| UI captures | `website/scripts/screenshots/pr_shot.sh --preset matrix target/quick/irori irori://library /tmp/irori-shots` (never commit PNGs) |

### Pull Request Metadata Rules

- Follow `.github/workflows/pr-rules.yml` and `.github/scripts/pr_rules.py`: branch `<type>/<short-kebab>` matching `<type>(<scope>): <summary>` or `<type>: <summary>` (`<= 72` chars, lowercase summary, no trailing period; types `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `i18n`, `build`, `ci`, `chore`, `revert`) into `main`.
- Start PR bodies with `## Plain-language summary` (plain prose, no code fences) then `## Technical details`, list checks run and unverified targets, and validate via `python3 .github/scripts/pr_rules.py --title "<title>" --head "<branch>" --base main --base-sha "$(git merge-base origin/main HEAD)" --head-sha HEAD --body-file <file>`.

# AGENTS.md

Root engineering contract for humans and coding agents working on Irori. Read this file before your first change, then load the relevant on-demand doc from the routing table below.

Irori is a native Rust (edition 2024, Rust 1.95+) game launcher for Linux, macOS, and Windows built with GPUI through GPUI Kit (`gpui-kit = "0.8.0"`).

## Product vision: Click-and-Play first

Irori's goal is a lightweight, fast, modern, feature-rich native launcher built around 1-click play and 1-click recovery.

When goals compete, apply this tie-breaker order: correctness and user-data safety > lightweight speed > 1-click simplicity (sensible defaults) > maximum features under progressive disclosure.

Core pillars:

1. Click-and-Play by default. Take the user from opening Irori to playing in the fewest clicks possible, ideally one click. Auto-detect safe defaults (installed Proton, Wine, or umu runtime, default prefix path, connected controllers, emulators, ROMs, and an install drive with free space) instead of asking for manual setup. When something is missing or fails, explain it in plain language and offer a direct 1-click recovery button right where the user sees the message.
2. Maximum features without visual clutter. Deliver broad capabilities (stores, emulators, Wine/Proton/umu, cloud and Ludusavi saves, mods, ReShade/MangoHud, overlay, Big Picture, Sunshine/Steam shortcuts, and controller tools) so most users never need advanced settings while power users find every knob under progressive disclosure, settings search, and per-game overrides with 1-click reset.
3. Lightweight, native, instant speed as UX. Keep startup fast, scrolling smooth across large libraries, idle CPU at zero, and memory bounded. No feature justifies embedding a web engine, running polling loops, or blocking the UI thread.
4. Clean, modern craft across every screen shape. Make Irori feel like a contemporary native app across light and dark themes, desktop windows, and Big Picture with controllers, designed from day one for 16:9, 21:9 ultrawide, 16:10 portable/laptop, 32:9 super-ultrawide, and narrow/half-screen tiling viewports. Let game artwork carry the color while surrounding chrome stays calm, uncluttered (zero card-in-card cages, button walls, or decorative non-interactive badges), and legible in long translations.

Automation safety boundary:

- Automate silently by default: picking the best already-installed runtime, choosing the default prefix path, detecting controllers, emulators, and ROMs, applying safe known game fixes, and pre-selecting a drive with free space.
- Require an explicit 1-click user action (never silent): destructive actions (uninstall, delete prefix, overwrite saves), third-party install scripts (Lutris `Approvals` consent plan), and heavy downloads (show a direct 1-click button such as "Install Proton" rather than downloading hundreds of megabytes in the background).

1-Click UX Litmus Test (apply before designing or implementing any feature, dialog, setting, or error state):

1. Can we cut clicks or manual steps between the user and playing?
2. Can Irori auto-detect or pick a safe default instead of asking the user?
3. If something is missing or fails, does the message give a plain-language explanation and a direct 1-click fix?
4. Does the screen stay clean, modern, and fast across 16:9, 21:9, 16:10, 32:9, and narrow viewports, with one primary CTA per region, semantic mode/filter controls, and expert knobs tucked under progressive disclosure?

## Verification commands

Run all commands from the repository root:

| Task | Command |
| --- | --- |
| Format check | `cargo fmt --all -- --check` |
| Lint (CI parity) | `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings` |
| Full test suite | `cargo test --locked --workspace --no-fail-fast --profile ci` (wrap in `xvfb-run -a` on headless Linux) |
| Fast local build | `cargo build --locked --profile quick -p irori` |
| Sign-in helper (Linux) | `cargo build --locked --profile quick -p irori-sign-in` (build for the same profile as `irori`) |
| Profile with symbols | `cargo build --locked --profile profiling -p irori` |
| Single crate check/test | `cargo test -p <package>` (directory names differ from package names; see `docs/ARCHITECTURE.md`) |
| Packaging tests | `python3 -m unittest discover -s packaging -p "test_*.py"` |
| Dependency & license policy | `cargo deny check` (`deny.toml`) |
| PR & doc rule tests | `python3 -m unittest discover -s .github/scripts -p "test_*.py"` |
| Agent docs & graph sync | `python3 .github/scripts/check_agent_docs.py` |
| PR naming, body & size check | `python3 .github/scripts/pr_rules.py --title "<type>(<scope>): <summary>" --head <type>/<kebab-name> --base-sha origin/main --head-sha HEAD --body-file <file>` |

## Core architectural invariants

1. Never link WebKitGTK or GTK3 into `irori` on Linux, and never embed a web engine inside Irori's main window. Keep `irori-sign-in` as a separate process with a stable command line.
2. Keep `[lints] workspace = true` intact so `[workspace.lints.rust] unsafe_code = "forbid"` stays enforced across 42 of 48 crates (`SECURITY.md` lists every crate). Only the 6 OS FFI crates (`core`, `feature-bigpicture`, `irori`, `services`, `sign-in`, `ui`) opt out for audited OS API calls with a `// SAFETY:` comment.
3. Preserve strict crate layering: protocol crates never depend directly on `irori-core`, `irori-services` talks to stores only through `DynStore`, and feature crates never depend on each other (except `irori-settings` reading `irori-bigpicture` gamepad and overlay support tables; cross-feature UI flows use `irori_ui::hooks` and shell routing).
4. Use theme tokens (`cx.theme().*`) and `rem` helpers only. Never use raw colors, and never use `px(...)` except for hairlines and art. Never invent `gpui-kit` APIs; verify against `~/.cargo/registry/src/index.crates.io-*/{gpui-kit-0.8.0,gpui-component-0.8.0,gpui-base-0.8.0,gpui-pre-0.3.9}`.
5. Put every new or changed user-facing UI string in `crates/<crate>/locales/en.json` using intent-based keys with `t()`/`t_args()` and matching `{placeholder}` names. English is the source catalog and runtime fallback; updating the other 18 locales is optional in code PRs and flows through Weblate or `i18n` PRs (`docs/TRANSLATING.md`). Each crate's i18n tests reject missing English keys, orphan non-English keys, blank strings, and placeholder mismatches.
6. Never rename Heroic-compatible settings keys (including existing typos like `enviromentOptions`), never delete files recursively without `fs_guard::ensure_deletable`, and never write credentials outside `irori-secrets`.
7. Never enable `gpui-kit`'s `test-support` feature (it conflicts with `gpui-pre`); use `gpui = { package = "gpui-pre", version = "=0.3.9", features = ["test-support"] }` as a dev-dependency.
8. Keep vendored crates (`crates/comet`, `crates/gpui-pre-windows`, `crates/gpui-pre-linux`, `crates/gilrs-core`) out of workspace lints and in lockstep with their `PATCHES.md` or `README.md`.

## Code efficiency and transparency contract

Mandatory for all new code:

1. Zero panics in production. `[workspace.lints.clippy]` enforces `unwrap_used = "deny"` across all 48 crates; also forbid `.expect()`, unchecked slice indexing (`[i]`), and raw UTF-8 byte slicing (`&s[a..b]`, `split_at`; use `.get(a..b)` or `.char_indices()`) outside `#[cfg(test)]`. Return `Result`/`Option` with actionable user-facing errors (`.context(...)` / `.with_context(...)`, formatted with `{e:#}`) and log unexpected failures with `tracing::warn!` instead of silent `let _ = ...`.
2. Event-driven OS primitives over polling. Prefer `pidfd_open`/poll, async channels, `notify`, and wakeups. Keep idle CPU at zero and never run blocking filesystem, network, keyring, or subprocess calls on the GPUI UI thread (use `irori_ui::run` or `backend.spawn_blocking`).
3. GPUI render discipline. Never run I/O, `Regex::new`, or full-library re-sorting or cloning inside `Render::render`. Pre-compute derived state on model or revision change (`cx.observe`) and virtualize lists past ~50 items.
4. Bounded resources and clean cancellation. Every in-memory or GPU cache must have an explicit size cap or TTL (LRU). Every async `Task` and child process must cancel or clean up on `Drop`. Every HTTP, TCP, or WebSocket call must have an explicit timeout and `MAX_*_BYTES` cap.
5. Network, disk, and subprocess transparency. Any new external domain, path outside `Paths`, or spawned helper must update `SECURITY.md` in the same PR. Opt-in integrations stay strictly lazy (zero startup network calls). Never log tokens, cookies, passwords, or API keys.
6. Dependency diet. Check `std` and existing workspace crates before adding any crate to `Cargo.toml`. Declare shared crates in `[workspace.dependencies]` with minimal features, keep `deny.toml` (`cargo deny check`) green, and justify every new dependency (license, size, maintenance) in the PR description.
7. File size, submodule splits, and lint hygiene. Split `.rs` modules before they grow past roughly 600 to 800 lines using a thin `<module>.rs` facade plus `<module>/*.rs` submodules, and place `#[cfg(test)] mod tests;` in `<module>/tests.rs` for modules past roughly 300 lines. `.github/scripts/check_agent_docs.py` hard-enforces an 800-line ceiling for new non-test `.rs` modules and the ratchet in `.github/scripts/large_rs_baseline.json` (never grow past baseline, and remove a file's baseline entry as soon as a split brings it to 800 lines or fewer). Keep PRs within the 1,500-line `*.rs` addition limit enforced by `.github/scripts/pr_rules.py`, and run `check_agent_docs.py` whenever adding, splitting, moving, or renaming files or crates. Workspace lints enforce `unsafe_code = "forbid"` by default, deny `dbg_macro`, `todo`, `unimplemented`, and `unwrap_used`, and warn on `large_futures` (`future-size-threshold = 12288` in `clippy.toml` so Linux catches borderline futures with `Box::pin(...)` before Windows MSVC crosses 16 KiB) and `needless_collect`. Every new `#[allow(dead_code)]` or `#[allow(clippy::...)]` requires an inline justification comment.
8. Offline cross-platform tests. Every bug fix requires a regression test that fails without the fix. Never touch the real network, real user accounts, real keyring, or `$HOME` (use `tempfile` and `Paths::init(Paths::under(tmp))`). Keep every change building and passing tests on Linux, macOS, and Windows CI, including `packaging/test_*.py` (gate OS-specific shell scripts, symlinks, or tool checks with `sys.platform`, `os.name`, and `shutil.which`) and `cfg!(windows)` / `#[cfg(windows)]` branches (never inspect host `SystemRoot` or host registry when scanning a Wine or Proton prefix). Tests sharing `Paths::init` files (such as `userdata.json`) or process-global state must serialize mutations, clean up on `Drop`, and never depend on local CPU speed against background workers.

## On-demand documentation

Load only the document or skill that matches your task:

| Document | Read when changing |
| --- | --- |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Crates, layering, `irori-core`, `irori-services`, stores, shell, sign-in, engines, launchers, Steam, mods, ReShade/RenoDX/OptiScaler, Xbox, submodule splits, Rust/test/PR rules, and platform pitfalls |
| [docs/GRAPHS.md](docs/GRAPHS.md) | Canonical Mermaid diagrams for workspace crate layering, reactive UI/Backend/EventBus flow, game launch pipeline, download/install/delete pipeline, and Rust 2018+ submodule splits |
| [docs/UI_CONVENTIONS.md](docs/UI_CONVENTIONS.md) | GPUI / `gpui-kit = "0.8.0"` views, models, layout, themes, translucency, accessibility, tooltips, i18n, Big Picture, controllers, in-game overlay, and UI tests |
| [DESIGN.md](DESIGN.md) | Brand and visual tokens (Irori Night/Day, website palette, typography, shape hierarchy) for HTML mockups, `website/`, and contrast audits |
| [docs/TRANSLATING.md](docs/TRANSLATING.md) | `en.json`-first localization workflow, crate catalog namespaces, `{placeholder}` rules, and Hosted Weblate setup |
| [docs/PERFORMANCE.md](docs/PERFORMANCE.md) | Virtualization, LRU GPU and disk art caches, startup budget, runtime concurrency, build profiles, profiling with `--profile profiling`, and benchmarks |
| [docs/PLATFORMS.md](docs/PLATFORMS.md) | OS paths, macOS layers, packaging (AppImage/Flatpak/NixOS/Portable), updates, Linux sandboxing, displays, power, and machine verification |
| [docs/DESKTOP_THEMING.md](docs/DESKTOP_THEMING.md) | Window translucency, Omarchy/COSMIC/KDE integration, wallpaper palettes, `appearance.json`, accent colours, and font/size scaling |
| [docs/OVERLAY_AND_CAPTURE.md](docs/OVERLAY_AND_CAPTURE.md) | Screenshots, trailers, replay buffer, clip/screenshot hotkeys, in-game overlay, achievement popups, and MangoHud |
| [docs/RUNTIME_AND_STORES.md](docs/RUNTIME_AND_STORES.md) | Wine/Proton/umu paths, Linux/Windows GPU preferences and hiding, Steam/itch/Xbox/Playnite behavior, troubleshoot, mods, ReShade/RenoDX, storage, backups/sync, and Sunshine |
| [docs/FEATURES.md](docs/FEATURES.md) | User-facing feature catalog (update when adding, changing, or removing visible capabilities) |
| [docs/RELEASING.md](docs/RELEASING.md) | Release workflow, `SHA256SUMS`, SLSA attestations, and package channels (AUR, Homebrew, Scoop, winget, COPR, Flathub) |
| [docs/RELEASE_QA.md](docs/RELEASE_QA.md) | Pre-release hardware QA checklist attached to release notes |
| [docs/PROMPTING_PLAYBOOK.md](docs/PROMPTING_PLAYBOOK.md) | Context window management, model routing, XML prompt templates, multimodal screenshot verification, and diff audit checklist |
| [SECURITY.md](SECURITY.md) | Threat model, credential storage, `unsafe_code = "forbid"` crates, `fs_guard`, script consent, and external network domains |
| [fuzz/README.md](fuzz/README.md) | Untrusted-input parser fuzz targets (`pe_parse`, `torrent_meta`, `scripts_parse`, `rich_text_html`, `archive_guard`, `playnite_litedb`) |

| Skill | Load when executing |
| --- | --- |
| [.agents/skills/irori-submodule-refactor/SKILL.md](.agents/skills/irori-submodule-refactor/SKILL.md) | Splitting a 600+ line `.rs` file into `<module>.rs` + `<module>/*.rs` without changing public crate APIs |
| [.agents/skills/irori-gpui-ui/SKILL.md](.agents/skills/irori-gpui-ui/SKILL.md) | Building or modifying GPUI views, dialogs, layouts, controller focus, or UI tests |
| [.agents/skills/irori-i18n/SKILL.md](.agents/skills/irori-i18n/SKILL.md) | Adding or updating `en.json` translation keys, `{placeholder}` arguments, or plural forms |
| [.agents/skills/irori-store-protocol/SKILL.md](.agents/skills/irori-store-protocol/SKILL.md) | Modifying `crates/store-*`, protocol crates, `irori-secrets`, `irori-depot`, or offline `TestServer` suites |
| [.agents/skills/irori-runtime-launch/SKILL.md](.agents/skills/irori-runtime-launch/SKILL.md) | Modifying Wine/Proton/umu launch env, bubblewrap sandboxing, emulators, or Lutris scripts in `crates/runtime`, `crates/engines`, or `crates/scripts` |
| [.agents/skills/irori-pr-checks/SKILL.md](.agents/skills/irori-pr-checks/SKILL.md) | Running pre-PR lints, `pr_rules.py`, `check_agent_docs.py`, cross-OS `#[cfg]` audits, opening Issues, and writing PR summaries |
| [.agents/skills/irori-adversarial-review/SKILL.md](.agents/skills/irori-adversarial-review/SKILL.md) | Running zero-context Elephant/Goldfish spec checks and five-axis adversarial diff audits before merging high-risk changes |
| [.agents/skills/irori-debug-tdd/SKILL.md](.agents/skills/irori-debug-tdd/SKILL.md) | Diagnosing bugs from root cause and fixing them with offline Red-Green-Refactor regression tests without timing flakes |
| [.agents/skills/irori-release-website/SKILL.md](.agents/skills/irori-release-website/SKILL.md) | Auditing and updating `website/`, `README.md`, and `docs/FEATURES.md` whenever preparing or cutting a new release |
| [.agents/skills/irori-packaging-ci/SKILL.md](.agents/skills/irori-packaging-ci/SKILL.md) | Modifying `packaging/`, release manifests, `SHA256SUMS` coverage, or `.github/workflows/` CI/release pipelines |

## Branches, commits, and pull requests

Enforced by `.github/workflows/pr-rules.yml` and `.github/scripts/pr_rules.py`:

- Name branches `<type>/<short-kebab-description>` matching the PR title `<type>(<scope>): <summary>` or `<type>: <summary>` (max 72 chars, imperative lower-case summary, no trailing period, matching type). Valid types: `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `i18n`, `build`, `ci`, `chore`, `revert`.
- Target `main` (or another convention-named branch for stacked work), never commit to `main` directly, and split large Rust changes into stacked PRs under the 1,500-line `*.rs` addition limit (`large-pr-approved` label required above 1,500 lines; touched `.rs` files over 800 lines trigger a non-blocking split advisory).
- Every non-bot PR body is validated by CI: it must open with `## Plain-language summary` (plain prose for end users with no fenced code blocks, optional leading Draft blockquote allowed) followed by `## Technical details`, verification commands run, and any platforms or screens not verified directly. Do not use `## Summary` or `## Changes` as top-level headings.
- Mandatory pre-create gate: write the PR body to a file, run `python3 .github/scripts/pr_rules.py --title "<title>" --head "<branch>" --base "<base>" --base-sha "$(git merge-base origin/<base> HEAD)" --head-sha HEAD --body-file <file>`, and only call `gh pr create --body-file <file>` after it prints `OK`. If it reports more than 1,500 added `*.rs` lines, split into stacked PRs or confirm `large-pr-approved` with the maintainer before opening.
- When opening GitHub Issues (manually or via `gh issue create`), follow `.github/ISSUE_TEMPLATE/bug_report.yml` or `.github/ISSUE_TEMPLATE/feature_request.yml`: lead with plain-language impact before logs or technical details, and never include tokens, cookies, or secrets.
- For meaningful visual changes (new screens, layouts, new components, dialogs, redesigns, or visual `website/` changes), build a self-contained HTML mockup outside the repo (`/tmp/irori-mockup-<slug>.html`) with an `Irori Night`/`Irori Day` theme toggle, a viewport/aspect-ratio switcher (`16:9`, `21:9`, `16:10`, `32:9`, and narrow/half-screen), and key states (empty, error, hover), and pause for approval before editing or compiling Rust (skip for trivial one-line fixes; never commit mockups). See `.agents/skills/irori-gpui-ui/SKILL.md`.
- Never claim to have visually checked a UI screen you did not render. Capture real dark and light screenshots across affected aspect ratios in an isolated `IRORI_HOME` (`website/scripts/screenshots/pr_shot.sh` and `--preset matrix` on Linux, or browser captures for `website/`) without committing PNGs to the branch: attach them in `## Screenshots` via browser, or open the PR as Draft via `gh` with exact `/tmp/irori-pr-shots/` paths so the contributor can drag them in before marking ready for review (non-draft UI PRs without an image emit a non-blocking `pr_rules.py` warning unless labeled `no-visual-change`).

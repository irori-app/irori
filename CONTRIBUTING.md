<p align="center">
  <img alt="Irori" src="assets/brand/irori-glyph.svg" height="64">
</p>

<h1 align="center">Contributing to Irori</h1>

<p align="center"><b>Pull up a seat and help build Irori.</b></p>

<p align="center">
  <img alt="Built with Rust and GPUI" src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-ff6b2c">
  <img alt="Linux, macOS and Windows" src="https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-ff6b2c">
  <a href="https://discord.gg/SxqY7ExZxY"><img alt="Join the Irori Discord" src="https://img.shields.io/badge/discord-join%20the%20hearth-ff6b2c?logo=discord&logoColor=white"></a>
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-ff6b2c"></a>
</p>

<p align="center">
  <a href="#ways-to-help"><b>Ways to Help</b></a> ·
  <a href="#what-fits-irori"><b>Scope</b></a> ·
  <a href="#local-setup"><b>Local Setup</b></a> ·
  <a href="#how-a-pull-request-lands"><b>PR Guide</b></a> ·
  <a href="#engineering-rulebook-and-ai-tools"><b>Rulebook</b></a> ·
  <a href="#maintainers-and-review-process"><b>Maintainers</b></a>
</p>

Whether you want to fix a Rust bug, test a build on your handheld, polish a translation, or improve a doc paragraph, you are welcome here. Everyone participating in Irori follows our [Code of Conduct](CODE_OF_CONDUCT.md).

> [!CAUTION]
> Found a security bug, credential leak, or unsafe script path? Report it privately through [SECURITY.md](SECURITY.md) instead of opening a public issue or pull request.

## Ways to Help

You do not need to write Rust to make Irori better. Pick whatever matches your skills and time:

| Area | How you can help | Where to start |
| --- | --- | --- |
| 🐛 Bugs & Testing | Reproduce issues, test new builds on Linux, Steam Deck, macOS, or Windows, and share clear steps. | Open a [Bug Report](https://github.com/irori-app/irori/issues/new/choose) (strip any tokens or cookies from logs first). |
| 🌍 Translations | Improve phrasing or keep every shipped locale in sync whenever UI strings change. | Edit flat JSON catalogs under `crates/*/locales/*.json` and run `python3 .github/scripts/pr_rules.py --check-i18n`. |
| 📚 Docs & Website | Clarify guides, fix outdated instructions, or improve [irori.app](https://irori.app). | Edit [README.md](README.md), `docs/`, or `website/`. |
| 🛠️ Code & UI | Fix bugs, improve store protocols, tune performance, or build responsive desktop and Big Screen UX. | Read [AGENTS.md](AGENTS.md) and browse open [Issues](https://github.com/irori-app/irori/issues). |

## What Fits Irori

Irori is a lightweight, native Rust and GPUI game launcher for Linux, macOS, and Windows designed for desktop and Big Screen couch play. It brings multi-store libraries, emulation, mod management, and runtime tuning together around 1-click play, automatic safe defaults, progressive disclosure for advanced controls, and explicit user confirmation before destructive actions, heavy downloads, or community scripts.

| ✅ Fits Irori | ❌ Out of scope |
| --- | --- |
| Native Rust and GPUI screens with near-zero idle CPU and low memory usage. | Parallel UI toolkits or rewrites (Electron, Qt, Kirigami, or embedded web engines inside the main window). |
| Store integrations, legitimate launcher importers, user-supplied direct or magnet downloads, and open preservation tools. | Piracy sources or indexers, cracks, DRM bypasses, or unauthorized game distribution. |
| Focused, first-party features, declarative theme/layout packs, and planned out-of-process extensions ([docs/EXTENSIONS.md](docs/EXTENSIONS.md)). | Unsandboxed in-process script runtimes or native dynamic plugins loaded into `irori`. |
| Local-first privacy with transparent, opt-in integrations. | Telemetry, analytics SDKs, or automatic crash uploaders. |

> [!TIP]
> Thinking about a big new feature or architectural change? Start a thread in [GitHub Discussions](https://github.com/irori-app/irori/discussions) or chat with us on the [Irori Discord](https://discord.gg/SxqY7ExZxY) first so you do not spend hours building something that clashes with existing plans.

### Extension-First vs Core Rust Boundary

New optional capabilities default to out-of-process extensions (`irori-ext-host`) or declarative packs ([docs/EXTENSIONS.md](docs/EXTENSIONS.md)) so the core workspace stays fast to build and easy to maintain over time. Existing first-party stores and features remain in Rust.

| Extension or Pack (default for new integrations) | Core Rust (justify in the PR) |
| --- | --- |
| New game stores or launchers that do not need native OS FFI | Native OS/FFI integrations (Vulkan, Wayland/Win32, sandboxing, DRM/HDR, gamepad `evdev`/XInput) |
| New metadata, wiki, or artwork providers | Wine, Proton, umu, and emulator execution engines |
| New deals, news, or catalog feeds | Shared `crates/ui-kit` primitives and layout engines |
| Optional game-card badges, game-page sections, sidebar pages, or Big Picture shelves | New `irori-ext-host` host API capabilities or hooks required by extensions |
| Themes, palettes, icons, glyphs, sounds, and layout presets | Core data contracts, security boundaries, and offline persistence |

### Store integrations and vendored crates

To keep the workspace maintainable and binary size predictable over time:

- Store integrations (all 12 non-sideload stores) are wired behind optional Cargo features in `crates/irori/Cargo.toml` and route feature-crate access through `irori-services`, `irori-core`, or narrow capability ports in `crates/ui/src/store_ports/` (wired in `crates/irori/src/store_ports/`) instead of adding dependencies from `crates/feature-*` to store or protocol crates (enforced at zero by `.github/scripts/check_architecture.py`).
- Vendored forks excluded from workspace lints (`crates/gpui-pre`, `crates/gpui-pre-apple`, `crates/gpui-pre-linux`, `crates/gpui-pre-windows`, `crates/gpui-pre-wgpu`, `crates/gilrs`, `crates/gilrs-core`, `crates/zed-xim`, `crates/xim-ctext`, and `crates/comet`) must document every local modification in their `PATCHES.md`, keep version parity with `Cargo.lock`, and drop local patches once an upstream release includes the fix.

## Local Setup

Irori uses Rust edition `2024` with the toolchain version pinned in `rust-toolchain.toml`.

| Environment | What you need |
| --- | --- |
| 🐧 Linux | Rust toolchain (`rust-toolchain.toml`) plus GPUI system libraries (Vulkan, Wayland, X11/xcb, `xkbcommon`, `fontconfig`, `freetype`). Add GTK 3 and WebKitGTK 4.1 if you also build `irori-sign-in`. |
| 🍎 macOS | Xcode Command Line Tools and the pinned Rust toolchain (`rust-toolchain.toml`). |
| 🪟 Windows | Visual Studio Build Tools (C++ workload) and the pinned Rust toolchain (`rust-toolchain.toml`). |
| ❄️ Nix | Run `nix develop` for a ready-to-go shell with Rust, system libraries, `cargo-nextest`, `cargo-deny`, `cargo-machete`, `xvfb-run`, and `python3`. |

Build and launch fast during local development with the `quick` profile, or use `--profile dbg` when you need full GDB/LLDB/WinDbg symbols:

```bash
cargo build --locked --profile quick -p irori -p irori-sign-in
cargo run --profile quick -p irori
```

> [!TIP]
> Point `IRORI_HOME` to a scratch directory (for example `IRORI_HOME=/tmp/irori-dev cargo run --profile quick -p irori`) so local experiments never touch your real game library, settings, or logins. Local `cargo clippy`, `cargo test`, and `rust-analyzer` share one unified `target/debug` cache (reserve `--profile ci` for GitHub Actions); share `CARGO_TARGET_DIR` across parallel git worktrees and reclaim stale hashes with `python3 scripts/prune_target.py --dry-run`.

## How a Pull Request Lands

```mermaid
flowchart LR
    I["Idea or Issue"] --> B["Branch (type/short-kebab)"]
    B --> T["Build and Test Locally"]
    T --> P["Open PR (Summary + Shots)"]
    P --> C["CI and Maintainer Review"]
    C --> M["Squash Merge to main"]
```

A few lightweight conventions keep the git history readable and automated checks green (enforced by [`.github/scripts/pr_rules.py`](.github/scripts/pr_rules.py)):

1. Name your branch `<type>/<short-kebab>` (for example `fix/epic-login` or `docs/update-setup`) and match your PR title to `<type>(<scope>): <summary>` or `<type>: <summary>` (72 characters max, lowercase summary, no trailing period).
2. Fill out both sections in [`.github/PULL_REQUEST_TEMPLATE.md`](.github/PULL_REQUEST_TEMPLATE.md): start with `## Plain-language summary` written for players (plain prose, no code blocks) followed by `## Technical details`.
3. Complete the [UI review](#ui-review) for changes affecting the interface.
4. Keep pull requests focused when practical. Pull requests adding more than 1,000 lines of Rust automatically get the advisory `large-pr` label to help reviewers plan their time.

Valid branch and PR types:

| Type | Use for | Type | Use for |
| --- | --- | --- | --- |
| `feat` | New user-facing capability | `i18n` | Translations and locale catalogs only |
| `fix` | Bug fix | `build` | Cargo manifests, dependencies, `packaging/` |
| `perf` | Performance or memory improvement | `ci` | `.github/` workflows and scripts |
| `refactor` | Code restructuring without behavior change | `chore` | Maintenance that fits no other type |
| `docs` | Documentation only | `revert` | Reverting a previous change |
| `test` | Tests only | | |

Before marking a pull request ready for review, run the checks that match what you changed (use `python3 .github/scripts/ci_affected.py --local` to scope `clippy`/`test` to affected crates while iterating):

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --no-fail-fast
python3 .github/scripts/check_agent_docs.py
python3 .github/scripts/check_architecture.py
python3 .github/scripts/check_duplication.py
python3 .github/scripts/check_unused_pub.py
python3 .github/scripts/catalog.py --check-index
python3 .github/scripts/check_security_domains.py
python3 .github/scripts/pr_rules.py --check-i18n
```

On headless Linux, prefix `cargo test` with `xvfb-run -a`. See [AGENTS.md](AGENTS.md#verification-commands-and-pull-request-gate) for the complete verification matrix (`cargo deny check`, packaging tests, Nix flake builds, and UI capture commands).

## UI review

Follow the [component guide](.agents/skills/irori-gpui-ui/SKILL.md) when
designing and reviewing controls, menus, popovers, dialogs and full screens.
Use the **UI review** section from the [template](.github/PULL_REQUEST_TEMPLATE.md).
Keep its headings and checklist wording. Fill in the results on the same line
as **Tests run:**. Name the command or manual scenario and its outcome.

- Compare the same task on the base and proposed versions. Include distinct
  HTTPS Markdown images, HTML images or GitHub attachment links under
  **Before** and **After**. Show both themes at affected sizes including
  16:10, 16:9, 21:9, 32:9 and narrow windows. Use
  `website/scripts/screenshots/pr_shot.sh` with an isolated `IRORI_HOME`.
  Attach captures to the PR and keep them out of the repository.
- For a change with no visual effect, request the `no-visual-change` label,
  explain **Why unchanged:** on its own line, and supply the checklist and
  test results. Another maintainer listed on the default `*` line of the base
  branch's [CODEOWNERS](.github/CODEOWNERS) must approve the current commit.
  A new commit requires fresh approval. Dismissal or a later request for
  changes from that reviewer removes their approval. All required tests still run.
- Drafts get feedback. The required `names` check blocks incomplete submissions
  once ready. It covers feature and shared UI source, the desktop shell,
  theme and brand assets, and website source. Include UI review for visual
  effects elsewhere too. Pure translation changes use the localization checks.
  The check reads the description without downloading attachments. Reviewers
  must verify the images, test results, copy, interaction cost and recovery.
  If a review event is delayed, re-run the check on the current revision.

## Engineering Rulebook and AI Tools

[AGENTS.md](AGENTS.md) is the canonical engineering rulebook for both human contributors and AI coding tools. Read it before writing code: it covers our five-layer crate DAG ([docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)), runtime footprint rules, responsive UI constraints across Steam Deck (`1280x800` `16:10`), `16:9`, `21:9`, and `32:9`, locale catalog parity across `crates/*/locales/*.json`, and deterministic offline testing.

> [!IMPORTANT]
> AI coding tools are welcome, but every contributor remains personally responsible for every line in their diff. Read and understand what you submit, verify behavior on real hardware, and clearly note in the PR description any platforms or flows you could not test directly.

## Maintainers and Review Process

All changes land on `main` via linear squash-merged pull requests that pass all required CI and Nix checks plus `.github/scripts/pr_rules.py`. Community pull requests are reviewed by an active maintainer via `.github/CODEOWNERS`.

| Maintainer | Role | Focus areas |
| --- | --- | --- |
| `@countradooku` | Project creator and maintainer | Core architecture, store protocols, runtime management, releases, packaging |
| `@EdwardTheBanker` | Maintainer | UI and UX, account and sign-in flows, governance, documentation, issue triage |

## License

Irori is licensed under the [GNU General Public License v3.0 or later](LICENSE) (`GPL-3.0-or-later`). By contributing, you agree that your contribution is licensed under `GPL-3.0-or-later`.

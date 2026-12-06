# GitHub Copilot Instructions

Follow [AGENTS.md](../AGENTS.md) as Irori's authoritative engineering contract before proposing or writing code.

## Required reading order

1. Read [AGENTS.md](../AGENTS.md) for Click-and-Play vision, tie-breaker order, verification commands, invariants, and efficiency rules.
2. Load only needed domain docs:
   - [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md), [docs/GRAPHS.md](../docs/GRAPHS.md): crates, services, stores, launch, engines, mods, splits, Mermaid.
   - [DESIGN.md](../DESIGN.md), [docs/UI_CONVENTIONS.md](../docs/UI_CONVENTIONS.md), [docs/TRANSLATING.md](../docs/TRANSLATING.md): tokens, GPUI / `gpui-kit = "0.8.0"`, themes, layout, i18n, Big Picture.
   - [docs/PERFORMANCE.md](../docs/PERFORMANCE.md): virtualization, caches, startup budgets, profiling.
   - [docs/PLATFORMS.md](../docs/PLATFORMS.md), [docs/DESKTOP_THEMING.md](../docs/DESKTOP_THEMING.md), [docs/OVERLAY_AND_CAPTURE.md](../docs/OVERLAY_AND_CAPTURE.md), [docs/RUNTIME_AND_STORES.md](../docs/RUNTIME_AND_STORES.md), [docs/FEATURES.md](../docs/FEATURES.md), [docs/RELEASING.md](../docs/RELEASING.md), [docs/RELEASE_QA.md](../docs/RELEASE_QA.md): OS paths, theming, overlay, runtime/stores, features, releases.
   - [docs/PROMPTING_PLAYBOOK.md](../docs/PROMPTING_PLAYBOOK.md), [SECURITY.md](../SECURITY.md), [fuzz/README.md](../fuzz/README.md): context hygiene, domains/helpers, parser fuzzers.
3. Load matching task skills:
   - [irori-submodule-refactor](../.agents/skills/irori-submodule-refactor/SKILL.md): `.rs` splits >600-800 lines, safe simplification.
   - [irori-gpui-ui](../.agents/skills/irori-gpui-ui/SKILL.md): GPUI views, dialogs, controller focus, UI tests.
   - [irori-i18n](../.agents/skills/irori-i18n/SKILL.md): `en.json` keys and `{placeholder}` checks.
   - [irori-store-protocol](../.agents/skills/irori-store-protocol/SKILL.md): `crates/store-*`, protocols, `irori-secrets`, `TestServer`.
   - [irori-runtime-launch](../.agents/skills/irori-runtime-launch/SKILL.md): Wine/Proton/umu, sandbox, emulators, Lutris scripts.
   - [irori-pr-checks](../.agents/skills/irori-pr-checks/SKILL.md): pre-PR checks, Issues, PR summaries.
   - [irori-adversarial-review](../.agents/skills/irori-adversarial-review/SKILL.md): Elephant/Goldfish spec and diff audit.
   - [irori-debug-tdd](../.agents/skills/irori-debug-tdd/SKILL.md): root-cause debugging and offline regression TDD.
   - [irori-release-website](../.agents/skills/irori-release-website/SKILL.md): `website/`, `README.md`, `docs/FEATURES.md` on releases.
   - [irori-packaging-ci](../.agents/skills/irori-packaging-ci/SKILL.md): `packaging/`, manifests, CI/release workflows.

## Non-negotiable checks

- Run `cargo fmt --all -- --check`, targeted `-p <crate>` clippy (`--all-targets --profile ci -- -D warnings`) and tests while iterating, and `--workspace` (`xvfb-run -a` on headless Linux) for shared crates or before opening a PR.
- Run `python3 -m unittest discover -s .github/scripts -p "test_*.py"` and `python3 .github/scripts/check_agent_docs.py`.
- Validate the PR body file with `python3 .github/scripts/pr_rules.py` (`## Plain-language summary` before `## Technical details`; PRs over 1,500 added `*.rs` lines are auto-labeled `large-pr` without blocking) before `gh pr create`.
- Preview meaningful visual changes in `/tmp/irori-mockup-<slug>.html` (dark/light + 5 aspect ratios, `DESIGN.md` tokens) before compiling Rust, and verify dark/light screenshots (`pr_shot.sh --preset`; never commit mockups or PNGs).
- Keep `[lints] workspace = true` (`unsafe_code = "forbid"` in 42/48 crates, `unwrap_used = "deny"`), avoid unchecked UTF-8 byte slicing (`&s[a..b]`) and `/usr/bin/true` in tests, and keep offline tests passing on Linux, macOS, and Windows.

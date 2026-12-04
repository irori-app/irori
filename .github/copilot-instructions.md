# GitHub Copilot Instructions

Follow [AGENTS.md](../AGENTS.md) as the authoritative engineering contract for Irori before proposing or writing any code.

## Required reading order

1. Read [AGENTS.md](../AGENTS.md) for Click-and-Play vision, tie-breaker order, verification commands, invariants, and efficiency rules.
2. Load only needed domain docs:
   - [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md), [docs/GRAPHS.md](../docs/GRAPHS.md): crates, services, stores, launch, engines, mods, splits, Mermaid.
   - [DESIGN.md](../DESIGN.md), [docs/UI_CONVENTIONS.md](../docs/UI_CONVENTIONS.md), [docs/TRANSLATING.md](../docs/TRANSLATING.md): tokens, GPUI / `gpui-kit = "0.8.0"`, themes, layout, i18n, Big Picture.
   - [docs/PERFORMANCE.md](../docs/PERFORMANCE.md): virtualization, caches, startup budgets, profiling.
   - [docs/PLATFORMS.md](../docs/PLATFORMS.md), [docs/DESKTOP_THEMING.md](../docs/DESKTOP_THEMING.md), [docs/OVERLAY_AND_CAPTURE.md](../docs/OVERLAY_AND_CAPTURE.md), [docs/RUNTIME_AND_STORES.md](../docs/RUNTIME_AND_STORES.md), [docs/FEATURES.md](../docs/FEATURES.md), [docs/RELEASING.md](../docs/RELEASING.md), [docs/RELEASE_QA.md](../docs/RELEASE_QA.md): OS paths, theming, overlay/capture, runtime/GPU/stores, features, releases.
   - [docs/PROMPTING_PLAYBOOK.md](../docs/PROMPTING_PLAYBOOK.md): context hygiene, model routing, diff audits.
   - [SECURITY.md](../SECURITY.md): external domains, paths outside `Paths`, spawned helpers.
3. Load matching task skills:
   - [irori-submodule-refactor](../.agents/skills/irori-submodule-refactor/SKILL.md): split `.rs` files >600–800 lines.
   - [irori-gpui-ui](../.agents/skills/irori-gpui-ui/SKILL.md): GPUI views, dialogs, controller focus, UI tests.
   - [irori-i18n](../.agents/skills/irori-i18n/SKILL.md): `en.json` keys and `{placeholder}` checks.
   - [irori-store-protocol](../.agents/skills/irori-store-protocol/SKILL.md): `crates/store-*`, protocols, `irori-secrets`, `TestServer`.
   - [irori-runtime-launch](../.agents/skills/irori-runtime-launch/SKILL.md): Wine/Proton/umu, sandbox, emulators, Lutris scripts.
   - [irori-pr-checks](../.agents/skills/irori-pr-checks/SKILL.md): pre-PR checks, Issues, PR summaries.
   - [irori-adversarial-review](../.agents/skills/irori-adversarial-review/SKILL.md): Elephant/Goldfish spec and diff audit.
   - [irori-debug-tdd](../.agents/skills/irori-debug-tdd/SKILL.md): root-cause debugging and offline regression TDD.
   - [irori-release-website](../.agents/skills/irori-release-website/SKILL.md): `website/`, `README.md`, `docs/FEATURES.md` on releases.
   - [irori-packaging-ci](../.agents/skills/irori-packaging-ci/SKILL.md): `packaging/`, release manifests, CI/release workflows.

## Non-negotiable checks before finishing

- Run `cargo fmt --all -- --check`.
- Run targeted `-p <crate>` clippy (`--all-targets --profile ci -- -D warnings`) and tests while iterating; run `--workspace` (`xvfb-run -a` on headless Linux) when touching shared crates or before opening a PR.
- Run `python3 -m unittest discover -s .github/scripts -p "test_*.py"` and `python3 .github/scripts/check_agent_docs.py`.
- Save the PR body to a file, run `python3 .github/scripts/pr_rules.py --title "..." --head "..." --base-sha "$(git merge-base origin/main HEAD)" --head-sha HEAD --body-file <file>` (`## Plain-language summary` before `## Technical details`, `<= 1,500` added `*.rs` lines), and pass `--body-file` to `gh pr create` only after `OK`.
- Preview meaningful visual changes in `/tmp/irori-mockup-<slug>.html` (dark/light + `16:9`/`21:9`/`16:10`/`32:9`/narrow switcher + key states) before compiling Rust, and verify dark/light screenshots across affected aspect ratios (`pr_shot.sh --preset`; never commit mockups or PR PNGs).
- Keep changes offline-tested, panic-free in production paths, and passing on Linux, macOS, and Windows (including `packaging/test_*.py` platform skips and isolated test state).

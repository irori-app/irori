<!--
Title: <type>(<scope>): <summary>, matching branch <type>/<kebab-name> (<= 72 chars, lower-case summary, no trailing period).
Valid types: feat, fix, perf, refactor, docs, test, i18n, build, ci, chore, revert.
Enforced by .github/scripts/pr_rules.py. Read AGENTS.md before opening a pull request.
-->

## Plain-language summary

<!-- 2 to 4 plain sentences explaining what changed for end users, with zero code blocks or jargon. Link issues as "Fixes #123". -->

## Technical details

<!-- Why this approach, touched crates/modules, and edge cases covered. -->

## Verification

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings`
- [ ] `xvfb-run -a cargo test --locked --workspace --no-fail-fast --profile ci` (or `-p <package> --profile ci` while iterating; omit `xvfb-run -a` on macOS, Windows, or active Linux displays)
- [ ] `cargo deny check` (required when `Cargo.toml`, `Cargo.lock`, or `deny.toml` changed)
- [ ] `python3 -m unittest discover -s packaging -p "test_*.py"` (required when `packaging/` changed)
- [ ] `python3 -m unittest discover -s .github/scripts -p "test_*.py"`
- [ ] `python3 .github/scripts/check_agent_docs.py` and `python3 .github/scripts/check_security_domains.py`
- [ ] Exercised the built app on real hardware: <!-- state what you tested and on which OS -->

Platforms and viewports verified (and any not verified directly): <!-- Linux (Wayland/X11/Steam Deck 1280x800) / macOS / Windows; 16:10, 16:9, 21:9 -->

## Guardrails Checklist

- [ ] Architecture and safety (`AGENTS.md`, `docs/ARCHITECTURE.md`): respected five-layer crate boundaries, kept `[lints] workspace = true` (`unsafe_code = "forbid"`), used zero production `.unwrap()`/`.expect()`/`[i]`/raw UTF-8 byte slices, sealed credentials in `irori-secrets`, and guarded recursive deletes with `fs_guard::ensure_deletable` (`crates/core/src/fs_guard.rs`)
- [ ] Low hardware footprint: added zero idle polling loops, ran zero `std::fs`/SQLite/keyring/network/subprocess calls on the GPUI UI thread (`irori_ui::run` / `spawn_blocking`), kept caches bounded (`LruImageCache::new`), and virtualized lists past ~50 items
- [ ] Responsive UI: sized from `irori_ui::style::visible_size(window)` (never `window.viewport_size()`), registered desktop focus zones (`irori_ui::focus_zones::register_zone`), and verified light and dark themes across Steam Deck (`1280x800` `16:10`, 100%-200% scale, D-pad/gamepad focus), standard `16:9` (`1080p`/`1440p`/`4K`, `1440x900` default, down to `960x600`/`800x540` narrow), and ultrawide `21:9` (`2560x1080`/`3440x1440`) without stretched grids or clipped modals
- [ ] 19-language localization: added zero hardcoded UI strings in Rust (`t()`/`t_args()`), and updated all 19 `<lang>.json` files in `crates/<crate>/locales/*.json` with matching `snake_case` `{placeholders}` whenever UI keys were added, edited, or removed
- [ ] Transparency and docs: updated `SECURITY.md` (new external domains or subprocesses), `THIRD-PARTY-NOTICES.md` (vendored code or assets), `docs/ARCHITECTURE.md` (workspace crates or DAG), and disclosed any AI assistance with manual verification

## Screenshots

<!-- Required when UI or UX changed: attach before-and-after light and dark captures across affected aspect ratios (`website/scripts/screenshots/pr_shot.sh --preset matrix target/quick/irori irori://library /tmp/irori-shots` in an isolated IRORI_HOME; never commit PNGs, and if opening via `gh pr create --draft` from CLI, list the `/tmp/...` screenshot paths for a human reviewer to attach before marking ready for review). Delete this section only for non-UI PRs. -->

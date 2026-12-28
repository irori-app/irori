<!--
Title: <type>(<scope>): <summary>, matching branch <type>/<short-kebab> (<= 72 chars, lowercase summary, no trailing period).
Types: feat, fix, perf, refactor, docs, test, i18n, build, ci, chore, revert.
Enforced by .github/scripts/pr_rules.py. Read AGENTS.md before opening a PR.
-->

## Plain-language summary

<!-- 2 to 4 plain sentences for players explaining what changed, with zero code blocks. Link issues as "Fixes #123". -->

## Technical details

<!-- Why this approach, touched crates/modules, and edge cases covered. -->

## Verification

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings`
- [ ] `xvfb-run -a cargo test --locked --workspace --no-fail-fast --profile ci` (omit `xvfb-run -a` outside headless Linux)
- [ ] `cargo deny check` (when `Cargo.toml`, `Cargo.lock`, or `deny.toml` changed)
- [ ] `python3 -m unittest discover -s packaging -p "test_*.py"` (when `packaging/` changed)
- [ ] `python3 -m unittest discover -s .github/scripts -p "test_*.py"`
- [ ] `cargo machete`, `python3 .github/scripts/check_architecture.py`, `check_agent_docs.py`, `check_security_domains.py`, and `pr_rules.py --check-i18n`
- [ ] Exercised on real hardware: <!-- what you tested and on which OS -->

Platforms and viewports verified (and any not verified directly): <!-- Linux / Steam Deck (16:10) / macOS / Windows; 16:9, 21:9, 32:9 -->

## Guardrails Checklist

- [ ] Architecture, reuse, and safety (`AGENTS.md`, `docs/ARCHITECTURE.md`): five-layer crate DAG respected, existing primitives reused before adding helpers/widgets, `[lints] workspace = true` (`unsafe_code = "deny"`) kept, zero production `.unwrap()`/`.expect()` or new lint suppressions, secrets in `irori-secrets`, recursive deletes via `fs_guard` (`crates/core-io/src/fs_guard.rs`)
- [ ] Low hardware footprint: zero idle polling, no blocking FS/SQLite/network/subprocess work on the GPUI UI thread (`irori_ui::run`), bounded caches (`LruImageCache::new`), virtualized long lists
- [ ] Responsive UI: sized via `irori_ui::style::visible_size(window)`, focus zones registered (`irori_ui::focus_zones::register_zone`), verified dark and light across `16:10` (Steam Deck `1280x800`), `16:9`, `21:9`, `32:9`, and narrow windows
- [ ] Localization: zero hardcoded UI strings in Rust (`t()`/`t_args()`), all shipped `<lang>.json` catalogs updated with matching `{placeholders}`
- [ ] Transparency and docs: updated `SECURITY.md`, `THIRD-PARTY-NOTICES.md`, `docs/ARCHITECTURE.md`, or `docs/FEATURE_MAP.md` if needed, and disclosed any AI assistance with manual verification

## UI review

<!-- Required for UI changes. Delete this section for unrelated changes.
Check each item after testing. Document limits and untested devices in Verification.
For no-visual-change, keep the checklist, tests and reason. Only the captures are waived. -->

- [ ] Existing actions and saved choices preserved
- [ ] Copy, states and recovery reviewed
- [ ] Keyboard, focus and applicable controller paths checked
- [ ] Themes, scaling and affected viewports checked

Tests run: <!-- Name the relevant tests and results on this line. -->

Why unchanged: <!-- Only for the no-visual-change label. Explain why on this line. -->

<!-- Compare clicks, scrolling and focus for the same task. Explain any increase.
Attach distinct images or recordings for both stages. Cover light and dark themes
and affected sizes. See CONTRIBUTING.md and the GPUI component guide. -->

### Before

### After

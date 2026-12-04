---
name: irori-release-website
description: Audit and update the public website (website/), README.md, and docs/FEATURES.md whenever preparing or cutting a new Irori release so screenshots, copy, feature cards, comparisons, and download links stay in sync.
---

# Release Website and Docs Sync

Load this skill whenever you prepare a new release (`vX.Y.Z`), bump `Cargo.toml`, or land user-facing UI, store, runtime, emulator, or packaging changes before a release.

## When updates are needed

Inspect commits since the previous release tag first:

```bash
git log "$(git describe --tags --abbrev=0)..HEAD" --oneline
```

Update `website/`, `README.md`, and `docs/FEATURES.md` before or alongside the release when any of the following changed:

1. Visible UI layout changes (topbar, sidebar, Library header, Game Page, Big Picture, Settings, or Downloads).
2. New or expanded user-facing features (stores, launchers, PC Recompilations, emulators, Wine/Proton families, HUD/upscaler tools, or download protocols).
3. Install methods, packaging channels, Flathub/AUR/winget/COPR status, or release asset filenames in `.github/workflows/release.yml` and `.github/workflows/publish.yml`.
4. Verified changes to competitor feature support listed in `website/src/data/compare.ts`.

If a patch release only contains internal bug fixes with zero UI, copy, or packaging impact, explicitly note that `website/` was audited and required no changes in the release PR description.

## Website audit checklist

Check each file in `website/` against the release diff:

1. Shared metadata in `website/src/data/site.ts`:
   - `STORES` (Home store lattice), `SYSTEMS` (emulator badges), `SCREENS` (gallery entries and `light` variant flags), `BIG_PICTURE_SHOTS` (handheld themes and accent colors), and `INSTALL` commands.
2. Interactive tour pins in `website/src/data/hotspots.ts`:
   - Recalibrate the 7 `(x, y)` percentage points whenever `website/public/screenshots/library.webp` changes so no pin covers labels or points at removed controls.
3. Comparisons in `website/src/data/compare.ts` and `website/src/content/compare/en/`:
   - Update rows honestly using only verified facts from each launcher's current documentation, and update `compare.checked` in `website/src/i18n/en.ts`.
4. Interface copy in `website/src/i18n/en.ts` and icons in `website/src/lib/icons.ts`:
   - Keep `screens` keys in 1-to-1 parity with `SCREENS`, `hotspots` length equal to `TOUR.points`, hero ticks accurate, and download notes aligned with `docs/RELEASING.md`.
5. Feature pages in `website/src/content/features/en/`:
   - Keep every frontmatter `description` at or under 165 characters (enforced by `website/src/content.config.ts`), verify every `icon:` exists in `website/src/lib/icons.ts` and every `screen:` exists in `SCREENS`, and keep a balanced card count on Home (`3`-column desktop grid).
6. Screenshots in `website/public/screenshots/`:
   - Desktop screens require `2880x1800` (`@2x.webp`) and `1440x900` (`.webp`), plus `light-*` pairs when `light: true`.
   - Big Picture handheld screens in `website/public/screenshots/bigpicture/` require `2560x1600` (`@2x.webp`) and `1280x800` (`.webp`), including `details` and `osk` for the interactive `website/src/components/Handheld.vue` controls.
   - Never commit personal account usernames, emails, or real local paths; mask handles cleanly or capture from a scratch `IRORI_HOME` (`website/scripts/screenshots/pr_shot.sh`).
7. README and feature reference:
   - Keep `README.md` top download links in parity with `.github/workflows/publish.yml` and update `docs/FEATURES.md` when visible capabilities change.

## Copywriting and visual craft rules

- Write plain, direct, active English matching Irori's calm voice, leading headings with clear player benefits rather than raw internal specs.
- Never invent benchmarks, download counts, or competitor claims. Keep measured benchmark numbers tied to `docs/BENCHMARKS.md`.
- Avoid em dashes, en dashes, decorative emojis in headings or lists, and marketing buzzwords.
- Keep `website/` layout and styling aligned with `DESIGN.md` (Washi Day and Sumi Night tokens from `website/src/styles/global.css`), crisp: at most 3 body font-size steps below the hero, zero `ALL CAPS` eyebrow kickers or non-interactive decorative chips/badges, zero nested card-in-card cages, at most one primary CTA button per section, explicit CSS transition properties (`140ms` to `240ms`, never `transition: all`), and `@media (prefers-reduced-motion: reduce)` honored everywhere.

## Verification commands

Run all applicable checks before opening or updating the release or website PR:

```bash
# 1. Website type check and full static build
cd website && bun install --frozen-lockfile && bun run build

# 2. Agent documentation and repo path check
cd .. && python3 .github/scripts/check_agent_docs.py

# 3. PR metadata and body validation (save PR body to /tmp/pr_body.md first)
python3 .github/scripts/pr_rules.py \
  --title "docs(website): refresh screenshots and features for 1.5.0" \
  --head "docs/website-release" \
  --base "main" \
  --base-sha "$(git merge-base origin/main HEAD)" \
  --head-sha HEAD \
  --body-file /tmp/pr_body.md
```

When UI or layout changed, start `bun run preview` inside `website/` and visually inspect the rendered Home page, interactive Tour hotspots, `website/src/components/Handheld.vue`, Compare table, and `/features/#screenshots` dark and light tabs across `16:9` desktop, `21:9` ultrawide, `16:10` laptop, and `390x844` mobile viewports before pushing.

## Few-shot examples

<example>
<input>
Task: Prepare release v1.5.0 which adds a new store integration and updates the Downloads screen layout.
</input>
<output>
1. Inspect `git log v1.4.1..HEAD --oneline` and confirm the new store and Downloads redesign affect `website/`, `README.md`, and `docs/FEATURES.md`.
2. Recapture `downloads.webp`, `downloads@2x.webp`, `light-downloads.webp`, and `light-downloads@2x.webp` in `website/public/screenshots/`.
3. Update `STORES` in `website/src/data/site.ts`, store notes and screen captions in `website/src/i18n/en.ts`, `website/src/content/features/en/stores.md`, `website/src/content/features/en/downloads.md`, and `website/src/data/compare.ts`.
4. Run `bun install --frozen-lockfile && bun run build` in `website/`, visually inspect the local preview, run `python3 .github/scripts/check_agent_docs.py`, validate the PR body with `.github/scripts/pr_rules.py`, and push the `docs/website-release` PR alongside the release.
</output>
</example>

<example>
<input>
Task: Prepare patch release v1.4.2 which only fixes an internal Wayland focus race in `crates/irori`.
</input>
<output>
1. Inspect `git log v1.4.1..HEAD --oneline`: only an internal Wayland focus fix landed, with no UI layout, feature, or packaging changes.
2. Confirm no updates are needed in `website/`, `README.md`, or `docs/FEATURES.md` (the website hero version badge pulls the latest GitHub release automatically on build).
3. Note in the release PR `## Technical details` that `website/` was audited under `.agents/skills/irori-release-website/SKILL.md` and needed no changes for v1.4.2.
</output>
</example>

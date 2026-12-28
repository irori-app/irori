# Irori website

The project's site at [irori.app](https://irori.app): static pages prerendered by
[Astro](https://astro.build), with Vue 3 for the few interactive parts (install tabs, the
screenshot gallery), Tailwind CSS 4 and shadcn-vue components (`src/components/ui`, copied
from the shadcn-vue registry and owned here). Every page is plain HTML with its own title,
description, canonical address, Open Graph image, breadcrumbs and structured data.

```bash
bun install
bun dev       # http://localhost:4321
bun run build # type-checks with astro check, then writes dist/
```

The build reads Irori's releases and star count from the GitHub API, once each. Without
network access it still succeeds: the changelog says the notes couldn't be loaded and the
star count is filled in by the visitor's browser. Set `GITHUB_TOKEN` to raise the API's
rate limit when building often (60 requests an hour without one).

## Layout

| Path | Holds |
| --- | --- |
| `src/pages/` | Routes. Each file only renders a view for one language |
| `src/views/` | The pages themselves, taking a `locale` |
| `src/layouts/Base.astro` | Head tags, navigation, footer and the motion script, on every page |
| `src/layouts/Article.astro` | Features, guides, comparisons and docs: breadcrumbs, table of contents, related pages |
| `src/content/<section>/<locale>/*.md` | The long-form pages, with their front matter checked by `src/content.config.ts` |
| `src/i18n/` | Languages (`config.ts`) and every interface string (`en.ts`) |
| `src/data/` | Facts the pages share: install commands, stores, measured numbers, the comparison table, covers and the tour's points |
| `src/lib/` | Build-time helpers: GitHub releases, Open Graph images, the cover drawings, the page list, motion |
| `src/pages/og/[...key].png.ts` | One 1200 × 630 Open Graph image per page, drawn with satori and resvg |
| `src/pages/covers/[slug].svg.ts` | The demo covers on the home page, drawn as SVG |

Facts on the site come from the repository's `README.md`, `AGENTS.md`, and
`docs/ARCHITECTURE.md`. Keep them in step when Irori changes, and don't state anything the
app doesn't do. Comparisons with other launchers rely on those projects' own documentation;
update the date in `compare.checked` when you check them again.

## Adding a page

Add a Markdown file under `src/content/<section>/en/`; its route, sitemap entry, Open Graph
image and section index card follow from it. Descriptions are at most 165 characters.

## Adding a language

1. Add the locale to `LOCALES` in `src/i18n/config.ts` and to `i18n.locales` in
   `astro.config.mjs`, with its tags in `LANG_TAGS`.
2. Copy `src/i18n/en.ts` to `<locale>.ts`, translate it and register it in `DICTIONARIES`;
   its type is `Dictionary`, so a missing string fails the build.
3. Add `src/pages/[lang]/…` routes whose `getStaticPaths` lists the new locales and render
   the same views with `locale={lang}`, and translate the Markdown into
   `src/content/<section>/<locale>/`.
4. Translate `src/data/compare.ts`'s rows, the one table whose words live outside the
   dictionaries.

Internal links go through `localePath`, and every page already lists its translations with
`hreflang`.

## Motion

The hero's cover wall, the screenshot tour, counters, the stats card and section reveals are
CSS animations and a few small scripts (`src/lib/motion.ts` and each component's own
`<script>`), with no animation library. Everything stands still for visitors who ask for
reduced motion, and the cover wall has a visible pause button and stops when it scrolls off
screen. Content is in the HTML from the start, so nothing depends on a script to be read.

## Screenshots and covers

`public/screenshots/` holds the app's screens, as WebP at 1440 and 2880 pixels wide,
dark and (`light-` prefix) light. They come from the Linux release build running on a demo
library of real games with their store art, and invented play time and accounts, so no
personal data appears in them. Never replace them with captures of your own library or
real folder paths. `library.png`, `game.png`, `bigpicture.png` and `downloads.png` are PNG
copies of the 1440-pixel screens for Linux software centres, because AppStream expects PNG
or JPEG (`packaging/linux/*.metainfo.xml`); regenerate them when those screens change.

`scripts/screenshots/` makes them again, on Linux with Xvfb, xdotool, ImageMagick, `cwebp`
and ffmpeg (for the trailers on game pages):

```bash
python3 scripts/screenshots/seed_demo.py src/data/game-covers.json ~/irori-demo /home/alex/Games
scripts/screenshots/capture.sh ../target/release/irori ~/irori-demo out
```

`seed_demo.py` writes the demo library into a fresh `IRORI_HOME`: the games of
`src/data/game-covers.json` split between Epic and GOG accounts named Alex, invented play time
and sessions, and each game linked to its Steam app so its page fills from Steam's store page.
`capture.sh` runs Irori at 2× on its own X server, with `HOME` set to `/home/alex` (which must
exist) so no real user name shows in a path, and writes every screen as WebP at both sizes. Pass
a screen's name as a fourth argument to take that one alone. Then `dwebp` the four PNG copies,
and render `bigpicture-handheld.webp` (the README's handheld) from the built site with
`scripts/screenshots/handheld.mjs`, which says how in its header.

The cover walls (the home page's hero, and the bands on `/features/` and `/download/`) show
real game covers, to illustrate the games Irori runs; the footer credits their publishers.
The list is `src/data/game-covers.json` (title, Steam app id, file name). To change it, edit
the list and run:

```bash
bun covers              # fetch covers that are missing, and their accent colours
bun covers --force      # fetch them all again
```

`scripts/fetch-covers.mjs` downloads each cover once from Steam's public library art, cuts it
to 2:3 and stores AVIF and WebP at 300 and 600 pixels wide in `public/covers/games/`, which
is committed. The site serves these files itself and never loads anything from Steam. The
script fails, naming the game, when an app id has no image. Keep the list to games Irori can
run, and to cover art only.

If any listed cover is missing its files, the walls fall back to the demo library's drawn
covers (`src/data/covers.ts`, drawn by `src/pages/covers/[slug].svg.ts`), which the stats card
also uses. The tour's numbered points are percentages of the screenshot in
`src/data/hotspots.ts`; change `screen` and move the points to use another screenshot, and keep
their texts (`hotspots` in the dictionary) in the same order.

Fonts are self-hosted from Fontsource (Latin subsets only): Zen Maru Gothic for
headings, Zen Kaku Gothic New for text and M PLUS 1 Code for commands and figures.

## Deploying with Coolify

Create an application from this repository with the **Dockerfile** build pack, base
directory `/website`, port **80** and the domain **https://irori.app**. The image builds
the site and serves `dist/` with Caddy; Coolify's proxy adds TLS and the domain. Pages are
folders with an `index.html`, so Caddy needs no rewrites, and unknown addresses get
`404.html` with a 404 status. Add `GITHUB_TOKEN` as a build variable if builds hit GitHub's
rate limit.

## Reviewing a theme or extension change

The author updates the relevant task in `src/data/handbook.json`, both languages and the affected examples in the same pull request. A matching path in `src/data/pack-fields.json` identifies the editor label, format, surface, valid input, default and precedence. Use `manifest.json` for controls that require editing a file. A screenshot names the surface. Include before and after captures of the actual effect in the pull request. State which build and revision produced them. Keep unreleased paths behind the preview filter. Promote them only when a tagged build supports the guide.

Keep the host cases in `src/data/host.json`. After editing the event fixtures, run `cp ../crates/extensions/fixtures/hooks.json src/data/hooks.json` from this directory. The Docker context only contains this directory. CI compares the files, verifies all example arguments and internal links, and checks every screenshot and download. The Rust tests run the event examples in the helper and exercise host methods with temporary data. Run `bun run build` and `bun scripts/check-addons.ts --built` here. Build the matching helper before running the extension tests from the repository root.

A second reviewer follows each changed tutorial in a clean profile without private data. Check the English and Brazilian Portuguese anchors, a narrow viewport, 200% zoom, a keyboard, reduced motion and the printout. Record the browser, app version, screen, device and unexpected results. Check each lab download with `irori pack check --hub DIRECTORY` and import it in the app. Compare the actual result with the reference screen. Leave unsupported examples in preview.

### Five-minute first theme study

Use a build with Theme Studio and the matching preview site. Supply two clean profiles and a fictional library on the same device. Verify the second profile has no saved appearance override. Recruit five people who have never created a theme. Ask permission to time the task and note where they hesitate. Use participant numbers without names, accounts or screenshots of personal files.

Give each person only the start link in their language and this task.

> Create a theme, change a color, export it, then import the ZIP in the other profile and show the same color. Use the site and the app without a terminal.

Start the clock when the initial page opens. Stop it when the imported theme is visible, or after five minutes. Count an assisted attempt as unsuccessful and record the first point of confusion before intervening. A successful import with a different effective color needs investigation. Use a new sheet for each revision.

| Participant | Language and input device | First difficulty | ZIP exported at | Correct import at | Assisted | Pass |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | | | | | | |
| 2 | | | | | | |
| 3 | | | | | | |
| 4 | | | | | | |
| 5 | | | | | | |

Record app revision, page revision, device, reviewer and date next to the sheet. A pass requires at least four unassisted successes within 300 seconds. If fewer succeed, revise the confusing step, repeat with five new participants and report both rounds. Automated tests cannot establish this result.

### Try the layout and motion examples

At `/docs/addons/#lab` or `/docs/addons/pt-br/#lab`, select Cinema, then Compact. Verify the first shelf changes from Continue playing to Installed and that the original side stays still. Use Tab to reach Move focus, then Space twice. Only the sample selection changes. Repeat with reduced motion and forced colours. Open the JSON and check that the Big Screen Home and Desktop Quick Access hints are independent. Restore the defaults and confirm both optional sections disappear.

Run `bun scripts/check-addons.ts --emit=/tmp/irori-lab-samples` from this directory with a **new** output directory to materialize the 162 combinations of the two palettes, three shapes, three focus styles, three layouts and three transition settings. Build the matching client with native layout support. Check a sample with `irori pack check /tmp/irori-lab-samples/161 --hub`, build with `irori pack build /tmp/irori-lab-samples/161 --output aurora.irori-pack.zip`, then check the archive. Each example uses the same Aurora identity, so use separate disposable profiles for installation comparisons. The first and last folders are the default and the Compact/Tint endpoints. **Home groups** and **Overlay transitions** are opt-in. No sample may turn either setting on.

### Browser regression

Serve the built site at `http://localhost:8080` with the same container used in the Website workflow. With Node 24 and matching Chrome and ChromeDriver on PATH, run `node scripts/check-browser.mjs` from `website/`. The test starts an ephemeral browser profile on a local driver, edits both language versions by keyboard and compares the export with the displayed JSON. Check `browser-check/` for the normal and invalid states. Website CI keeps these images in the `addon-lab` artifact for seven days. The test uses the built-in sample and never imports visitor files.

### Single-property comparisons

Run `bun scripts/check-addons.ts --fields=/tmp/irori-solstice` with a new output directory. Each numbered folder holds a complete Desktop or Big Screen manifest for the matching native comparison. Run the pack check and build commands from the guide, check the ZIP, install in a disposable profile, then remove it. Use the original Solstice seed from `src/data/field-examples.ts` to compare. The game artwork is deliberately absent from the package.

The Desktop reference uses a native GPUI component view with a light system preference, a dark seed, a two-column layout, a focused Library item, two actions, a resting outline and a popover. This isolates the components from the surrounding window. Record each control with and without one edit. For the game accent, use the actual game page with local fictional art. Edit the sample, both descriptions and related captures together. The checker catches missing, identical and mismatched comparisons, including the download links in both builds.

For Big Screen, use the matching Home scene in `src/data/screen-examples.ts`. Keep the game, window size and scale fixed. Compare at 960 × 600 and 1280 × 800. Check the on-screen keyboard from library search. Include the local artwork in the installed detail sheet only when that image is the subject of the check.

### Checking an individual property

Each key in `pack-fields.json` has a short manual check in both languages and a related Rust test in `field-checks.ts`. The test protects the named behavior and may cover several settings. Change only the field under review for a visual comparison. Restore the original setting and check the result again. Guard the focus position and verify user preferences separately.

Run these commands from the repository root on a development checkout containing the corresponding app changes. Capture both output streams. A plain Cargo log lists the test binary before each group of results.

```sh
mkdir -p target
cargo test --locked --profile ci --lib --color never -p irori-ui -p irori-bigpicture -p irori-ui-bigpicture -p irori-game -p irori-library -p irori-extensions-ui -p irori-bp-overlay -p irori-packs -- --test-threads=1 > target/field-tests.log 2>&1
(cd website && bun scripts/check-addons.ts --test-log=../target/field-tests.log)
```

Read the Cargo exit status before checking the log. The second command checks that each filter identifies one passing test in its declared crate. With the website alone, `bun scripts/check-addons.ts` checks both languages, duplicate entries and coverage of the published property list. The browser check also opens the related test by keyboard, reads its command and closes the section without losing the property.

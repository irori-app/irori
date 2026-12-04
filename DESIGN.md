---
name: Irori
sources:
  appTheme: assets/themes/irori.json
  websiteStyles: website/src/styles/global.css
  brandAssets: assets/brand/README.md
  uiConventions: docs/UI_CONVENTIONS.md
colors:
  brand:
    outline: "#0a0321"
    hearthLogs: "#2f2946"
    flameStart: "#c9268a"
    flameMid: "#ff5f3a"
    flameEnd: "#fddb15"
  appNight:
    background: "#0c0e12"
    sidebar: "#090b0e"
    panel: "#11141a"
    secondary: "#141820"
    popover: "#161a22"
    border: "#21252e"
    foreground: "#f1f3f5"
    mutedForeground: "#949ba7"
    primary: "#ff6b2c"
    primaryForeground: "#160a03"
    success: "#4fd18b"
    warning: "#f5c451"
    danger: "#f2555a"
    info: "#5aa9ff"
  appDay:
    background: "#f4f5f7"
    sidebar: "#eceef2"
    panel: "#ffffff"
    secondary: "#eceef2"
    popover: "#ffffff"
    border: "#dfe3ea"
    foreground: "#14171c"
    mutedForeground: "#5d6470"
    primary: "#e5570f"
    primaryForeground: "#ffffff"
    success: "#1f9d5c"
    warning: "#e0a100"
    danger: "#d92d3a"
    info: "#2470d6"
  websiteNight:
    ash: "#13101d"
    soot: "#1c172b"
    hearth: "#27203b"
    grain: "#2f2a3c"
    wood: "#645b80"
    paper: "#ece9f2"
    smoke: "#aca2bd"
    flame: "#ff6b2c"
    flameInk: "#1a0d06"
    dusk: "#e11e88"
    violet: "#a34be0"
  websiteDay:
    ash: "#f5f3f8"
    soot: "#eae7f0"
    hearth: "#e0dbe9"
    grain: "#d3cedc"
    wood: "#aea4bf"
    paper: "#1a1527"
    smoke: "#5a5273"
    flame: "#ff6b2c"
    flameText: "#b8400f"
    dusk: "#c4157a"
    violet: "#8228bf"
typography:
  appSans: Manrope
  appMono: Noto Sans Mono
  websiteDisplay: Zen Maru Gothic
  websiteBody: Zen Kaku Gothic New
  websiteMono: M PLUS 1 Code
rounded:
  appInput: 10px
  appContainer: 14px
  appPill: 999px
  websiteRadius: 0.75rem
---

# Irori Design System

Single reference for Irori's visual identity across the native desktop launcher, temporary HTML mockups (`/tmp/irori-mockup-<slug>.html`), the public website (`website/`), and brand assets (`assets/brand/`).

## Token usage boundary

- In Rust GPUI code (`crates/ui`, `crates/feature-*`, `crates/irori`), never hardcode hex colors or raw `px(...)` dimensions (except `1px` hairlines, `px(999.)` pill radius, and explicit artwork sizes). Always read semantic tokens from `cx.theme().*`, `crates/ui/src/surface.rs`, and `rem` helpers as specified in [docs/UI_CONVENTIONS.md](docs/UI_CONVENTIONS.md) and [.agents/skills/irori-gpui-ui/SKILL.md](.agents/skills/irori-gpui-ui/SKILL.md).
- Use the hex tokens and font stacks in the frontmatter above when building HTML design mockups (`/tmp/irori-mockup-<slug>.html`), editing `website/src/`, creating brand assets, or auditing WCAG contrast (minimum 4.5:1 for text, 3:1 for icons).
- When updating the core palette or radii, keep `assets/themes/irori.json`, `website/src/styles/global.css`, `assets/brand/README.md`, and this file aligned in the same pull request.

## Visual philosophy

Irori takes its name and visual metaphor from the sunken Japanese hearth (`irori`). Game cover art and blurred artwork backdrops carry the color; surrounding chrome stays neutral, calm, and OLED-comfortable so the player's library leads the screen. Flame orange (`#ff6b2c` in dark themes, `#e5570f` in Irori Day) is reserved for the single primary action of a region or active focus indicator.

On the website (`website/src/styles/global.css`), surfaces follow a shoji hairline lattice over washi paper by day (`#f5f3f8`) and sumi ink by night (`#13101d`), warming screenshots inside solid hearth frames.

## Surfaces and four-tier shape hierarchy

Build depth with tonal surface steps (`background` -> `panel` / `secondary` -> `popover`), subtle `1px` hairlines (`crates/ui/src/surface.rs`), and whitespace instead of heavy borders or nested card-in-card cages:

1. Full capsule (`rounded_full()` / `999px`): `CapsuleTabs`, action buttons, interactive filter chips, KPI counters, and semantic status pills. Never apply full pill radii to multi-line containers, cards, or text areas.
2. Rounded container (`radius.lg` = `14px` in the app, `0.75rem` on the website): Bento cards, Master-Detail panes, hero banners, dialogs, and floating glass panels.
3. Compact squircle (`0.45rem` to `0.55rem`): rail `StoreLogo` tiles and window chrome buttons.
4. Form inputs and selects (`radius` = `10px`): single-line `Input` and `Select` controls.

## Weight hierarchy, typography, and clutter rules

- Within any action or capsule group, allow at most one filled primary CTA (`primary`), followed by `outline` secondary pills, `ghost` tertiary or cancel pills, and non-interactive tonal pills strictly for real semantic state (never decorative filler).
- Limit each screen or region to at most 3 body font-size steps below the hero, using weight and `muted_foreground` for hierarchy. Never place primary controls or above-the-fold facts below `0.8125rem` (`13px`).
- Start sections directly with their heading. Avoid `ALL CAPS` eyebrow kickers, synthetic `01`/`02` prefixes, card-in-card cages, button walls, and non-interactive decorative chips.
- Never nest one `CapsuleTabs` bar inside another, and never echo the same title across sidebar, page header, sub-tabs, and card headers.

## Responsive viewport targets and motion

Every screen, dialog, mockup, and website section must hold up in both dark and light themes across five real-world profiles:

| Profile | Aspect ratio | Reference resolutions | Layout policy |
| --- | --- | --- | --- |
| Standard desktop & TV | `16:9` | `1920x1080`, `2560x1440`, `3840x2160` | Baseline grid and detail balance |
| Ultrawide | `21:9` | `2560x1080`, `3440x1440` | Grids, shelves, and Master-Detail expand fluidly; single-column forms cap at `48` to `52 rem` (`74 rem` for Storage) |
| Portable & laptop | `16:10` | `1280x800`, `1440x900` | Primary touch/controller targets `>= 2.0 rem` height; internal scroll under `42 rem` usable height |
| Super-ultrawide | `32:9` | `5120x1440` | Fluid grids and Bento columns with compact side rails (`17` to `26 rem`) and capped prose |
| Narrow, half-screen & portrait | Compact / `9:16` | `960x600`, `960x1080`, `1080x1920` | Collapse horizontal splits to vertical stacks with `min_w_0()` + `truncate()` and 30% to 40% i18n text room |

Motion stays crisp and idle-free: use `crates/ui/src/motion.rs` (`QUICK`, `STANDARD`) in the app and explicit `140ms` to `240ms` CSS transitions (never `transition: all`) on `website/` and HTML mockups, always honoring `reduce_motion` / `prefers-reduced-motion` with zero idle animation loops.

## Related references

- Engineering contract and GPUI details: [docs/UI_CONVENTIONS.md](docs/UI_CONVENTIONS.md)
- Desktop theming, translucency, and wallpaper sync: [docs/DESKTOP_THEMING.md](docs/DESKTOP_THEMING.md)
- GPUI UI skill and mockup/screenshot workflow: [.agents/skills/irori-gpui-ui/SKILL.md](.agents/skills/irori-gpui-ui/SKILL.md)
- Website release sync skill: [.agents/skills/irori-release-website/SKILL.md](.agents/skills/irori-release-website/SKILL.md)
- Brand icon geometry and export commands: [assets/brand/README.md](assets/brand/README.md)

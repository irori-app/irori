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

# Irori Design Tokens and Brand Identity

Machine-readable visual token reference for HTML mockups (`/tmp/irori-mockup-<slug>.html`), the public website (`website/`), brand assets (`assets/brand/`), and WCAG contrast audits (4.5:1 text, 3:1 icons).

## Token usage boundary

- In Rust GPUI code (`crates/ui`, `crates/feature-*`, `crates/irori`), never hardcode hex colors or raw `px(...)` dimensions (except `1px` hairlines, `px(999.)` pill radius, and explicit artwork sizes). Use semantic tokens from `cx.theme().*`, `crates/ui/src/surface.rs`, and `rem` helpers.
- Use the verified hex colors, font stacks, and radii in the YAML frontmatter above when building HTML mockups, styling `website/src/`, updating brand SVGs, or checking theme contrast.
- Whenever core colors or radii change, update `assets/themes/irori.json`, `website/src/styles/global.css`, `assets/brand/README.md`, and this file in the same pull request.

## Visual philosophy

Irori takes its visual metaphor from the sunken Japanese hearth (`irori`). Game artwork and blurred backdrops carry the color while surrounding chrome stays neutral, calm, and OLED-comfortable. Flame orange (`#ff6b2c` in dark themes, `#e5570f` in Irori Day) is reserved for the single primary action of a region or active focus indicator.

On the website (`website/src/styles/global.css`), surfaces use a shoji hairline lattice over washi paper by day (`#f5f3f8`) and sumi ink by night (`#13101d`), framing screenshots inside solid hearth borders.

## Canonical UI engineering rules

Shape hierarchy, anti-pill-soup weight ordering, typography scale, five-viewport responsiveness (`16:9`, `21:9`, `16:10`, `32:9`, and narrow/portrait), and idle-free motion rules are defined once in these authoritative references:

- GPUI visual conventions, themes, and responsive layout: [docs/UI_CONVENTIONS.md](docs/UI_CONVENTIONS.md)
- Desktop theming, translucency, and wallpaper sync: [docs/DESKTOP_THEMING.md](docs/DESKTOP_THEMING.md)
- GPUI UI skill and mockup/screenshot workflow: [.agents/skills/irori-gpui-ui/SKILL.md](.agents/skills/irori-gpui-ui/SKILL.md)
- Website copywriting and release sync skill: [.agents/skills/irori-release-website/SKILL.md](.agents/skills/irori-release-website/SKILL.md)
- Brand mark geometry and icon export commands: [assets/brand/README.md](assets/brand/README.md)

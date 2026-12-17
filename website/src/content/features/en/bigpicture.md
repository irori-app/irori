---
title: Big Picture, made for the couch
seoTitle: 'Big Picture console shell, Performance Studio, Mod Hub and Wayland session'
description: 'Controller-first Big Picture shell with full-bleed Game Pages, 3-section HLTB, Performance Studio, HUD customizer, Guide button launch, Mod Hub and Wayland session.'
tag: Big Picture
summary: Controller-first console shell with full-bleed Game Pages, Performance Studio, HUD customizer, Guide button launch, Mod Hub and Wayland session.
icon: tv
screen: bigpicture
flow: big-picture
order: 11
updated: 2026-12-16
related: [controller, emulators, library]
highlights:
  - title: Full-bleed Game Page and 3-section HLTB
    body: Browse full-bleed hero game pages with 3-section HowLongToBeat progress, screenshots lightbox, full Achievements and More like this.
  - title: Guide button launch and 4-tab Quick Access
    body: Open Big Picture straight from your controller Guide button, press Start for Quick Access and use Select + Start in-game to jump back.
  - title: Performance Studio and HUD customizer
    body: Tune MangoHud live with an interactive HUD customizer, MAKO and LSFG-VK Frame Gen, OptiScaler with FSR 4, Gamescope and 1-click Steam sync.
  - title: Modal pickers and built-in theme editor
    body: Pick Proton builds, collections and filters from full-screen modal pickers and customize colors or layouts in the theme editor with undo/redo.
  - title: Media & Activity and Mod Hub
    body: Browse stats, captures, achievements and journal, or install mods across GameBanana, Thunderstore, Workshop and Nexus (with gamepad virtual pointer).
  - title: Standalone Linux Wayland session
    body: Install optional irori-session to boot directly into Big Picture from your display manager on KWin Wayland, Sway or Gamescope.
---

## A controller-first console shell

Big Picture runs inside Irori itself, launching with an animated bonfire-and-sword startup splash and a 12-cue tactile navigation soundscape (including a sword-unsheathe cue on game launch). Open it with your controller's **Guide** button, press <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>B</kbd>, launch from Steam Deck Game Mode, or boot directly into the optional Linux `irori-session` package.

Home defaults to the **Cinema** layout with larger cover tiers and shows your Installed games alongside custom collections on a horizontal rail. Eight built-in themes, six layouts (**Shelves**, **Spotlight**, **Cinema**, **Wall**, **Carousel** and **Compact**), modal pickers for settings and filters, a theme editor with undo and redo, and TV scaling up to 200% adapt the interface to living-room TVs and handhelds.

## 4-tab Quick Access and Select + Start switching

Press **Start** anywhere in Big Picture to open the floating 4-tab **Quick Access** sidebar:

- **Menu**: jump across Library, Media & Activity, Mod Hub, Settings and the redesigned Power modal (sleep, restart or shut down only after stopping running games safely).
- **Performance**: quick doors into the full **Performance Studio** modal without cluttered toggle pills.
- **Audio**: system and per-game audio controls paired with event-driven **MPRIS** media playback controls.
- **Controllers**: inspect connected pads and jump into controller remaps and shortcuts.

While a game is running, passive toast notifications replace the old interactive LayerShell overlay. Press **Select + Start** while in a game to safely minimize the running title (including `gamescope`-wrapped Steam games via ancestor PID walking) and jump straight into Big Picture, leaving the **Guide** / **Home** button free outside Big Picture for Steam. On Linux, per-device `gilrs`/SDL evdev keymaps export directly into `EVIOCGRAB` so Bluetooth HID controllers keep exact button bindings while games run.

## Couch-ready Performance Studio and Steam sync

Open the **Performance Studio** modal from Quick Access or any Game Page to tune games without touching a keyboard:

- Live-reload **MangoHud** presets and tweak metrics right inside Big Picture's **HUD customizer**, configure **Frame Generation** (`LSFG-VK`, `MAKO`, `afmf-linux`), **vkBasalt** Post-FX, **Gamescope** and **OptiScaler** upscaling (including FSR 4 upgrades), **Newest XeSS** (`PROTON_XESS_UPGRADE`), **Mesa AMD Anti-Lag** (`ENABLE_LAYER_MESA_ANTI_LAG=1`) and per-game **Threaded OpenGL** (`mesa_glthread=true`).
- Switch targets on the fly with the cover-art **Scope Picker** and apply settings to Steam games via **1-click Steam Launch Options sync** (`localconfig.vdf`) with silent Steam relaunch.
- Automatic duplicate-HUD prevention stops double MangoHud overlays under `gamescope --mangoapp` when a session sets global `MANGOHUD=1`.

## Full-bleed Game Page, Media & Activity, Mod Hub and OSK

Press **Y** in Home or Library to open the floating **virtual keyboard (OSK)** with Alpha and Symbols layers that filters your active collection or full library live.

Open any title to land on the **full-bleed Game Page** with clear actions, inline **Play Status** and **Performance** controls, and structured detail sections:

- **Overview**: 3-section **HowLongToBeat** progress bar, screenshot strip with fullscreen lightbox, About card and **More like this** recommendations.
- **Achievements**: full rarity tiers, **All / Unlocked / Locked** filters and spoiler-safe hidden achievement reveal.
- **Manage**: controller-ready install, uninstall, file picker and **Ludusavi** save backup flows.

Switch to **Media & Activity** to browse stats, captures lightbox, achievements and play journal notes from the couch, or open the controller-driven **Mod Hub** to browse and install mods from GameBanana, Thunderstore, Steam Workshop and Nexus Mods (complete with an in-app companion window and gamepad virtual pointer).

## Standalone Linux Wayland session and Steam Deck

Linux users can install the optional `irori-session` package to boot straight into Irori Big Picture from their display manager without starting GNOME, KDE Plasma or Xfce first. The session picks KWin Wayland (without `plasmashell`), Sway or standalone Gamescope automatically, keeps MangoHud, portals and controller features working, and returns cleanly to the login screen on logout.

When launched from Steam Deck Game Mode or Steam Big Picture, Irori opens directly into Big Picture, skips hiding in the tray and coordinates cleanly with Steam Input so controller presses are never double-counted. Desktop mode also supports full 2D controller navigation whenever you want to drive the regular window from a gamepad.

## Quiet while you browse

Controller input runs on a dedicated blocking thread that wakes only on actual input events, keeping idle CPU near zero while you pick a game.

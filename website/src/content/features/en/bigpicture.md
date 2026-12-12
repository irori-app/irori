---
title: Big Picture, made for the couch
seoTitle: 'Big Picture console shell, Performance Studio, Mod Hub and Wayland session'
description: 'Controller-first Big Picture shell with startup splash, 4-tab Quick Access, Performance Studio, Select + Start switching, Mod Hub and Linux Wayland session.'
tag: Big Picture
summary: Controller-first console shell with startup splash, 12-cue soundscape, 4-tab Quick Access, Performance Studio, Mod Hub and Wayland session.
icon: tv
screen: bigpicture
flow: big-picture
order: 11
updated: 2026-12-12
related: [controller, emulators, library]
highlights:
  - title: Bonfire splash and 12-cue soundscape
    body: Launches with an animated bonfire-and-sword splash, Cinema default layout with larger covers and 12 tactile navigation cues.
  - title: 4-tab Quick Access and Select + Start
    body: Press Start for Menu, Performance, Audio (with MPRIS media controls) and Controllers, and Select + Start in-game to jump straight back to Big Picture.
  - title: 10-foot Performance Studio
    body: Tune MangoHud live, Frame Gen, vkBasalt, Gamescope, OptiScaler, XeSS, AMD Anti-Lag and Threaded OpenGL, with 1-click Steam Launch Options sync.
  - title: Upgraded Game Page and Achievements
    body: Navigate Overview (3-milestone HLTB bar, screenshots lightbox, More like this), full Achievements tab, inline Play Status, Performance and Ludusavi backup.
  - title: Media & Activity and Mod Hub
    body: Browse stats, captures, achievements and journal, or install mods across GameBanana, Thunderstore, Workshop and Nexus (with gamepad virtual pointer).
  - title: Standalone Linux Wayland session
    body: Install optional irori-session to boot directly into Big Picture from your display manager on KWin Wayland, Sway or Gamescope.
---

## A controller-first console shell

Big Picture runs inside Irori itself, launching with an animated bonfire-and-sword startup splash and a 12-cue tactile navigation soundscape (including a sword-unsheathe cue on game launch). Press <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>B</kbd>, launch from Steam Deck Game Mode, or boot directly into the optional Linux `irori-session` package.

Home defaults to the **Cinema** layout with larger cover tiers and shows your Installed games alongside custom collections on a horizontal rail. Eight built-in themes, six layouts (**Shelves**, **Spotlight**, **Cinema**, **Wall**, **Carousel** and **Compact**), a theme editor with undo and redo, and TV scaling up to 200% adapt the interface to living-room TVs and handhelds.

## 4-tab Quick Access and Select + Start switching

Press **Start** anywhere in Big Picture to open the floating 4-tab **Quick Access** sidebar:

- **Menu**: jump across Library, Media & Activity, Mod Hub, Settings and the redesigned Power modal (sleep, restart or shut down only after stopping running games safely).
- **Performance**: quick doors into the full **Performance Studio** modal without cluttered toggle pills.
- **Audio**: system and per-game audio controls paired with event-driven **MPRIS** media playback controls.
- **Controllers**: inspect connected pads and jump into controller remaps and shortcuts.

While a game is running, passive toast notifications replace the old interactive LayerShell overlay. Press **Select + Start** while in a game to safely minimize the running title (including `gamescope`-wrapped Steam games via ancestor PID walking) and jump straight into Big Picture, leaving the **Guide** / **Home** button free outside Big Picture for Steam. On Linux, per-device `gilrs`/SDL evdev keymaps export directly into `EVIOCGRAB` so Bluetooth HID controllers keep exact button bindings while games run.

## 10-foot Performance Studio and Steam sync

Open the **Performance Studio** modal from Quick Access or any Game Page to tune games without touching a keyboard:

- Live-reload **MangoHud** presets, configure **Frame Generation** (`LSFG-VK`, `MAKO`, `afmf-linux`), **vkBasalt** Post-FX, **Gamescope** and **OptiScaler** upscaling, **Newest XeSS** (`PROTON_XESS_UPGRADE`), **Mesa AMD Anti-Lag** (`ENABLE_LAYER_MESA_ANTI_LAG=1`) and per-game **Threaded OpenGL** (`mesa_glthread=true`).
- Switch targets on the fly with the cover-art **Scope Picker** and apply settings to Steam games via **1-click Steam Launch Options sync** (`localconfig.vdf`) with silent Steam relaunch.
- Automatic duplicate-HUD prevention stops double MangoHud overlays under `gamescope --mangoapp` when a session sets global `MANGOHUD=1`.

## Upgraded Game Page, Media & Activity, Mod Hub and OSK

Press **Y** in Home or Library to open the redesigned floating **virtual keyboard (OSK)** with Alpha and Symbols layers that filters your active collection or full library live.

Open any title to navigate both the left Action Dock (with inline **Play Status** and **Performance** rows) and the right-hand detail pane:

- **Overview**: 3-milestone **HowLongToBeat** progress bar, 4-screenshot strip with fullscreen lightbox, About card and **More like this** recommendations.
- **Achievements**: full rarity tiers, **All / Unlocked / Locked** filters and spoiler-safe hidden achievement reveal.
- **Manage**: 10-foot install, uninstall, file picker and **Ludusavi** save backup flows.

Switch to **Media & Activity** to browse stats, captures lightbox, achievements and play journal notes from the couch, or open the controller-driven **Mod Hub** to browse and install mods from GameBanana, Thunderstore, Steam Workshop and Nexus Mods (complete with an in-app companion window and gamepad virtual pointer).

## Standalone Linux Wayland session and Steam Deck

Linux users can install the optional `irori-session` package to boot straight into Irori Big Picture from their display manager without starting GNOME, KDE Plasma or Xfce first. The session picks KWin Wayland (without `plasmashell`), Sway or standalone Gamescope automatically, keeps MangoHud, portals and controller features working, and returns cleanly to the login screen on logout.

When launched from Steam Deck Game Mode or Steam Big Picture, Irori opens directly into Big Picture, skips hiding in the tray and coordinates cleanly with Steam Input so controller presses are never double-counted. Desktop mode also supports full 2D controller navigation whenever you want to drive the regular window from a gamepad.

## Quiet while you browse

Controller input runs on a dedicated blocking thread that wakes only on actual input events, keeping idle CPU near zero while you pick a game.

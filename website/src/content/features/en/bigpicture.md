---
title: Big Picture, made for the couch
seoTitle: 'Big Picture mode with Obsidian glass UI, controller OSK and inline mods'
description: 'Run your entire library from the couch with Obsidian glass Big Picture, a horizontal collection rail, docked OSK search, inline Mods, Prepare and eight themes.'
tag: Big Picture
summary: Obsidian glass 10-foot UI with tabular clock, horizontal collection rail, docked OSK search, inline Mods and eight themes.
icon: tv
screen: bigpicture
flow: big-picture
order: 11
updated: 2026-12-08
related: [controller, emulators, library]
highlights:
  - title: Obsidian glass and eight themes
    body: Translucent LB / Home / Library / RB top bar, tabular clock, ember tabs, eight themes, six layouts and TV scaling up to 200%.
  - title: Horizontal collection rail
    body: Glide across Continue playing, Installed, per-system shelves and your pinned collections with their custom icons and colors.
  - title: Docked controller keyboard
    body: Press Y in Home or Library to open an input-aware OSK with Alpha and Symbols layers that filters your games live.
  - title: Inline Mods and Prepare
    body: Toggle Vanilla mode, cycle mod profiles, switch individual mods and run Prepare for first launch straight from Game Details.
  - title: Tabbed 10-foot Game Details
    body: Cycle Overview & Media, Achievements, Compatibility and Details with LB and RB beside a left action dock and 16:9 media preview.
  - title: In-game overlay and Steam Deck
    body: Open automatically in Steam Deck Game Mode, and use the Guide overlay for volume, frame limits, replay clips and achievements.
---

## The whole launcher, built for a controller

Big Picture runs inside Irori itself, framed in Obsidian glass chrome with a translucent **LB / Home / Library / RB** top bar, a tabular clock and ember tab accents. Press <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>B</kbd>, press or hold Guide, or connect a controller to open it on a living-room TV or handheld.

A horizontal collection rail puts **Continue playing**, **Installed**, per-system shelves and every non-empty custom collection (with its icon and color) on one sweep, and the Library **Sort** chip includes Steam-style **Recent activity** sorting. Eight built-in themes, six layouts (**Shelves**, **Spotlight**, **Cinema**, **Wall**, **Carousel** and **Compact**), a theme editor with undo and redo, and TV scaling up to 200% adapt the screen to any display distance.

## Live OSK search and 10-foot Game Details

Press **Y** in Home or Library to bring up the docked **virtual keyboard (OSK)** with Alpha and Symbols layers that filters your active collection or full library live as you type with a gamepad.

Open any title for a tabbed 10-foot **Game Details** screen (**Overview & Media**, **Achievements**, **Compatibility** and **Details** switched with `LB`/`RB`) featuring compatibility badges, collection pills, three KPI tiles, a 16:9 media preview and a left action dock. Right on the game page, use the inline **Mods** row to switch to **Vanilla**, cycle mod profiles or toggle individual mods without touching a mouse, and trigger **Prepare for first launch** before starting a Windows game.

Game settings and live logs open cleanly over the page without leaving Big Picture, and the quick menu switches audio outputs or puts the machine to sleep, restarts or shuts down only after stopping running games cleanly so saves stay safe.

## In-game overlay and Guide chords

Turn on the in-game overlay in **Settings › Controller** (configured through the unified [Controller Hub](/features/controller/)) so pressing Guide or a custom Guide chord (including `Back + Start` on Windows, or <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd> on Windows and macOS) opens a specular panel over your running game.

- Adjust system volume, per-game volume and microphone levels directly from the overlay.
- Control frame limits, save `gpu-screen-recorder` replay clips or press **Mark this moment** to bookmark a highlight.
- Check session screenshots, earned achievements (with live in-game achievement toasts) and today’s play journal note.

The overlay uses zero resources while closed. Where it can appear above a game depends on your OS:

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Over a fullscreen game | Yes on KDE Plasma, sway, Hyprland, COSMIC, niri and labwc; GNOME may keep it behind | Yes | Windowed and borderless games; not exclusive fullscreen Direct3D |
| Opens with | Guide or custom Guide chord | Guide, chord or <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd> | Guide (non-Xbox), `Back + Start` or <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd> |
| Game sees overlay input | No, except games reading via Steam Input or SDL HIDAPI | Yes | Yes |
| Per-game volume | Yes | System volume only | Yes |

Inside Steam’s Game Mode, Steam controls overlay compositing so Steam’s own overlay handles that layer.

## Steam Deck and handhelds

When launched from Steam Deck Game Mode or Steam Big Picture, Irori opens directly into Big Picture and skips hiding in the tray. Irori coordinates cleanly with Steam Input so controller presses are never double-counted, and desktop mode also supports full 2D controller navigation whenever you want to drive the regular window from a gamepad.

## Quiet while you browse

Controller input runs on a dedicated blocking thread that wakes only on actual input events, keeping idle CPU near zero while you pick a game.

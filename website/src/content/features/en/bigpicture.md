---
title: Big Picture, made for the couch
seoTitle: 'Big Picture mode, controller OSK and remapping for TV and Steam Deck'
description: 'Irori’s Big Picture mode runs the launcher with a gamepad, adding a horizontal collection rail, virtual keyboard (OSK), 17-button remapping and 8 themes.'
tag: Big Picture
summary: Full controller UI with translucent top bar, horizontal collection rail, virtual keyboard (OSK) and guided remapping.
icon: tv
screen: bigpicture
order: 9
updated: 2026-12-01
related: [emulators, library, playing]
highlights:
  - title: Eight themes, six layouts
    body: Shelves, Spotlight, Cinema, Wall, Carousel or Compact, with a translucent top bar and shareable custom themes.
  - title: Horizontal collection rail
    body: Move along Continue playing, Installed and your pinned collections with their custom icons and colors.
  - title: Controller virtual keyboard
    body: Press Y to open a docked OSK that filters your active shelf or library live as you type with a gamepad.
  - title: Guided 17-button remapping
    body: Calibrate any controller interactively under Settings › Controller, with Xbox, PlayStation, DualSense, Switch Pro and Steam Deck hints.
  - title: 2D desktop navigation
    body: Drive the regular desktop window with a controller too, moving across the grid, header, sidebar and game page.
  - title: In-game overlay (beta)
    body: Adjust volume, view session screenshots, check achievements and add journal notes over the game without leaving it.
---

## The whole launcher, with a controller

Big Picture isn’t a separate app. Its translucent top-bar capsule switches between **Home** and **Library**, while the horizontal collection rail on **Cinema**, **Spotlight** and **Carousel** layouts moves directly across **Continue playing**, **Installed**, per-system shelves and your pinned custom collections with their icons and colors. Every screen stays usable with a controller, the arrow keys, Enter and Escape. Press the Guide button, or <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>B</kbd>, to open or close it from anywhere.

Press **Y** in Home or Library to open the docked **virtual keyboard (OSK)**, which adapts to your active input method and filters your current shelf or the full library live as you type. Game Details packs compatibility badges, collection pills, three KPI cards, 16:9 media previews and a left action dock onto one couch-readable screen.

Where Steam, the Xbox Game Bar or the pad itself keeps the Guide button, hold Start (or Select)
for a second instead, or let a controller you connect open Big Picture. A mouse and its wheel work too, moving along each layout’s shelves. Its quick menu switches the
sound output, and powers off, restarts, sleeps or logs out, after it stops running games so their sessions and
saves are kept.

Outside Big Picture, full 2D controller navigation drives the desktop window, moving cleanly between the library grid, header controls, sidebar and settings. Under **Settings › Controller**, a guided 17-button remapping wizard lets you calibrate non-standard gamepads interactively.

A game’s settings open over its page without leaving Big Picture, and its live log pages with
the shoulder buttons and filters down to errors and warnings or the text you type.

## The in-game overlay (beta)

Turn it on in Settings › Controller. Then the Guide button over a game Irori started
opens a panel above the game instead of Big Picture; on Windows and macOS
<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd> opens it too.

- Home controls the system volume and the game’s own volume, takes a screenshot, returns to Irori, or quits the game after confirming.
- Screenshots displays every capture taken during the current session.
- Achievements shows total progress, unlocks from this session and what is coming up next.
- Journal holds today’s note for the running game.

Without opening it, Guide and RB takes a screenshot and Guide with Up or Down changes the
volume. The overlay costs nothing while it is closed.

Where it can appear depends on the system:

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Over a fullscreen game | Yes on KDE Plasma, sway, Hyprland, COSMIC, niri and labwc; GNOME may keep it behind | Yes | Windowed and borderless games only; not over exclusive fullscreen Direct3D games |
| Opens with | Guide | Guide, <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd> | Guide (not on Xbox controllers, whose Guide belongs to the Game Bar), <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd> |
| The game sees presses made in it | No, except games that read controllers through Steam Input or SDL’s HIDAPI | Yes | Yes |
| Game volume | Yes | No, only the system’s | Yes |

In Steam’s Game Mode Steam decides what is on screen, so the overlay isn’t visible there; use
Steam’s overlay. On Linux, games Steam or another launcher starts get only the system volume.

## Steam Deck

When Steam’s controller interface starts Irori (the Deck’s Game Mode, or Steam Big Picture),
Irori opens in Big Picture and never starts hidden in the tray. A setting turns that off. Irori
reads each press once alongside Steam Input: controllers Steam drives through its virtual
controller are left alone, and key presses that echo a controller press are dropped.

## Calm by design

Controllers are read on a dedicated thread that blocks until an event arrives, so Big Picture uses
no CPU while you decide what to play. The window is opaque in Big Picture, which also spares your
compositor the work of blurring what is behind it.

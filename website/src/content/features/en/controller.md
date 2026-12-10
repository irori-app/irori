---
title: Unified Controller Hub, remaps and live tester
seoTitle: 'Controller Hub with 4-context remapping, Steam export and 60 Hz drift tester'
description: 'Rebind buttons on an interactive 4-context diagram, export In-game remaps for Steam, test stick drift and polling live at 60 Hz, and drive desktop mode in 2D.'
tag: Controller
summary: Interactive 4-context controller diagram, Guide chords, Steam-exportable in-game remaps, live 60 Hz tester and 2D desktop nav.
icon: gamepad
screen: controller
flow: controller
order: 12
updated: 2026-12-08
related: [bigpicture, playing, emulators]
highlights:
  - title: Interactive 4-context diagram
    body: Click dotted callouts across In a game, Outside games, Overlay open and Big Picture to inspect or rebind controls.
  - title: Customizable Guide chords
    body: Edit Guide button shortcuts, volume step presets and overlay activation right from the inline action table.
  - title: In-game remaps and Steam export
    body: Save named per-controller profiles applied to non-Steam games and export SDL_GAMECONTROLLERCONFIG or Steam launch options.
  - title: Live 60 Hz hardware Test tab
    body: Check stick drift, circularity error, trigger travel, polling rate, Linux evdev deadzones, Auto-fix drift and vibration.
  - title: Guided 17-button calibration
    body: Step through front and top-edge controller diagrams to calibrate non-standard or third-party pads interactively.
  - title: 2D desktop controller navigation
    body: Navigate Library, Stores, Emulators, News, Game Pages and Settings in desktop mode with a gamepad and LB/RB tabs.
---

## One Controller Hub for every context

Open **Settings › Controller** to land on the rebuilt **Overview** screen. A compact top bar shows your connected controller, lets you switch button glyph styles (Xbox, PlayStation, DualSense, Switch Pro and Steam Deck), picks your Confirm button layout and launches interactive **Remap** calibration.

Right below sits an interactive controller diagram with dotted callouts. Switch the context pill across **In a game**, **Outside games**, **Overlay open** and **Big Picture** to see exactly what every button and Guide chord does in each mode, then edit Guide shortcuts, volume step presets and overlay activation directly in the inline action table.

## In-game remaps and Steam launch options

Switch to **In-game remaps** to build named per-controller button layouts. Irori applies your active remap profile automatically when starting non-Steam games, and exports standard `SDL_GAMECONTROLLERCONFIG` strings plus ready-to-paste Steam launch options so your layout follows you into Steam titles too.

## Live 60 Hz hardware diagnostics

Switch to the **Test** tab to inspect your controller’s hardware live at 60 Hz without opening a browser or external utility:

- Measure left and right stick drift and circularity error in real time.
- Watch analog trigger travel gauges and live controller polling rate.
- Tune Linux kernel (`evdev`) deadzones or run **Auto-fix drift** when a stick no longer centers cleanly.
- Fire vibration test patterns with adjustable motor intensity.

Live hardware telemetry runs only while the **Test** tab is open, and Irori’s patched controller backend sleeps its force-feedback and input workers when idle across Linux, macOS and Windows so controller support adds near-zero background CPU overhead.

## Guided 17-button calibration

Have an older USB gamepad, arcade stick or third-party controller with swapped buttons? Click **Remap** to run the guided 17-button spotlight calibration wizard. Automatic front and top-edge controller diagrams highlight each input one by one so non-standard controllers map cleanly across desktop mode, Big Picture and the overlay.

## 2D controller navigation on desktop too

You do not have to enter Big Picture just to pick a game with a pad. Desktop mode supports full 2D controller navigation with column focus zones, 2D card grids and `LB` / `RB` tab switching across Library, Stores, Emulators, Gaming news, Game Pages and Settings.

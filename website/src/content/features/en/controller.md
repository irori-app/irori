---
title: Unified Controller Hub, remaps and live tester
seoTitle: 'Controller Hub with interactive remapping, Steam export and 60 Hz drift tester'
description: 'Configure controls across Overview, Remaps, Test and Shortcuts, export Steam remaps, test stick drift at 60 Hz and drive desktop mode with a gamepad.'
tag: Controller
summary: Streamlined Overview, Remaps, Test and Shortcuts tabs with Steam-exportable remaps, Select + Start switching and live 60 Hz diagnostics.
icon: gamepad
screen: controller
flow: controller
order: 12
updated: 2026-12-12
related: [bigpicture, playing, emulators]
highlights:
  - title: Streamlined Controller Hub
    body: Switch cleanly across Overview, Remaps, Test and Shortcuts with connected pad detection, glyph style switching and Confirm layout toggles.
  - title: Select + Start and passive shortcuts
    body: Jump between running games and Big Picture with Select + Start while leaving the Guide button free outside Big Picture for Steam.
  - title: In-game remaps and Steam export
    body: Save named per-controller profiles applied to non-Steam games and export SDL_GAMECONTROLLERCONFIG or Steam launch options.
  - title: Live 60 Hz hardware Test tab
    body: Check stick drift, circularity error, trigger travel, polling rate, Linux evdev deadzones, Auto-fix drift and vibration.
  - title: Guided 17-button calibration
    body: Step through front and top-edge controller diagrams to calibrate non-standard or third-party pads, plus Windows Guide button detection.
  - title: 2D desktop controller navigation
    body: Navigate Library, Stores, Emulators, Activity, News, Game Pages and Settings in desktop mode with a gamepad and LB/RB tabs.
---

## One Controller Hub, four focused tabs

Open **Settings › Controller** to land on the streamlined **Overview**, **Remaps**, **Test** and **Shortcuts** tabs. A compact header displays your connected controller, switches button glyph styles (Xbox, PlayStation, DualSense, Switch Pro and Steam Deck), sets your Confirm button layout and launches interactive **Remap** calibration.

The **Shortcuts** tab focuses on passive in-game shortcuts and chords (including **Select + Start** to switch cleanly from a running game into Big Picture, leaving the **Guide** / **Home** button free outside Big Picture for Steam, plus volume and clip triggers) without the overhead of an interactive in-game overlay.

## In-game remaps, Linux evdev keymaps and Steam export

Switch to **Remaps** to build named per-controller button layouts. Irori applies your active remap profile automatically when starting non-Steam games, exports standard `SDL_GAMECONTROLLERCONFIG` strings plus ready-to-paste Steam launch options, and on Linux exports per-device `gilrs`/SDL evdev keymaps into `EVIOCGRAB` so Bluetooth HID controllers (such as Xbox One S and GuliKit pads) keep exact button bindings while games run.

## Live 60 Hz hardware diagnostics

Switch to the **Test** tab to inspect your controller’s hardware live at 60 Hz without opening a browser or external utility:

- Measure left and right stick drift and circularity error in real time.
- Watch analog trigger travel gauges, live controller polling rate and Guide button presses across Linux, macOS and Windows.
- Tune Linux kernel (`evdev`) deadzones or run **Auto-fix drift** when a stick no longer centers cleanly.
- Fire vibration test patterns with adjustable motor intensity.

Live hardware telemetry runs only while the **Test** tab is open, and Irori’s patched controller backend sleeps its force-feedback and input workers when idle across Linux, macOS and Windows so controller support adds near-zero background CPU overhead.

## Guided 17-button calibration

Have an older USB gamepad, arcade stick or third-party controller with swapped buttons? Click **Remap** to run the guided 17-button spotlight calibration wizard. Automatic front and top-edge controller diagrams highlight each input one by one so non-standard controllers map cleanly across desktop mode and Big Picture.

## 2D controller navigation on desktop too

You do not have to enter Big Picture just to pick a game with a pad. Desktop mode supports full 2D controller navigation with column focus zones, 2D card grids and `LB` / `RB` tab switching across Library, Activity, Stores, Emulators, Gaming news, Game Pages and Settings.

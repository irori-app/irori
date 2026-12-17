---
title: Controller Studio, remaps and live 60 Hz tester
seoTitle: 'Controller Studio with interactive diagram, vibration test, Steam export and 60 Hz drift tester'
description: 'Configure controls in Controller Studio across Overview, Remaps, Test and Shortcuts, test vibration, open Big Picture via Guide button and check 60 Hz drift.'
tag: Controller
summary: Controller Studio with interactive diagram across Overview, Remaps, Test and Shortcuts, vibration test, Guide button Big Picture launch and live 60 Hz diagnostics.
icon: gamepad
screen: controller
flow: controller
order: 12
updated: 2026-12-16
related: [bigpicture, playing, emulators]
highlights:
  - title: Redesigned Controller Studio
    body: Switch cleanly across Overview, Remaps, Test and Shortcuts with an interactive controller diagram, glyph style switching and Confirm layout toggles.
  - title: Guide button Big Picture launch
    body: Open Big Picture straight from your controller Guide button, and use Select + Start in-game to jump between running games and Big Picture.
  - title: In-game remaps and Steam export
    body: Save named per-controller profiles applied to non-Steam games and export SDL_GAMECONTROLLERCONFIG or Steam launch options.
  - title: Live 60 Hz hardware Test tab
    body: Check stick drift, circularity error, trigger travel, polling rate, Linux evdev deadzones, Auto-fix drift and vibration.
  - title: Guided 17-button calibration
    body: Step through front and top-edge controller diagrams to calibrate non-standard or third-party pads, plus Windows Guide button detection.
  - title: 2D desktop controller navigation
    body: Navigate Library, Stores, Emulators, Activity, News, Game Pages and Settings in desktop mode with a gamepad and LB/RB tabs.
---

## One Controller Studio, four focused tabs

Open **Settings › Controller** to land on the redesigned **Controller Studio** with **Overview**, **Remaps**, **Test** and **Shortcuts** tabs. An interactive controller diagram highlights bindings visually, while the header shows your connected controller, switches button glyph styles (Xbox, PlayStation, DualSense, Switch Pro and Steam Deck) and sets your Confirm layout.

Press your controller's **Guide** button to open Big Picture directly when enabled, and configure **Shortcuts** for passive in-game chords (including **Select + Start** to switch cleanly from a running game into Big Picture, plus volume and clip triggers) without the overhead of an interactive in-game overlay.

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

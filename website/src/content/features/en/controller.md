---
title: Controller Studio, Steam Controller, HID and touchscreens
seoTitle: 'Controller Studio, original Steam Controller, Windows DualSense/DS4 HID and motion'
description: 'Controller Studio: original Steam Controller, Windows DualSense/DS4 HID, Windows touch, Linux Dolphin/Azahar motion, virtual Xbox 360 pad and 60 Hz drift test.'
tag: Controller
summary: Original Steam Controller, native Windows DualSense/DS4 HID, Windows touch, Linux Dolphin/Azahar motion, virtual Xbox 360 pad, in-game overlay chords and 60 Hz diagnostics.
icon: gamepad
screen: controller
flow: controller
order: 12
updated: 2026-12-28
related: [bigpicture, playing, emulators]
highlights:
  - title: Original Steam Controller support
    body: Connect over USB, Bluetooth LE or the wireless receiver, tune trackpads and rear grips, aim with gyro motion controls and save per-game layouts.
  - title: Native DualSense and DualShock 4 HID on Windows
    body: Use PS5 DualSense, DualSense Edge and PS4 DualShock 4 natively over USB and Bluetooth on Windows without DS4Windows or XInput wrappers.
  - title: Linux motion controls and virtual Xbox 360 pad
    body: Wire gyro motion controls automatically for Dolphin and Azahar on Linux, and enable a virtual Xbox 360 controller for games that ignore remaps.
  - title: Windows touchscreens and desktop gamepad navigation
    body: Swipe to scroll and tap fields for the touch keyboard on Windows, or drive desktop views with D-pad, right-stick scrolling and Y to search.
  - title: In-game overlay chords and reliable reconnects
    body: Open the interactive Quick Access overlay mid-game on Windows (Back + Start) and Linux (Guide or Select + Start), with clean reconnect handling.
  - title: Live 60 Hz hardware diagnostics
    body: Measure stick drift, circularity error, trigger travel, polling rate, Linux evdev deadzones, Auto-fix drift, vibration and 17-button calibration.
---

## One Controller Studio, four focused tabs

Open **Settings › Controller** to land on **Controller Studio** with **Overview**, **Remaps**, **Test** and **Shortcuts** tabs. An interactive controller diagram highlights bindings visually, while the header shows your connected pad, switches button glyph styles (Xbox, PlayStation, DualSense, Switch Pro and Steam Deck) and sets your Confirm layout.

Press your controller's **Guide** button to open **Big Screen**, and configure **Shortcuts** for the interactive **in-game Quick Access overlay** on both Windows (**Back + Start** / **View + Menu**, or <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd>) and Linux (**Guide** or **Select + Start**, using **Select + Start** in Steam Game Mode), plus volume, screenshot and clip chords. Reconnecting a controller mid-session keeps the overlay and on-screen keyboard working cleanly, and held buttons wait for release before registering again.

## Original Steam Controller

Connect the original **Steam Controller** over USB, Bluetooth LE or its wireless dongle:

- Customize both trackpads (including Trackball mode) and the rear left/right grips directly inside Irori.
- Aim with gyro motion controls triggered by the input of your choice.
- Save distinct button and trackpad layouts per game.

## Native DualSense and DualShock 4 HID on Windows

On Windows, PlayStation 5 **DualSense**, **DualSense Edge** and PlayStation 4 **DualShock 4** controllers are read natively through HID over both USB and Bluetooth, without requiring DS4Windows or XInput translation layers even when Steam, SDL or a game switches a Bluetooth controller into extended report mode.

## Linux motion controls and virtual Xbox 360 controller

On Linux, Irori can configure motion controls automatically for **Dolphin** and **Azahar**. For games that ignore `SDL_GAMECONTROLLERCONFIG` remaps, enable Irori's **virtual Xbox 360 controller** so your custom button layouts still apply in-game. Per-device `gilrs`/SDL evdev keymaps also export directly into `EVIOCGRAB` so Bluetooth HID controllers keep exact button bindings while games run.

## Desktop gamepad controls and Windows touchscreens

You do not have to enter Big Screen just to pick a game with a controller or handheld screen:

- On desktop, navigate with the **D-pad**, scroll lists and grids with the **right stick**, switch tabs with `LB` / `RB`, and press **Y** to search on supported screens whenever Irori has focus and no game is running.
- On Windows touchscreens and handheld PCs, swipe directly to scroll and tap any text field to bring up the touch keyboard.

## Live 60 Hz hardware diagnostics and 17-button calibration

Switch to the **Test** tab to inspect your controller's hardware live at 60 Hz without opening a browser or external utility:

- Measure left and right stick drift and circularity error in real time.
- Watch analog trigger travel gauges, live controller polling rate and Guide button presses across Linux, macOS and Windows.
- Tune Linux kernel (`evdev`) deadzones, run **Auto-fix drift** or fire vibration tests with adjustable intensity.
- Click **Remap** to walk through the guided 17-button calibration wizard for non-standard USB pads and arcade sticks.

Live hardware telemetry runs only while the **Test** tab is open, and controller workers stay asleep while idle so background CPU overhead stays near zero.

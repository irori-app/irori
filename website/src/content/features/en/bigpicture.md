---
title: Big Screen, made for the couch
seoTitle: 'Big Screen console shell, in-game overlay, 10 layouts, trailers and Wayland session'
description: 'Controller-first Big Screen shell with 10 Home layouts, HD trailers, theme music, cartridge art, interactive Windows and Linux in-game overlay, and Wayland session.'
tag: Big Screen
summary: Controller-first console shell with 10 Home layouts, trailers, theme music, cartridge art, interactive Windows and Linux in-game overlay, and Performance Studio.
icon: tv
screen: bigpicture
flow: big-picture
order: 11
updated: 2026-12-28
related: [controller, emulators, library]
highlights:
  - title: 10 Home layouts and uncropped wide covers
    body: Choose Showcase, Dock, Tiles, Crossbar, Shelves, Spotlight, Cinema, Wall, Carousel or Compact with whole wide covers, retro proportions and unified motion.
  - title: Game trailers, theme music and cartridge art
    body: Watch custom preview clips or HD store trailers, play per-game or per-collection theme music, and display cartridge or disc art beside each logo.
  - title: Interactive in-game overlay on Windows and Linux
    body: Slide in Quick Access mid-game to adjust audio, frame limits, MangoHud presets, Gamescope scaling, achievements, notes, screenshots and OSK without leaving play.
  - title: Linux display and power controls
    body: Switch windows, adjust Wi-Fi, Bluetooth, brightness and TV refresh rates with 15-second rollback, and pause offline games on sleep.
  - title: Full-height Game Pages and Mod Tools
    body: Navigate top-bar Overview, Achievements, News and Details tabs with IGDB time-to-beat fallback, cheats, HD textures, Mod Hub and xEdit/BodySlide tools.
  - title: Standalone Linux Wayland session
    body: Install optional irori-session to boot directly into Big Screen from your display manager on KWin Wayland, Sway or Gamescope.
---

## A controller-first console shell

In 1.7.0, Big Picture becomes **Big Screen**. It runs inside Irori itself, launching with an animated bonfire-and-sword startup splash and a 12-cue tactile navigation soundscape. Open it with your controller's **Guide** button, press <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>B</kbd>, launch with `--big-screen` or `irori://bigscreen`, start from Steam Deck Game Mode, or boot directly into the optional Linux `irori-session` package. Existing `--big-picture` flags and `irori://bigpicture` links keep working.

Choose from ten Home layouts: **Showcase** (full-screen artwork and Play button), **Dock** (shortcuts under covers), **Tiles** (more games at once), **Crossbar** (horizontal collections, vertical games), plus **Shelves**, **Spotlight**, **Cinema**, **Wall**, **Carousel** and **Compact**. Wide covers display whole without cropping, retro box art keeps its original proportions, dynamic colors can match each game's artwork, background opacity is adjustable, and motion springs are unified across desktop, Big Screen and overlay. Appearance controls are grouped under **Customize**, and you can open any game spotted in the idle slideshow or hide titles from Home while keeping them in your library.

## Trailers, theme music and cartridge art

Highlight a game in Big Screen to watch a custom preview clip picked in **Edit details › Media** or an automatic HD store trailer (with configurable delay or off toggle). Assign theme music to individual games, collections or your whole library (a game's own soundtrack takes priority, and folder pickers let you choose the opening track); music pauses automatically while you play and resumes when you return.

For emulated consoles, Big Screen displays physical **cartridge and disc art** next to the game's logo. Open **Artwork** to switch to another cartridge or disc image or hide it for that title.

## Interactive in-game overlay on Windows and Linux

Press **Start** inside Big Screen or open **Quick Access** directly over a running game without leaving your session:

- **Windows**: press <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>O</kbd> or **Back + Start** (`View + Menu`) in windowed or borderless games (in exclusive fullscreen, Irori may switch to Big Screen instead).
- **Linux**: press **Guide** or **Select + Start** (use **Select + Start** in Steam Game Mode). Quick Access opens interactively over games on X11, Wayland with `wlr-layer-shell`, and integrated `gamescope -e` sessions; on GNOME Wayland and standard Gamescope it switches cleanly back to Big Screen.
- **Session, Performance, Audio, Controllers and System**: adjust per-game volume, switch audio outputs, check achievements, read journal notes, browse screenshots, type with the controller on-screen keyboard, or test supported frame limits and MangoHud settings with undo and clear notices when Steam or a game needs **Save & restart game**. With Gamescope integration, adjust scaling and sharpness live.
- **Multi-monitor tracking**: when a game moves to another monitor, the borderless overlay follows it when detectable and scales its panel, text and virtual keyboard together.

## Linux display and power controls

Inside **Quick Access › System** on Linux, switch between open windows or adjust Wi-Fi, Bluetooth and display brightness where supported. Testing a new resolution or refresh rate on a TV automatically reverts after 15 seconds if you do not confirm. Irori can also pause supported offline games automatically when your PC suspends and resume them on wake.

## Couch-ready Performance Studio and MangoHud Next

Open **Performance Studio** from Quick Access or any Game Page to tune games without touching a keyboard:

- Live-reload **MangoHud** presets, opt in to managed **MangoHud Next** on Linux x86-64 (with SHA-256 verification and rollback), configure **Frame Generation** (`LSFG-VK` 2.1 with LSFG 4.0 and HDR, `MAKO`, `afmf-linux`), **vkBasalt** Post-FX, **Gamescope** and **OptiScaler** upscaling (including FSR 4 upgrades), **Newest XeSS**, **Mesa AMD Anti-Lag** and per-game **Threaded OpenGL**.
- Switch targets on the fly with the cover-art **Scope Picker** and save Steam launch options and Proton versions together with **1-click Steam Launch Options sync**.
- Automatic conflict handling prevents duplicate MangoHud overlays under `gamescope --mangoapp` and resolves conflicting shaders when MAKO and MangoHud run together.

## Top-bar Game Pages, Cheats, HD textures and Mod Hub

Press **Y** in Home or Library to open the floating **virtual keyboard (OSK)** that filters your active collection or full library live.

Game pages place **Overview**, **Achievements**, **News** and **Details** tabs in the top bar so Achievements, News and Details use the full screen height:

- **Overview**: 3-section **HowLongToBeat** progress bar (with automatic IGDB time-to-beat fallback), screenshot strip with fullscreen lightbox, About card and **Related** recommendations.
- **Achievements**: full rarity tiers, **All / Unlocked / Locked** filters, spoiler-safe hidden achievement reveal and offline emulator achievements (Xenia Canary/Edge, ReXGlue, RPCS3, shadPS4, RetroAchievements).
- **Emulation & Mods**: toggle **Cheats & patches** (60 FPS, Widescreen, RetroAchievements Hardcore warnings) and **HD texture packs** right from game options, or open the **Mod Hub** to manage collections, profiles and **Mod Tools** like `xEdit` and `BodySlide` from the couch.

## Standalone Linux Wayland session and Steam Deck

Linux users can install the optional `irori-session` package to boot straight into Irori Big Screen from their display manager without starting GNOME, KDE Plasma or Xfce first. The session picks KWin Wayland (without `plasmashell`), Sway or standalone Gamescope automatically, keeps MangoHud, portals and controller features working, and returns cleanly to the login screen on logout.

When launched from Steam Deck Game Mode or Steam Big Picture, Irori opens directly into Big Screen, skips hiding in the tray and coordinates cleanly with Steam Input so controller presses are never double-counted.

## Quiet while you browse

Controller input runs on a dedicated blocking thread that wakes only on actual input events, keeping idle CPU near zero while you pick a game.

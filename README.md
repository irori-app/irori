<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/irori-lockup-dark.svg">
    <img alt="Irori" src="assets/brand/irori-lockup-light.svg" height="96">
  </picture>
</p>

<p align="center"><b>Every game you own, around one fire.</b></p>

<p align="center">
  <a href="https://github.com/irori-app/irori/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/irori-app/irori?color=ff6b2c&label=release"></a>
  <a href="https://github.com/irori-app/irori/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/irori-app/irori/total?color=ff6b2c&label=downloads"></a>
  <a href="https://github.com/irori-app/irori/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/irori-app/irori?color=ff6b2c"></a>
  <a href="https://discord.gg/SxqY7ExZxY"><img alt="Join the Irori Discord" src="https://img.shields.io/badge/discord-join%20the%20hearth-ff6b2c?logo=discord&logoColor=white"></a>
  <img alt="Linux, macOS and Windows" src="https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-ff6b2c">
  <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-ff6b2c">
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-ff6b2c"></a>
</p>

<p align="center">
  <a href="https://irori.app"><b>Website</b></a> ·
  <a href="#download"><b>Download</b></a> ·
  <a href="https://discord.gg/SxqY7ExZxY"><b>Discord</b></a> ·
  <a href="#highlights"><b>Highlights</b></a> ·
  <a href="SECURITY.md"><b>Security & Privacy</b></a> ·
  <a href="THIRD-PARTY-NOTICES.md"><b>Third-Party Notices</b></a> ·
  <a href="https://irori.app/features/"><b>Full Features</b></a>
</p>

<p align="center">
  <img alt="Irori 1.6.0 library grid with playtime badges, review score and recent activity sorting, and revamped Focus mode with Capsule Bento game details and Related games" src="docs/screenshots/flow-library-focus.gif" width="100%">
</p>

Stop juggling six launchers just to find what you already own. Irori is a native Rust game launcher rendered directly on your GPU with GPUI for Linux, macOS, and Windows. It pulls 13 stores and sources (Steam, Epic Games, GOG, Amazon Games, itch.io, ZOOM Platform, PlayStation Network read-only, Battle.net, EA app, Ubisoft Connect, Rockstar, Microsoft Store / PC Game Pass, and PC recompilations) alongside 52 emulated platforms, complete local eXo preservation packs, and sideloaded games into one fast library with zero embedded browser bloat.

You get click-and-play defaults on day one. When you want deeper tuning, Irori puts revamped Bento game settings, a 1-click Hex Patcher, unified Frame Generation (`LSFG-VK`, `MAKO`, `afmf-linux`, Smooth Motion), Split Studio MangoHud, OptiScaler, surgical `ReShade.ini` controls, 1-click RenoDX HDR, Wine/Proton/Sikarugir/DXMT management, a built-in PC Mod Store with optional Steam Workshop, controller remapping, save backups, Linux and Windows game sandboxing, and a 10-foot Big Picture mode right inside the same window.

Irori collects zero telemetry, analytics, or remote crash reports. Read [SECURITY.md](SECURITY.md) for the exact network endpoints, `AES-256-GCM` encrypted credential storage (including SteamGridDB and optional GitHub API tokens), and vulnerability reporting. Read [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for protocol ports, vendored crates, catalog credits, and behavioral references.

## Download

Install on any Linux distribution in one command (auto-detects `apt`, `dnf`, `zypper`, and `pacman`, or installs to `~/.local` on SteamOS, Bazzite, Fedora Atomic, and NixOS):

```bash
curl -fsSL https://packages.irori.app/install.sh | sh
```

For a no-sudo user install on any distribution (with built-in in-app updates), run `curl -fsSL https://packages.irori.app/install.sh | sh -s -- --user`. On NixOS, prefer the nixpkgs package (see **NixOS (nixpkgs)** below).

| Platform | Package | Download |
| --- | --- | --- |
| Linux | AppImage (any distro, updates itself) | [Irori-x86_64.AppImage](https://packages.irori.app/download/linux-appimage/) |
| Linux | Flatpak bundle (Steam Deck, Bazzite; Flathub starts with 1.4.1) | [Irori-linux.flatpak](https://packages.irori.app/download/linux-flatpak/) |
| Linux | `.deb`, `.rpm`, `.pkg.tar.zst`, ARM64 | [Latest release](https://github.com/irori-app/irori/releases/latest) |
| Windows | Installer (per-user, no admin rights) | [Irori-windows-setup.exe](https://packages.irori.app/download/windows-setup/) |
| Windows | Portable archive | [Irori-windows-portable.zip](https://packages.irori.app/download/windows-portable/) |
| macOS | Signed and notarized disk image (Apple silicon) | [Irori-macos-arm64.dmg](https://packages.irori.app/download/macos-arm64/) |
| macOS | Signed and notarized disk image (Intel) | [Irori-macos-x86_64.dmg](https://packages.irori.app/download/macos-x86_64/) |

All release files and `SHA256SUMS` are also listed on the [latest release](https://github.com/irori-app/irori/releases/latest) and [irori.app/download](https://irori.app/download/).

<details>
<summary><b>How to install</b></summary>

<br>

| System | File | Install |
| --- | --- | --- |
| Any Linux distribution (recommended) | `Irori-*-x86_64.AppImage` | `chmod +x Irori-*-x86_64.AppImage && ./Irori-*-x86_64.AppImage` (supports built-in in-app updates with rollback, Gear Lever, and `.zsync` delta updates) |
| Steam Deck, Bazzite, immutable Linux | `Irori-*-linux.flatpak` | `flatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo && flatpak install --user ./Irori-*-linux.flatpak` |
| Debian, Ubuntu, Mint, Pop!_OS | `irori_*-1_amd64.deb` | `sudo apt install ./irori_*_amd64.deb` |
| Fedora, openSUSE | `irori-*-1.x86_64.rpm` | `sudo dnf install ./irori-*.x86_64.rpm` |
| Arch, Manjaro, EndeavourOS, CachyOS | `irori-*-1-x86_64.pkg.tar.zst` | `sudo pacman -U irori-*-x86_64.pkg.tar.zst` |
| NixOS | nixpkgs `irori` | Add `pkgs.irori` to `environment.systemPackages` (see **NixOS (nixpkgs)** below) |
| Windows 10 and 11 (recommended) | `Irori-*-windows-setup.exe` | Run it: installs for your user with no administrator rights required |
| Windows 10 and 11, portable | `Irori-*-windows-portable.zip` | Extract anywhere and run `irori.exe`; config, data, and cache stay in that folder |
| macOS 12+ (Apple silicon / Intel) | `Irori-*-macos-*.dmg` | Open the `.dmg` and drag Irori to `Applications` |

Irori has been accepted into SignPath Foundation for Windows Authenticode code signing (artifact configurations are in place; until production signing is enabled, Windows builds may trigger a SmartScreen warning on first launch: choose **More info**, then **Run anyway**). See [SECURITY.md](SECURITY.md#verifying-release-artifacts) for checksum and SLSA provenance verification.

</details>

<details>
<summary><b>Linux repositories (apt, dnf, zypper, pacman)</b></summary>

<br>

Signed repositories hosted at `packages.irori.app` for mutable distributions (Fedora COPR and AUR publishing are planned; on immutable desktops such as SteamOS or Bazzite, use `--user`, the Flatpak bundle, or the AppImage above).

Debian, Ubuntu, Linux Mint, Pop!_OS:

```bash
sudo apt install -y curl
curl -fsSL https://packages.irori.app/irori.gpg | sudo tee /usr/share/keyrings/irori.gpg > /dev/null
curl -fsSL https://packages.irori.app/irori.list | sudo tee /etc/apt/sources.list.d/irori.list
sudo apt update && sudo apt install irori
```

Fedora, Nobara, Ultramarine:

```bash
sudo curl -fsSLo /etc/yum.repos.d/irori.repo https://packages.irori.app/irori.repo
sudo dnf install irori
```

openSUSE (Tumbleweed, Leap):

```bash
sudo rpm --import https://packages.irori.app/irori.asc
sudo curl -fsSLo /etc/zypp/repos.d/irori.repo https://packages.irori.app/irori.repo
sudo zypper refresh && sudo zypper install irori
```

Arch Linux, Manjaro, EndeavourOS, CachyOS:

```bash
curl -fsSLo /tmp/irori.asc https://packages.irori.app/irori.asc
sudo pacman-key --add /tmp/irori.asc && sudo pacman-key --lsign-key 6DD7B72703FE3BD5C719F4CE6FE681AB798DF656
grep -Eq '^[[:space:]]*\[irori\][[:space:]]*$' /etc/pacman.conf || printf '\n[irori]\nServer = https://packages.irori.app/arch/$arch\n' | sudo tee -a /etc/pacman.conf
sudo pacman -Syu --needed irori irori-sign-in
```

</details>

<details>
<summary><b>NixOS (nixpkgs)</b></summary>

<br>

Irori is available in nixpkgs:

| Package | Use it on |
| --- | --- |
| `irori` | x86_64. Runs Irori inside the Steam runtime, like nixpkgs' `heroic` and `lutris`, so downloaded tools and native games find the libraries they expect. |
| `irori-unwrapped` | aarch64, or x86_64 without the Steam runtime. |

Add it to your NixOS configuration, then run `sudo nixos-rebuild switch`:

```nix
{ pkgs, ... }:
{
  environment.systemPackages = [ pkgs.irori ];

  # 32-bit graphics drivers for Proton and 32-bit games (already on with programs.steam.enable)
  hardware.graphics.enable32Bit = true;

  # Optional: tools Irori uses when they're installed
  programs.gamemode.enable = true;
  programs.gamescope.enable = true;
}
```

To try it without installing, run `nix run nixpkgs#irori` (needs flakes enabled) or `nix-shell -p irori --run irori`.

With Home Manager, use `home.packages = [ pkgs.irori ];` instead.

Updates arrive with nixpkgs: Irori's in-app updater is turned off in this build. To run the latest `main` instead, use the flake (see [With Nix](#with-nix)).

On aarch64, Irori downloads arm64 Proton builds with FEX built in, so Windows games need no extra setup. Native x86 programs need an x86 emulator registered through binfmt_misc, such as `boot.binfmt.emulatedSystems = [ "x86_64-linux" ];`.

</details>

<details>
<summary><b>Windows (Scoop)</b></summary>

<br>

With [Scoop](https://scoop.sh) (`winget` publishing is planned):

```powershell
scoop bucket add irori https://github.com/irori-app/scoop-bucket
scoop install irori
```

Run `scoop update irori` to install new versions.

</details>

<details>
<summary><b>macOS (Homebrew)</b></summary>

<br>

With [Homebrew](https://brew.sh):

```bash
brew install --cask irori-app/tap/irori
```

Run `brew upgrade --cask irori` to install new versions.

</details>

To build from source, see [Building](#building).

## Highlights

### 13 stores, global priority, revamped Focus mode, and Viewer mode

Switch from Heroic, Lutris, Bottles, Faugus Launcher, or Playnite (on Windows) in one click. Irori detects installed launchers cleanly, imports your accounts, installed games, settings, favorites, categories, and playtime, keeps Heroic store installs (Epic, GOG, Amazon, ZOOM, and sideloads) synced every 15 minutes, and organizes every store inside a master-detail Stores Hub.

- Connect multiple accounts per store, star your default account in one click, auto-switch Steam accounts across Windows, macOS, and Linux, and drag connected stores into a global store priority order so uninstalled grouped copies open your preferred store first.
- Add PlayStation Network as an opt-in read-only source (via NPSSO cookie) to import played PS4 and PS5 games, playtime, last-played dates, and trophies alongside Steam (with automatic detection of newly installed games, Windows Steam bottles on macOS, and optional Aurelia Steam Workshop), Epic EOS/EGL controls, GOG Galaxy, itch.io, and Microsoft Store / PC Game Pass on Linux.
- See per-game playtime right on grid cards, sort strictly by Metacritic, OpenCritic, or IGDB review scores (with 1-click bulk fetch and ETA) or Steam-style `Recent activity`, and roll random picks in `Surprise me` with parallel metadata prefetch, synthesized sound effects, and a persistent Mute toggle.
- Switch between Grid, sortable List, and revamped Focus mode (`Alt+1` to `Alt+3`): Focus mode pairs a resizable 2-line or 3-line List or Covers sidebar (with header search and filters) with a Capsule Bento game details pane, inline screenshot strip, expandable trailer, and overhauled single-row Related games.
- Turn on Viewer mode (`Settings > General > Library` or command palette) to browse and curate without Play, Install, Update, Repair, Uninstall, or shortcut actions, and press `Ctrl+H` (or use `Ctrl+K`) to toggle hidden games instantly.

<p align="center">
  <img src="docs/screenshots/flow-stores-hub.gif" width="100%" alt="Stores Hub master-detail view showing PlayStation Network, global store priority drag list, multi-account controls, Steam Aurelia and Workshop settings, Epic EOS and GOG Galaxy options, and external launcher importers"><br>
  <sub><b>Stores Hub with 13 sources, PlayStation Network, global store priority, multi-account controls, and launcher importers</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/flow-library-display.gif" width="100%" alt="Library header with micro-badge tab counts, Display popover, collapsible Filters, playtime grid cards, and Surprise me reel"><br>
  <sub><b>Edge-to-edge Library header, Display studio, collapsible filters, hybrid collections, and Surprise me</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/flow-viewer-hidden.gif" width="100%" alt="Toggling Viewer mode to hide launch and install actions and using Ctrl+H and the command palette to toggle hidden games"><br>
  <sub><b>Viewer mode for clean catalog browsing and Ctrl+H hidden games toggle</b></sub>
</p>

### Direct links, torrents, and resumable store downloads

Every download lives in one unified queue: store installs, game patches, Wine and emulator component updates, Irori app updates, and standalone files you grab from the web.

- Click `+ Add download` directly from the Downloads screen to paste an HTTP/HTTPS link, a `magnet:` URI, or a local `.torrent` file, then choose whether to auto-extract archives and register the game in your Library automatically.
- Resume multi-chunk store downloads across pauses or crashes using verified mid-file checkpoints (including Epic v3/v4 chunk wire headroom and Amazon 0-byte manifest files), accelerate large single files with parallel-range transfers, and adjust live bandwidth limits on the fly.
- Run opt-in BitTorrent transfers through local `aria2c` with file selection preview and automatic stop at 100% with zero seeding.
- Watch real-time transfer rates alongside remaining disk space on the Downloads screen, with compact live progress pills in the sidebar and topbar.

<p align="center">
  <img src="docs/screenshots/flow-downloads-link.gif" width="100%" alt="Opening Add download from the idle Downloads screen, pasting a direct link, configuring auto-extract and Library import, and starting a live transfer"><br>
  <sub><b>Direct HTTP/HTTPS and opt-in BitTorrent downloads with auto-extract and automatic Library registration</b></sub>
</p>

### Revamped Bento Game Settings, Hex Patcher, Frame Gen, and zero-guesswork setup

Tune every game in a full-width Bento settings layout (grouped into `Run`, `Graphics & overlay`, `Extras`, and `System` over a soft ambient backdrop) while keeping click-and-play defaults out of the way until you need them.

- Use `Prepare for first launch` to prefetch runtimes while online, build prefixes with reusable Winetricks profiles and presets (DirectX extras, Visual C++, XAudio, Core Fonts), and detect bundled Windows redistributables via PE imports or `installscript.vdf`. Drop standalone `.exe`/`.msi` setups or Linux archives into `Run Installer` or `Add game` (creating Wine prefixes directly for portable games, unpacking Linux archives natively, and auto-handling skinned itch.io Inno Setup installers with `mfc42` and `innoextract`).
- Apply custom binary fixes right inside Game Settings with the 1-click **Hex Editor** (ultrawide fixes, FPS unlocks, custom patches) with automatic executable backup and restore.
- Configure Linux performance and visuals in one place: Split Studio MangoHud (staying expanded under per-game `Inherit global` and auto-promoting on first edit), unified **Frame Generation** selector (`LSFG-VK`, `MAKO` Renderer with Target FPS adaptive mode and spatial scaling, `afmf-linux` on AMD GPUs, NVIDIA Smooth Motion, with 1-click LSFG-VK/AFMF install), **OptiScaler** bento UI (DLSS/FSR 2.1-3.1/XeSS, FSR 4 upgrade, `FakeNVAPI`, `OptiPatcher`), dedicated **ReShade** section with surgical `ReShade.ini` controls, 1-click **RenoDX HDR** with automatic Unreal Engine and Unity add-on detection, **vkBasalt**, **Gamescope HDR**, unified Steam launch options composer, and 1-click `gpu-screen-recorder` Flatpak install for Clips.
- Manage Wine and Proton runtimes in a scrollable split-pane Wine Manager covering nine Linux families, macOS **Sikarugir WS12** engines, opt-in **DXMT** DirectX 10/11-to-Metal translation, Game Porting Toolkit, Wine-Crossover, Wine-Staging-macOS, Steam linking, `-latest` auto-updates, custom launcher prefix folders, and one-click rollback.
- Run untrusted titles inside a Linux `bubblewrap` sandbox or opt-in **Windows Sandbox** (restricted local user with WFP network blocking, off by default), install Ludusavi in one click for save backups, add an optional personal GitHub API token in Settings to avoid 60 req/hr release rate limits, and read failed launches in plain English with Easy/Raw logs.

<p align="center">
  <img src="docs/screenshots/flow-game-settings.gif" width="100%" alt="Revamped per-game Bento Settings showing grouped sidebar, Frame Generation selector, OptiScaler, surgical ReShade.ini, RenoDX HDR, Winetricks profiles, and the custom Hex Editor"><br>
  <sub><b>Revamped Bento Game Settings with Hex Patcher, Frame Generation, OptiScaler, ReShade, RenoDX HDR, and Winetricks profiles</b></sub>
</p>

### Built-in PC Mod Store, Steam Workshop, 52 emulated platforms, 1,700+ recompilations, deals, and news

Your PC mods, retro consoles, native fan ports, deal hunting, and game patch notes sit right next to your modern PC catalog.

- Browse and install PC mods from `Stores > Mods` across Thunderstore, GameBanana (no API key needed), Nexus Mods (personal API key, companion window, `nxm://` handoff), and **Steam Workshop** (via opt-in external Aurelia helper). Filter by collections or installed games, switch mod profiles (`Default`, custom, `Play Vanilla`), resolve per-file conflicts without deleting archives, run FOMOD installers, edit `.ini`/`.cfg`/`.json`/`.toml` configs visually with `.irori-default` backups, auto-route loose `.psarc` mods into `cache_pc/psarc/`, and automatically probe `fuse-overlayfs` mountability (falling back cleanly to file links on NixOS/containers).
- Set up **52 emulated platforms** from a visual `Emulators` grid with vector logos and a curated 1-click engine catalog per system: managed builds including RetroArch (with searchable core manager and `fbneo`/`mame` Arcade cores), **Lichii** (Nintendo Switch 1 & Switch 2), cross-OS **RPCS3**, DuckStation, PCSX2, PPSSPP, DOSBox Staging, DOSBox-X, 86Box, GSplus, DREAMM, Flycast, melonDS, mGBA, Azahar, Gopher64, Vita3K, and DOOM `IWAD` detection, plus Saturn, PC Engine CD, 3DO, CD-i, Neo Geo CD, 32X, SG-1000, Atari 2600/7800/Lynx/Jaguar, Virtual Boy, WonderSwan, Neo Geo Pocket, MSX, and ColecoVision. ROM scanning normalizes Redump/No-Intro folders, inspects `.chd` (pure-Rust CHD v5 reader with RetroAchievements CHD hashing), `.rvz`/`.wia`, Genesis `.bin`, and `.zip`/`.7z` archives without extracting, links subdirectory BIOS files, exposes per-folder system overrides with unrecognized-file diagnostics, and discovers complete local eXo packs (`eXoDOS`, `eXoWin3x`, `eXoWin9x`, `eXoAppleIIGS`, `eXoDREAMM`, `eXoScummVM`, `eXoIF`, `eXoDemoscene`, and `RLP`).
- Browse over 1,700 grouped native PC ports, decompilations, and static recompilations in `Stores > Recomp` (powered by [RecompLauncher](https://recomplauncher.com)) with SHA-256 verified GitHub installs and non-destructive BYOD ROM/ISO linking.
- Spot direct `Free to claim` games and regional historical lows in `Stores > Deals` across 14 stores with ProtonDB ratings and optional GG.deals integration, and follow Steam patch notes, pure-Rust RSS Reader Mode, and Releases in `Stores > News` with inline YouTube/MP4 theater playback.

<p align="center">
  <img src="docs/screenshots/flow-mods-store.gif" width="100%" alt="Built-in PC Mod Store filtering games by collection, browsing Thunderstore, GameBanana, and Nexus mods, and opening a mod detail sheet"><br>
  <sub><b>Built-in PC Mod Store aggregating Thunderstore, GameBanana, Nexus Mods, and optional Steam Workshop with profiles and Config Editor</b></sub>
</p>

### Couch-ready Big Picture and unified Controller Hub

Pick up a controller on your desktop, living-room TV, Steam Deck, or Bazzite handheld and run everything without touching a mouse.

- Launch Big Picture with `Ctrl+Shift+B`, by holding Guide, or automatically inside Steam Gaming Mode. Obsidian glass chrome frames a translucent `LB / Home / Library / RB` top bar with a tabular clock, horizontal custom collection rail, `Recent activity` Sort chip, docked virtual keyboard (OSK) triggered with `Y` for live search, tabbed 10-foot Game Details (`Overview & Media`, `Achievements`, `Compatibility`, `Details`), quick inline mod toggles, `Prepare for first launch`, eight themes, and TV scaling up to 200%.
- Open the in-game overlay with Guide (or custom Guide chords) to adjust volume, microphone, frame limits, replay clips, and `Mark this moment` bookmarks alongside live achievement toasts.
- Navigate desktop mode in 2D with a controller, or open `Settings > Controller` for the unified Controller Hub: click any button on the interactive front diagram to rebind `Big Picture` controls or `In games` remaps (applied automatically to non-Steam games and exportable as Steam launch options), and switch to `Test` to measure live stick drift, circularity error, polling rate, Linux kernel (`evdev`) deadzones, `Auto-fix drift`, and vibration patterns with adjustable intensity.

<p align="center">
  <img src="docs/screenshots/flow-big-picture.gif" width="100%" alt="Big Picture mode with Obsidian glass chrome navigating the horizontal collections rail, opening the docked virtual keyboard to filter games live, and viewing Game Details"><br>
  <sub><b>Big Picture with Obsidian glass chrome, custom collection rail, live OSK search, and 10-foot Game Details</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/flow-controller-overview.gif" width="100%" alt="Settings Controller hub switching between Big Picture, In games remaps, and live Test diagnostics on the interactive controller diagram"><br>
  <sub><b>Unified Controller Hub with interactive button remapping, live stick and polling diagnostics, and vibration tests</b></sub>
</p>

For the full feature reference across all screens and platforms, visit [irori.app/features](https://irori.app/features/).

## Feature Maturity

| Area | Status | Notes |
| --- | --- | --- |
| Epic Games, GOG, Steam, Sideload | Stable | Native Rust Epic and GOG protocols; local and optional Steam sync with multi-account auto-switch, macOS Windows Steam bottles, and optional Aurelia Workshop; global store priority; automatic `.exe`/`.msi` and native Linux archive detection |
| Heroic / Lutris / Bottles / Faugus / Playnite import, Wine / Proton / umu / Sikarugir / DXMT, Bento Game Settings, Split Studio MangoHud, Unified Controller Hub | Stable | One-click migration with Heroic store auto-sync, split-pane runtime manager with Winetricks profiles and rollback, Hex Patcher, Frame Generation (`LSFG-VK`/`MAKO`/`afmf-linux`/Smooth Motion), `Prepare for first launch`, Ludusavi backups, live HUD studio, and controller overview/tester/remapper |
| Amazon Games, itch.io, ZOOM Platform, PlayStation Network (read-only), Emulators (52 platforms), Local eXo collections, PC Mod Store | Beta | Functional store installs and updates, itch.io enabled by default with playtime sync, read-only PSN PS4/PS5 library and trophies, 52 emulated platforms (including Lichii Switch 1 & 2, pure-Rust CHD v5/RVZ scanning, and per-folder overrides), full local eXo suite, and Thunderstore/GameBanana/Nexus/Workshop mod management |
| PC Recompilations (`Recomp`), News & RSS Reader, Direct link / BitTorrent downloads, Windows Sandbox | Beta | RecompLauncher catalog with SHA-256 GitHub installs and BYOD linking; Steam patch notes, Reader Mode, and Releases; opt-in `aria2c` BitTorrent with zero seeding; opt-in Windows Sandbox restricted user isolation |
| Xbox / PC Game Pass on Linux (`msixvc`/`msstore` + Nexus Runtime), Lutris scripts, OptiScaler, RenoDX | Experimental | Opt-in integrations; Xbox user store ID keys and cached package registration; per-game OptiScaler bento UI, surgical `ReShade.ini`, and 1-click RenoDX HDR with SHA-256 clean removal |
| Non-English translations (18 languages besides English) | Active | Shipped across all 19 locales with automatic OS language detection and English fallback for untranslated keys |

## Performance

Irori runs as a single native Rust process with virtualized grids (Library, Mod Store, Art Picker, Gaming News, and Releases), demand-driven frame scheduling on Wayland and X11/XWayland, event-driven OS wakeups (`pidfd_open` and `poll` on Linux, single consolidated `WatchHub`), lazy gamepad initialization, lazy catalog loading, and byte-budgeted `LruImageCache` disk/GPU caches. In 1.6.0, disabling `mimalloc` transparent huge pages (THP), evicting inactive pages and caches on route leave/minimize/game launch, tightening Vulkan VRAM allocation (`gpui-pre-wgpu`), switching to key-split zstd locales, and enabling `fat` LTO with `opt-level = "s"` defaults and `--icf=safe` cut the stripped Linux release binary from `200.5 MiB` to `81.1 MiB` (`77.8 MiB` on Flatpak/Nix, crash backtraces preserved), cut real-library open-window RAM by `60.4%`, and cut desktop VRAM by up to `66.5%` post-resize and `79.8%` minimized. Closing windows to tray releases both Linux Vulkan and Windows D3D11 GPU contexts (`0.00 MiB` VRAM) and sweeps `mimalloc` worker heaps back to the OS.

Measured on Linux (`Irori 1.6.0`, CachyOS, KDE Wayland, AMD Radeon RX 9070 XT `radv`, `81.1 MiB` stripped binary, `docs/benchmarks/compare.py` 3 rounds, cool binary cache, `--settle 45 --idle 30`, host overlays disabled):

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) |
| --- | --- | --- | --- |
| 0 games (synthetic empty) | 116.5 MiB | 1 | 0.00 % |
| 300 games (rich synthetic + art) | 132.4 MiB | 1 | 0.00 % |
| 1,000 games (rich synthetic + art) | 136.6 MiB | 1 | 0.00 % |
| 1,416 games (real multi-store library) | 168.3 MiB (`148.9 MiB` at `1280x800`) | 1 | 0.00 % |

Even after navigating 10 game pages, Game Settings, App Settings, all 5 Stores tabs, and Downloads on the same 1,416-game real library, open-window memory stays at `198.6 MiB` (`195.0 MiB` after 60s idle with `21` threads and `0.00%` CPU on X11/XWayland, `157.2 MiB` hidden to tray with `17` threads and `0 MiB` VRAM, peak `VmHWM` `245.7 MiB`). In the historical `0.2.0` empty-profile comparison (`--settle 45`, `--idle 30`), Irori used 87.5 MiB across 1 process while Heroic 2.22.4 used 478.2 MiB across 7 processes. See [docs/BENCHMARKS.md](docs/BENCHMARKS.md) for methodology, screenshots, hardware details, and limits, and [AGENTS.md](AGENTS.md) for runtime footprint rules and profiling commands.

## Building

Requires Rust 1.95+. Linux needs GPUI system libraries (Vulkan, Wayland, X11/xcb, xkbcommon, fontconfig, freetype); the optional `irori-sign-in` helper also uses GTK 3 and WebKitGTK 4.1 (`cargo build -p irori-sign-in`).

```bash
cargo run --release -p irori
# Optional per-user Linux desktop install:
packaging/install.sh
```

### With Nix

The flake in this repository builds Irori from the checkout, on x86_64 and aarch64 Linux (flakes must be enabled):

```bash
nix run                          # build and start Irori
nix build && ./result/bin/irori  # build only; the result is in ./result
nix build .#irori-unwrapped      # without the Steam runtime (the default on aarch64)
nix develop                      # shell with Rust, the system libraries and the test tools
```

Both the packages and the shell use the Rust version pinned in `rust-toolchain.toml`, the same one CI and releases use. On x86_64, the default package runs Irori inside the Steam runtime, like the nixpkgs package. `nix develop` provides everything the commands in [AGENTS.md](AGENTS.md#verification-commands-and-pull-request-gate) need (`cargo`, `clippy`, `rustfmt`, `rust-analyzer`, `cargo-nextest`, `cargo-deny`, `xvfb-run` and `python3`), so `cargo run --release -p irori` works inside it. Without cloning, `nix run github:irori-app/irori` builds the latest `main`.

To install a build of `main` on NixOS, add the flake as an input and use its package in place of `pkgs.irori`. Note there is no binary cache, so you will compile irori with this method.

```nix
# flake.nix
inputs.irori.url = "github:irori-app/irori";

# configuration.nix (with inputs passed through specialArgs)
environment.systemPackages = [ inputs.irori.packages.${pkgs.stdenv.hostPlatform.system}.default ];
```

See [docs/RELEASING.md](docs/RELEASING.md) for release packaging, channel publishing, and pre-release hardware verification.

## Layout

| Path | Purpose |
| --- | --- |
| `crates/core`, `crates/secrets`, `crates/services` | Domain model, `Paths`, encrypted logins, library facade |
| `crates/runtime`, `crates/engines`, `crates/mods`, `crates/reshade` | Wine/Proton/umu, emulators, mod store/installers, ReShade/RenoDX/OptiScaler |
| `crates/depot`, `crates/web-downloads`, `crates/epic`, `crates/gog`, `crates/amazon`, `crates/ms*`, `crates/recomp` | Checkpointed downloads, direct/BitTorrent queue, native store protocol crates, Recomp catalog client |
| `crates/store-*`, `crates/extras`, `crates/scripts`, `crates/ludusavi`, `crates/sync`, `crates/troubleshoot` | Store integrations, importers, trackers, Lutris scripts, save backups, sync, diagnostics |
| `crates/ui`, `crates/feature-*`, `crates/irori`, `crates/sign-in` | GPUI interface, screens, shell binary, sign-in helper |

See [AGENTS.md](AGENTS.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for crate rules.

## Notes

- Store sign-ins use the optional `irori-sign-in` helper window (WebKitGTK on Linux, WKWebView on macOS, WebView2 on Windows) and fall back to your system browser when omitted.
- Opt-in integrations (PlayStation Network read-only, Steam Aurelia helper, Windows Sandbox, GitHub API token, IGDB, VNDB, SteamGridDB, GG.deals, Discord Rich Presence, Sunshine/Apollo sync, and LaunchBox artwork) stay disabled or idle until you turn them on or look up a game.
- `IRORI_HOME` relocates all config, data, and cache directories under one root (on Windows, a `portable` file next to `irori.exe` does the same).
- Compare trade-offs with Heroic, Lutris, Playnite, LaunchBox, and OpenBoxGL on [irori.app/compare](https://irori.app/compare/): mature launchers still hold advantages in battle-tested Flathub distribution (Heroic), legacy community install scripts (Lutris), Windows plugin ecosystems (Playnite), 3D retro databases (LaunchBox), or local REST/plugin APIs (OpenBoxGL).
- For contribution scope, localization parity across all 19 languages, and engineering guardrails, check [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for bundled assets, vendored crates, upstream store protocol attributions, and behavioral references.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and our [code of conduct](CODE_OF_CONDUCT.md) before opening a pull request. Questions, setup help, and testing happen on the [Irori Discord](https://discord.gg/SxqY7ExZxY).

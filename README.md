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
  <a href="docs/FEATURES.md"><b>Full Features</b></a>
</p>

<p align="center">
  <img alt="Irori library showing installed games across multiple stores, compact capsule collection tabs, pinned sidebar collections, and the connected topbar brand rail" src="docs/screenshots/library-collections.webp" width="100%">
</p>

Irori is a native Rust game launcher rendered on your GPU with GPUI for Linux, macOS, and Windows. It gathers your Epic Games, GOG, Amazon Games, ZOOM Platform, itch.io, Steam, PC recompilations, emulated, eXo, and sideloaded games into one library without shipping an embedded web browser.

Safe defaults are picked upfront so installing or launching a game takes a few clicks. Deeper controls for Wine, Proton, umu, HUD presets, upscalers, mods, save backups, emulators, and Big Picture sit inside organized sub-tabs until you want them.

Irori collects zero telemetry, analytics, or remote crash reports. Read [SECURITY.md](SECURITY.md) for the exact network endpoints, encrypted credential storage (`AES-256-GCM`, including SteamGridDB API keys), and vulnerability reporting. Read [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for protocol ports, vendored crates, catalog credits, and behavioral references.

## Download

Quick install on any Linux distribution (auto-detects `apt`, `dnf`, `zypper`, and `pacman`, or installs to `~/.local` on SteamOS, Bazzite, Fedora Atomic, and NixOS):

```bash
curl -fsSL https://packages.irori.app/install.sh | sh
```

For a no-sudo user install on any distribution (with built-in in-app updates), run `curl -fsSL https://packages.irori.app/install.sh | sh -s -- --user`.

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
| Windows 10 and 11 (recommended) | `Irori-*-windows-setup.exe` | Run it: installs for your user with no administrator rights required |
| Windows 10 and 11, portable | `Irori-*-windows-portable.zip` | Extract anywhere and run `irori.exe`; config, data, and cache stay in that folder |
| macOS 12+ (Apple silicon / Intel) | `Irori-*-macos-*.dmg` | Open the `.dmg` and drag Irori to `Applications` |

Windows builds are not Authenticode-signed yet, so SmartScreen may warn on first launch: choose **More info**, then **Run anyway**.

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

### Click-and-Play setup

A fresh install opens in your OS language (across 19 supported languages) with a 4-step opt-in onboarding flow and a scrollable Getting Started guide. Nothing connects without asking first: you choose which stores to link, pick install drives from cards showing free space, and optionally run a short guided tour (or a 2-step controller welcome screen in Big Picture).

- Auto-detects installed Proton, Wine, and umu runtimes, default prefixes, controllers, emulators, ROM folders, local eXo collections, and secondary drives so games launch without manual path setup.
- Imports existing libraries, accounts, installs, settings, favorites, categories, and playtime in one click from Heroic, Lutris, Bottles, Faugus Launcher, and Playnite (on Windows).
- Installs Ludusavi in one click from `Settings > Saves & backup` or any game's save backups panel on Linux x86_64, Apple Silicon macOS, and Windows, verifying checksums before turning on local save backups.
- Indexes every game, Settings page, individual setting, and shell action in Global Search (`Ctrl+K`) and Quick Launcher (`Ctrl+Alt+K`) with relevance ranking and bilingual, accent-insensitive matching.
- Explains failed launches in plain language with direct fix buttons, and groups current app logs, game logs, and crash reports (with home-path redaction on by default) inside `Settings > Logs`.

### Desktop Game Pages and Big Picture

Desktop Game Pages scale to fit both compact laptops and ultrawide displays (`2560x1080` and `3440x1440`). The top strip puts playtime, achievements, a segmented HowLongToBeat bar, and your star rating above a Cinema trailer and screenshot rail, capsule info tabs, and a scrollable `More actions` menu that groups Wine prefix tools, multi-item Shortcuts, and multi-store Copies into submenus.

Big Picture uses a 10-foot interface that activates in Steam Gaming Mode on Steam Deck and Bazzite. Home places every non-empty custom collection (with its own icon and color) on a horizontal rail beneath a translucent `LB / Home / Library / RB` top bar. When you press `Y` with a controller, a docked virtual keyboard (OSK) with Alpha and Symbols layers filters the active Home collection or the full Library live as you type, while physical keyboards keep the inline text field.

<p align="center">
  <img src="docs/screenshots/game-page.webp" width="100%" alt="Fluid desktop Game Page on an ultrawide monitor showing Dead Island 2 with hero art, compatibility badges, segmented HowLongToBeat KPI bar, multi-column trailers and screenshots, capsule info tabs, and inspector cards"><br>
  <sub><b>Fluid desktop Game Page with integrated HowLongToBeat KPI bar, capsule tabs, and adaptive Cinema media rail</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/big-picture-home.webp" width="100%" alt="Big Picture Home showing Crimson Desert Cinema hero art behind the translucent top-bar capsule, horizontal collection rail with custom icons and colors, and installed game cards"><br>
  <sub><b>Big Picture Home with translucent top-bar capsule, horizontal collection rail, and Cinema hero art</b></sub>
</p>

### News and PC Recompilations

`Stores > News` brings together official Steam patch notes for your games (`My games`), PC gaming articles in a pure-Rust RSS/Atom Reader Mode (`Gaming news`, with 5 presets and custom feed URLs in any language), and a `Releases` calendar highlighting major upcoming PC launches and Early Access `1.0` graduations across a searchable 37-day window. No Steam login or API key is required. Both Steam announcements and Gaming news articles show inline images, 2-column galleries, and inline-playable videos (YouTube HLS and direct MP4/WebM) with a centered theater view over a dimmed blurred backdrop and one-click `yt-dlp` installation when missing.

`Stores > Recomp` lists over 1,700 grouped native PC ports, decompilations, and static recompilations from the open [RecompLauncher](https://recomplauncher.com) catalog. Irori resolves developer releases from GitHub with SHA-256 verification (using GitHub's web release routes first to avoid hourly API limits), binds Proton or Wine for Windows-only builds, links Bring-Your-Own-Data ROMs or ISOs without modifying your originals, and keeps saves, mods, and texture packs when uninstalling.

<p align="center">
  <img src="docs/screenshots/news.webp" width="100%" alt="Stores News hub with compact capsule header playing an embedded YouTube devlog inline inside a Steam announcement"><br>
  <sub><b>Built-in News hub with inline YouTube and MP4 playback, theater view, RSS Reader Mode, and Steam Releases</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/recomp.webp" width="100%" alt="PC Recompilations storefront powered by RecompLauncher inside the compact Stores capsule header, showing console filters and grouped native PC ports"><br>
  <sub><b>PC Recompilations storefront (Recomp) powered by RecompLauncher with direct SHA-256 GitHub installs and BYOD linking</b></sub>
</p>

### Direct downloads and live transfer tracking

`Downloads` handles store installs, game and component updates, Irori update checks, and standalone links in one screen. Multi-chunk store downloads use verified mid-file checkpoints so pause and resume pick up where they left off, and large single files use parallel-range transfers.

To grab a standalone archive or portable game, click `+ Add download`, paste any HTTP/HTTPS URL, `magnet:` URI, or local `.torrent` file, and pick whether to auto-extract and add it to your library. Opt-in BitTorrent runs through local `aria2c` and stops at 100% with zero seeding. While transfers run, the Downloads screen tracks live transfer speed on a bar chart alongside disk space remaining, plus compact progress indicators in the sidebar and topbar.

<p align="center">
  <img src="docs/screenshots/downloads-add.webp" width="68%" alt="Add download dialog with a direct HTTPS link pasted, disk free space bar, Auto-extract archives, Trash archive after, and Add to library toggles"><br>
  <sub><b>Paste a direct HTTP/HTTPS URL, magnet URI, or .torrent file with auto-extract and Library import ready in one step</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/downloads.webp" width="100%" alt="Active Downloads screen showing live transfer rate chart, storage free space bar, progress bar with ETA, and compact sidebar and topbar progress indicators"><br>
  <sub><b>Live Downloads view with real-time transfer rate chart, storage indicator, and compact header controls</b></sub>
</p>

### Windows installers and in-game tools

Adding a standalone Windows game does not require digging through prefix folders for the right executable. Run any `.exe` or `.msi` installer (including Inno Setup repacks) inside a prefix from `Add game`; once setup finishes, Irori scans the prefix, filters out uninstallers and crash handlers, picks the game binary (or opens an inline picker when more than one candidate exists), infers the title, and fetches cover and hero art from Steam, Web image search, local files, or SteamGridDB.

- Configure MangoHud on Linux globally or per game from capsule sub-tabs (`Metrics`, `Layout & shortcuts`, `Colors & hardware`). It includes a pinned live preview, six quick presets, `Late`/`Early` frame pacing, editable FPS color thresholds, OpenGL `--dlsym` by default, preset cycling hotkeys, a WCAG-checked color wheel, and a Steam paste guide (plus Metal HUD on macOS).
- Manage OptiScaler per game inside its own `OptiScaler` capsule sub-tab under game `Performance` (`Stable` and `Nightly` channels, `Mesa (Auto)` with `FakeNVAPI`, `OptiPatcher`, proxy DLL selector, and custom menu shortcut), alongside ReShade and RenoDX HDR from official releases with SHA-256 tracking for clean removal and Steam Proton support on Linux.
- Toggle gamescope, GameMode, DXVK and VKD3D-Proton versions, DLSS/FSR/XeSS upgrades, frame generation (`lsfg-vk` or MAKO), NVIDIA Smooth Motion, Vulkan Reflex, unified FPS caps, and per-game replay clips (`gpu-screen-recorder`) in one place.

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/screenshots/mangohud.webp" width="100%" alt="Built-in MangoHud editor with pinned live preview, quick presets, FPS limit, and Metrics, Layout and shortcuts, and Colors and hardware capsule sub-tabs"><br>
      <sub><b>MangoHud editor with live preview, capsule sub-tabs, and editable FPS thresholds</b></sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/screenshots/optiscaler.webp" width="100%" alt="Dedicated OptiScaler capsule sub-tab under Dead Island 2 Performance settings showing Stable channel, Mesa Auto FakeNVAPI, proxy file selector, OptiPatcher, and Open folder"><br>
      <sub><b>Per-game OptiScaler sub-tab with FakeNVAPI, OptiPatcher, and proxy DLL management</b></sub>
    </td>
  </tr>
</table>

### Library, stores, runtimes, and emulators

The desktop shell pairs an integrated topbar and sidebar (18 px default desktop scale) with compact capsule headers across Library, Stores, Downloads, Emulators, and Settings.

- Browse large libraries with capsule collection tabs (`All`, `Installed`, `Favorites`, `Recently added`), inline removable filter chips beside `Filters`, and a `Display` popover (`Continue`, `Favourites`, or `Off` at the top of the page, with `Continue playing` capped at 5 proportional cards on wide screens).
- Build hybrid collections that combine tag or genre rules (`By tag` matches) with manual picks and exclusions (14 colors plus a color wheel, 64 icons, and sidebar pinning), alongside ProtonDB and Steam Deck badges, `Surprise me` shuffle, and bidirectional playtime sync for Epic, GOG, and itch.io.
- Manage store accounts, external launchers, direct-only `Free to claim` games, multi-currency Deals (regional historical lows, ProtonDB ratings, hide-owned filter, and optional GG.deals integration), News, and Recomp from the unified `Stores` screen. Clicking `Open store`, `Claim`, or `Store page` opens directly in your default OS browser so you stay signed in.
- Maintain Wine and Proton builds in a two-view Wine Manager (`Builds` side by side and `Prefixes`) covering `GE-Proton`, `Proton-CachyOS`, `UMU-Proton`, `DW-Proton`, `Proton-EM`, `Proton-Sarek`, Game Porting Toolkit, Steam linking, `-latest` auto-updates, and one-click rollback.
- Install managed emulators including RetroArch (with a searchable core manager), DuckStation, PCSX2, PPSSPP, DOSBox Staging, Flycast, melonDS, mGBA, Azahar, Gopher64, DOOM (`IWAD` detection with UZDoom and GZDoom), and one-click user-scope Linux Flathub installs (Dolphin, ScummVM, GZDoom, MAME, M64Py, DeSmuME, Ryujinx), plus automatic detection for local eXo collections (`eXoDOS`, `eXoWin3x`, `eXoScummVM`, `eXoDemoscene`).
- Navigate desktop mode in 2D with a controller (column focus zones, 2D card grids, and `LB`/`RB` tab switching) and calibrate all 17 buttons per controller with a guided spotlight wizard.

<p align="center">
  <img src="docs/screenshots/deals.webp" width="100%" alt="Stores Deals page under the compact Stores capsule header showing direct-only Free to claim games, regional historical lows, hide-owned filter, GG.deals, and ProtonDB ratings"><br>
  <sub><b>Stores and Deals with direct Free to claim games, regional historical lows, GG.deals, and ProtonDB ratings</b></sub>
</p>

<details>
<summary>More screenshots: Big Picture OSK and Details, News theater view and Releases, collections, Stores, Wine Manager, Emulators, Settings, Ludusavi, game menu, and Stats</summary>

<br>

<p align="center">
  <img src="docs/screenshots/big-picture-osk.webp" width="100%" alt="Big Picture controller virtual keyboard (OSK) docked at the bottom filtering games live above it"><br>
  <sub><b>Big Picture controller virtual keyboard (OSK) filtering the library live</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/big-picture-details.webp" width="100%" alt="Big Picture Game Details for Dead Island 2 with compatibility badges, collection pills, three KPI cards, 16:9 media preview, and left action dock"><br>
  <sub><b>Big Picture Game Details with collection pills, KPI cards, and 16:9 media preview</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/news-video-theater.webp" width="100%" alt="Embedded YouTube video expanded into the centered News theater view over a dimmed blurred backdrop"><br>
  <sub><b>News theater view playing an embedded YouTube video over a dimmed blurred backdrop</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/news-releases.webp" width="100%" alt="Stores News Releases calendar showing major upcoming PC titles and Early Access 1.0 graduation badges"><br>
  <sub><b>Steam Releases calendar highlighting upcoming launches and Early Access 1.0 graduations</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/collection-creation.webp" width="70%" alt="New collection dialog for Action RPG matching 64 games automatically with By tag badges, 14 colors, and 64 icons"><br>
  <sub><b>Hybrid collection builder: tag rules pull matching games (By tag) alongside manual picks</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/stores-launchers.webp" width="100%" alt="Unified Stores page with compact capsule header, connected store summary, Sync all, Disconnect all, Open store buttons, and third-party launchers"><br>
  <sub><b>Unified Stores page with capsule tabs, Sync all, Disconnect controls, and third-party launchers</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/wine-manager.webp" width="90%" alt="Two-view Wine manager showing installed builds side by side with GE-Proton downloads, Steam linking, Folders and options shortcut, and one-click rollback"><br>
  <sub><b>Wine and Proton manager with side-by-side Builds, Steam linking, -latest auto-updates, and one-click rollback</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/emulators.webp" width="90%" alt="Emulators page with capsule tabs, RetroArch banner and Cores button, managed downloads, and Linux Flathub one-click installs"><br>
  <sub><b>Emulators page with capsule tabs, RetroArch core manager, managed downloads, and Linux Flathub installs</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/settings-general.webp" width="80%" alt="Reorganized Settings General page with five capsule sub-tabs, Open folder button on install folders, and Settings folder shortcut in the sidebar"><br>
  <sub><b>Reorganized Settings with capsule sub-tabs and one-click Open folder shortcuts</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/settings-controller.webp" width="80%" alt="Settings Controller page with Controller, Big Picture, and In-game overlay capsule sub-tabs, connected Xbox 360 Controller card, Remap with controller, and interactive button diagram"><br>
  <sub><b>Controller settings with capsule sub-tabs, interactive diagram, and 17-button calibration wizard</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/saves-ludusavi.webp" width="80%" alt="Settings Saves and backup page showing Game saves, Library backup, and Sync cards with the one-click Install Ludusavi button"><br>
  <sub><b>Saves and backup hub with one-click Ludusavi installation</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/game-more-actions.webp" width="75%" alt="Scrollable More actions dropdown on Dead Island 2 showing grouped Copies submenu, save backups, Protontricks, and Store page"><br>
  <sub><b>Scrollable More actions menu with grouped Wine, Shortcuts, and Copies submenus</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/stats.webp" width="100%" alt="Personal Stats page showing all-time playtime, monthly bar chart, achievements, and top games"><br>
  <sub><b>Personal Stats with playtime breakdown, goals, achievements, monthly chart, and top games</b></sub>
</p>

</details>

For the full feature reference across all screens and platforms, see [docs/FEATURES.md](docs/FEATURES.md).

## Feature Maturity

| Area | Status | Notes |
| --- | --- | --- |
| Epic Games, GOG, Steam, Sideload | Stable | Built-in Rust Epic and GOG protocols; local and optional Steam sync; automatic `.exe` and `.msi` installer executable detection |
| Heroic / Lutris / Bottles / Faugus / Playnite import, Wine / Proton / umu, MangoHud / Metal HUD | Stable | One-click migration, two-view runtime manager with Steam linking and rollback, prefix setup, cloud saves and one-click Ludusavi install, and live HUD editor |
| Amazon Games, itch.io, ZOOM Platform, Emulators, Local eXo collections | Beta | Functional store installs and updates, itch.io playtime sync, managed + Linux Flathub emulators, DOOM (`IWAD` + UZDoom/GZDoom), and `eXoDOS`/`eXoWin3x`/`eXoScummVM` support |
| PC Recompilations (`Recomp`), News & RSS Reader, Direct link / BitTorrent downloads | Beta | RecompLauncher catalog with web-route GitHub installs and BYOD linking; Steam patch notes, inline media and theater video Reader Mode, and Steam Releases with `1.0` graduations; opt-in `aria2c` BitTorrent with zero seeding |
| Xbox / PC Game Pass on Linux (`msixvc`/`msstore` + Nexus Runtime), Lutris scripts, OptiScaler, RenoDX | Experimental | Opt-in integrations; dedicated per-game OptiScaler sub-tab with Steam Proton support and SHA-256 clean removal, while title and hardware coverage continues to grow |
| Non-English translations (18 languages besides English) | Complete | Full UI coverage across all 18 non-English locales; English is maintained directly and community reviews are welcome |

## Performance

Measured on Linux (`Irori 1.1.0`, CachyOS, KDE Wayland, AMD Radeon RX 9070 XT, Mesa `26.3.1`, `108.1 MB` binary, `--settle 45 --idle 30`, host overlays disabled):

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) |
| --- | --- | --- | --- |
| 0 games (synthetic empty) | 122.4 MiB | 1 | 0.02 % |
| 300 games (rich synthetic + art) | 146.8 MiB | 1 | 0.00 % |
| 1,000 games (rich synthetic + art) | 147.7 MiB | 1 | 0.02 % |
| 1,440 games (real multi-store library) | 385.1 MiB | 1 | 0.03 % |

In the historical `0.2.0` empty-profile comparison (`--settle 45`, `--idle 30`), Irori used 87.5 MiB across 1 process while Heroic 2.22.4 used 478.2 MiB across 7 processes. See [docs/BENCHMARKS.md](docs/BENCHMARKS.md) for methodology, screenshots, hardware details, and limits.

## Building

Requires Rust 1.95+. Linux needs GPUI system libraries (Vulkan, Wayland, X11/xcb, xkbcommon, fontconfig, freetype); the optional `irori-sign-in` helper also uses GTK 3 and WebKitGTK 4.1 (`cargo build -p irori-sign-in`).

```bash
cargo run --release -p irori
# Optional per-user Linux desktop install:
packaging/install.sh
```

See [docs/PLATFORMS.md](docs/PLATFORMS.md) for macOS and Windows build details and data paths, [docs/RELEASING.md](docs/RELEASING.md) for release packaging, and [docs/RELEASE_QA.md](docs/RELEASE_QA.md) for the release verification checklist.

## Layout

| Path | Purpose |
| --- | --- |
| `crates/core`, `crates/secrets`, `crates/services` | Domain model, `Paths`, encrypted logins, library facade |
| `crates/runtime`, `crates/engines`, `crates/mods`, `crates/reshade` | Wine/Proton/umu, emulators, mod installers, ReShade/RenoDX/OptiScaler |
| `crates/depot`, `crates/epic`, `crates/gog`, `crates/amazon`, `crates/ms*`, `crates/recomp` | Checkpointed downloads, native store protocol crates, and Recomp catalog client |
| `crates/store-*`, `crates/extras`, `crates/scripts` | Store integrations, importers, trackers, Lutris scripts |
| `crates/ui`, `crates/feature-*`, `crates/irori`, `crates/sign-in` | GPUI interface, screens, shell binary, sign-in helper |

See [AGENTS.md](AGENTS.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for crate rules.

## Notes

- Store sign-ins use the optional `irori-sign-in` helper window (WebKitGTK on Linux, WKWebView on macOS, WebView2 on Windows) and fall back to your system browser when omitted.
- Opt-in integrations (IGDB, VNDB, SteamGridDB, GG.deals, Discord Rich Presence, Sunshine/Apollo sync, and LaunchBox artwork) stay disabled or idle until you turn them on or look up a game.
- `IRORI_HOME` relocates all config, data, and cache directories under one root (on Windows, a `portable` file next to `irori.exe` does the same).
- Compare trade-offs with Heroic, Lutris, and Playnite on [irori.app/compare](https://irori.app/compare/): mature launchers still hold advantages in battle-tested Flathub distribution (Heroic), legacy community install scripts (Lutris), or Windows plugin ecosystems (Playnite).
- For hardware requirements, translation guidelines, and platform-specific data paths, check [docs/PLATFORMS.md](docs/PLATFORMS.md) and [CONTRIBUTING.md](CONTRIBUTING.md).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for bundled assets, vendored crates, upstream store protocol attributions, and behavioral references.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and our [code of conduct](CODE_OF_CONDUCT.md) before opening a pull request. Questions, setup help and testing happen on the [Irori Discord](https://discord.gg/SxqY7ExZxY).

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
  <img alt="Irori library showing installed games across multiple stores, compact capsule collection tabs, pinned sidebar collections, and the connected topbar brand rail" src="docs/screenshots/library-collections.webp" width="100%">
</p>

Stop juggling six launchers just to find what you already own. Irori is a native Rust game launcher rendered directly on your GPU with GPUI for Linux, macOS, and Windows. It pulls your Steam, Epic Games, GOG, Amazon Games, itch.io, ZOOM Platform, PC recompilations, emulated consoles, local eXo archives, and sideloaded Windows games into one fast library with zero embedded browser bloat.

You get click-and-play defaults on day one. When you want deeper tuning, Irori puts Wine and Proton builds, a built-in PC Mod Store, Split Studio MangoHud, OptiScaler upscaling and frame generation, controller remapping, save backups, and a 10-foot Big Picture mode right inside the same window.

Irori collects zero telemetry, analytics, or remote crash reports. Read [SECURITY.md](SECURITY.md) for the exact network endpoints, `AES-256-GCM` encrypted credential storage (including SteamGridDB API keys), and vulnerability reporting. Read [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for protocol ports, vendored crates, catalog credits, and behavioral references.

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

Unsigned builds or builds downloaded before SignPath Authenticode signing is configured may trigger a SmartScreen warning on first launch: choose **More info**, then **Run anyway**. See [SECURITY.md](SECURITY.md#verifying-release-artifacts) for checksum and SLSA provenance verification.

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

### Every store, account, and collection in one library

Switch from Heroic, Lutris, Bottles, Faugus Launcher, or Playnite (on Windows) in one click. Irori imports your accounts, installed games, settings, favorites, categories, and playtime, then organizes every store inside a master-detail Stores Hub.

- Connect multiple accounts per store, star your default account in one click, and filter the Library by account whenever two or more accounts are signed in.
- Configure Epic EOS Overlay and EGL sync inside `Stores > Epic Games`, GOG Galaxy presence inside `Stores > GOG.com`, and Steam auto-switch setup directly from the Stores Hub, with itch.io enabled out of the box.
- Organize huge libraries with drag-to-reorder capsule tabs (`All`, `Installed`, `Favorites`, `Recently added`), hybrid collections combining automatic `By tag` rules with manual picks (14 colors plus a hex color wheel and 64 icons), collapsible `Filters`, and a `Display` popover (`Continue`, `Favourites`, or `Off`) across Grid, sortable List, and Focus views (`Alt+1` to `Alt+3`).
- Jump straight to any game, setting, or shell action with Global Search (`Ctrl+K`) and Quick Launcher (`Ctrl+Alt+K`), or roll a random pick with `Surprise me`.
- Open on day one in your OS language across 19 supported languages with an opt-in 4-step onboarding flow and automatic detection of local Proton, Wine, umu, emulators, ROM folders, and secondary drives.

<p align="center">
  <img src="docs/screenshots/flow-stores-hub.gif" width="100%" alt="Stores Hub master-detail view showing store switching, multi-account default star selection, Epic EOS and GOG Galaxy settings, and external launcher importers"><br>
  <sub><b>Master-detail Stores Hub with multi-account switching, per-store Epic and GOG controls, and one-click launcher imports</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/flow-library-display.gif" width="100%" alt="Library toolbar cycling Display popover options, collapsible Filters, and Grid, List, and Focus views"><br>
  <sub><b>Library Display popover, collapsible filters, hybrid collections, and instant view switching</b></sub>
</p>

### Direct links, torrents, and resumable store downloads

Every download lives in one unified queue: store installs, game patches, Wine and emulator component updates, Irori app updates, and standalone files you grab from the web.

- Click `+ Add download` directly from the Downloads screen to paste an HTTP/HTTPS link, a `magnet:` URI, or a local `.torrent` file, then choose whether to auto-extract archives and register the game in your Library automatically.
- Resume multi-chunk store downloads across pauses or crashes using verified mid-file checkpoints, accelerate large single files with parallel-range transfers, and adjust live bandwidth limits on the fly.
- Run opt-in BitTorrent transfers through local `aria2c` with file selection preview and automatic stop at 100% with zero seeding.
- Watch real-time transfer rates alongside remaining disk space on the Downloads screen, with compact live progress pills in the sidebar and topbar.

<p align="center">
  <img src="docs/screenshots/flow-downloads-link.gif" width="100%" alt="Opening Add download from the idle Downloads screen, pasting a direct link, configuring auto-extract and Library import, and starting a live transfer"><br>
  <sub><b>Direct HTTP/HTTPS and opt-in BitTorrent downloads with auto-extract and automatic Library registration</b></sub>
</p>

### Game pages built for playing, plus zero-guesswork Windows setup

Open any game to get what matters before you hit Play: playtime, achievements, a segmented HowLongToBeat bar, your star rating, ProtonDB and Steam Deck badges, an inline Cinema trailer and screenshot rail, and capsule info tabs (`About`, `Achievements`, `Compatibility`, `Requirements`, `News`, `Mods`).

- Use `Prepare for first launch` before you play (or right after install) to prefetch store and runtime dependencies while online, set up the Wine or Proton prefix, and detect bundled Windows redistributables (VC++, DirectX, UE4 prerequisites, OpenAL, PhysX) via PE imports or `installscript.vdf` hints. If you press Play while preparation runs, Irori hands off and launches automatically when ready.
- Drop any standalone Windows `.exe` or `.msi` installer (including Inno Setup repacks) into `Add game` or run an offline store installer directly from a store game's install dialog. Once setup finishes, Irori scans the prefix, skips uninstallers and crash handlers, picks the game binary (or gives you a quick picker), infers the title, and fetches cover and hero art from Steam, Web search, local files, or SteamGridDB.
- Switch accounts right beside `Play` on shared multi-account games, manage multi-store copies from the grouped `More actions` menu, and install Ludusavi in one click from `Settings > Saves & backup` for verified local save backups.
- Read failed launches in plain English with Easy/Raw game logs, one-click missing dependency installs, and sanitized logs grouped inside `Settings > Logs`.

<p align="center">
  <img src="docs/screenshots/game-page.webp" width="100%" alt="Desktop Game Page showing hero art, compatibility badges, segmented HowLongToBeat bar, trailers and screenshots, capsule info tabs, and inspector cards"><br>
  <sub><b>Desktop Game Page with HowLongToBeat bar, Cinema media rail, Prepare for first launch, and grouped More actions</b></sub>
</p>

### Built-in PC Mod Store, Split Studio MangoHud, OptiScaler, and Wine Manager

Tune your games and install mods without bouncing between five external utilities or hand-editing `.ini` files.

- Browse and install PC mods from `Stores > Mods` across Thunderstore, GameBanana (no API key needed), and Nexus Mods (with your personal API key, in-app companion window, and `nxm://` handoff). Filter by your collections or installed games, switch mod profiles (`Default`, custom, `Play Vanilla`), resolve per-file conflicts without deleting archives, run FOMOD installers, edit `.ini`/`.cfg`/`.json`/`.toml` settings visually with `.irori-default` backups, and sync Steam `user.reg` proxy DLLs automatically.
- Shape your Linux performance HUD in Split Studio MangoHud (`Settings > In-game stats` or per game) with a pinned live preview beside `Metrics`, `Layout & shortcuts`, and `Colors & hardware` sub-tabs. Pick from six quick presets, install MangoHud in one click, set `Late` or `Early` frame pacing and Vulkan/OpenGL VSync overrides, tune FPS color thresholds on a WCAG-checked hex color wheel, cycle presets in game, and copy ready-to-paste Steam launch options (plus Metal HUD on macOS).
- Configure OptiScaler per game in a bento card layout (`Main`, `Upscaler`, `Frame generation`) under game `Performance`. Pick `Stable` or `Nightly` channels, swap DX12 and DX11/Vulkan upscalers across DLSS, FSR 2.1/2.2/3.1, and XeSS, toggle DXGI spoofing, FSR 4 upgrades on RDNA 4, `Mesa (Auto)` with `FakeNVAPI`, `OptiPatcher`, and frame generation (`DLSS-G`, `FSR FG`, `XeFG`, `OptiFG`, `Nukem's`, NVIDIA Streamline spoofing), alongside ReShade and RenoDX HDR with SHA-256 tracking for clean removal.
- Manage Wine and Proton runtimes in a split-pane Wine Manager (`Builds` and `Prefixes`) covering `GE-Proton`, `Proton-CachyOS`, `Proton-Wineland`, `UMU-Proton`, `DW-Proton`, `Proton-EM`, `Proton-Sarek`, and macOS Game Porting Toolkit, with Steam linking, `-latest` auto-updates, and one-click rollback.

<p align="center">
  <img src="docs/screenshots/flow-mods-store.gif" width="100%" alt="Built-in PC Mod Store filtering games by collection, browsing Thunderstore, GameBanana, and Nexus mods, and opening a mod detail sheet"><br>
  <sub><b>Built-in PC Mod Store aggregating Thunderstore, GameBanana, and Nexus Mods with profiles and visual config editing</b></sub>
</p>

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/screenshots/mangohud.webp" width="100%" alt="Split Studio MangoHud editor with pinned live preview, six quick presets, FPS limit, frame pacing, and capsule sub-tabs"><br>
      <sub><b>Split Studio MangoHud editor with live preview, frame pacing, and clickable Steam launch options</b></sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/screenshots/optiscaler.webp" width="100%" alt="Per-game OptiScaler bento layout showing Main, Upscaler, and Frame generation cards with FakeNVAPI, OptiPatcher, and proxy DLL selection"><br>
      <sub><b>OptiScaler bento UI with upscaler swapping, FSR 4 upgrade, frame generation, and SHA-256 removal</b></sub>
    </td>
  </tr>
</table>

### 31 emulated platforms, 1,700+ PC recompilations, deals, and news

Your retro collection, native fan ports, deal hunting, and game patch notes sit right next to your modern PC catalog.

- Set up 31 consoles and retro computers from a visual `Emulators` grid with vector platform logos and a focused launcher-picker modal per system. Download managed builds (RetroArch with a searchable core manager, DuckStation, PCSX2, PPSSPP, DOSBox Staging, Flycast, melonDS, mGBA, Azahar, Gopher64, Vita3K, and DOOM `IWAD` detection for UZDoom/GZDoom), install Linux Flathub emulators in one click, verify BIOS files before launch, scan watched ROM folders (including EmuDeck and RetroDECK), track RetroAchievements, and auto-detect local eXo collections (`eXoDOS`, `eXoWin3x`, `eXoScummVM`, `eXoDemoscene`).
- Browse over 1,700 grouped native PC ports, decompilations, and static recompilations in `Stores > Recomp` (powered by the open [RecompLauncher](https://recomplauncher.com) catalog). Irori downloads SHA-256 verified GitHub releases using web release routes first to avoid API rate limits, binds Proton or Wine for Windows-only ports, links your Bring-Your-Own-Data ROMs or ISOs without modifying originals, and preserves saves, mods, and texture packs on uninstall.
- Spot direct `Free to claim` games and regional historical lows in `Stores > Deals` across Steam, GOG, Epic, GMG, Fanatical, and nine partner stores, complete with ProtonDB ratings, a persistent hide-owned toggle, store visibility controls, and optional GG.deals integration.
- Follow official Steam patch notes for your games (`My games`), read PC gaming RSS/Atom feeds in a pure-Rust Reader Mode (`Gaming news`), and track upcoming launches plus Early Access `1.0` graduations (`Releases`) inside `Stores > News` with inline YouTube/MP4 theater playback and no Steam login required.

<p align="center">
  <img src="docs/screenshots/emulators.webp" width="100%" alt="Visual Emulators grid displaying 31 consoles and retro computers with vector platform logos, ready filters, and BIOS and ROM management"><br>
  <sub><b>31 emulated platforms with managed downloads, Linux Flathub installs, BIOS verification, ROM scanning, and eXo collections</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/recomp.webp" width="100%" alt="PC Recompilations storefront powered by RecompLauncher showing console origin filters and grouped native PC ports"><br>
  <sub><b>1,700+ native PC ports and recompilations with SHA-256 GitHub installs and non-destructive BYOD linking</b></sub>
</p>

### Couch-ready Big Picture and unified Controller Hub

Pick up a controller on your desktop, living-room TV, Steam Deck, or Bazzite handheld and run everything without touching a mouse.

- Launch Big Picture with `Ctrl+Shift+B`, by holding Guide, or automatically inside Steam Gaming Mode. Obsidian glass chrome frames a translucent `LB / Home / Library / RB` top bar with a tabular clock, a horizontal custom collection rail, a docked virtual keyboard (OSK) triggered with `Y` for live search, tabbed 10-foot Game Details (`Overview & Media`, `Achievements`, `Compatibility`, `Details`), quick inline mod toggles, `Prepare for first launch`, eight themes, and TV scaling up to 200%.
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

<details>
<summary><b>More screenshots: Deals, News, Wine Manager, Settings, Stats, Add Download, Mod Store, and Big Picture Details</b></summary>

<br>

<p align="center">
  <img src="docs/screenshots/deals.webp" width="100%" alt="Stores Deals page showing direct Free to claim games, regional historical lows, hide-owned toggle, GG.deals, and ProtonDB ratings"><br>
  <sub><b>Deals tab with direct Free to claim games, regional historical lows, store visibility menu, and ProtonDB ratings</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/news.webp" width="100%" alt="Stores News hub displaying Steam game patch notes and pure-Rust RSS Reader Mode with inline media playback"><br>
  <sub><b>News hub with Steam patch notes, RSS Reader Mode, inline video playback, and Releases calendar</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/wine-manager.webp" width="100%" alt="Split-pane Wine Manager showing installed Wine and Proton builds alongside downloadable releases, Steam linking, and one-click rollback"><br>
  <sub><b>Wine Manager with split-pane Builds and Prefixes views, Steam linking, -latest auto-updates, and rollback</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/settings-general.webp" width="100%" alt="Settings General page organized into capsule sub-tabs with one-click Open folder shortcuts"><br>
  <sub><b>Reorganized Settings with capsule sub-tabs, live theme preview, storage cleanup, and 19 languages</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/stats.webp" width="100%" alt="Personal Stats dashboard showing all-time playtime, monthly session bar chart, achievements, and top games"><br>
  <sub><b>Personal Stats with playtime breakdown, goals, achievements, monthly chart, and play journals</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/downloads-add.webp" width="100%" alt="Add download dialog with a direct HTTPS link pasted, free space bar, Auto-extract archives, and Add to library toggles"><br>
  <sub><b>Add download dialog for HTTP/HTTPS URLs, magnet URIs, and opt-in .torrent files</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/mods-store.webp" width="100%" alt="PC Mod Store artwork grid showing Thunderstore, GameBanana, and Nexus Mods cards with game switcher and collections dropdown"><br>
  <sub><b>PC Mod Store catalog with Collections filtering, Installed view, and visual Config Editor</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/big-picture-details.webp" width="100%" alt="Big Picture Game Details screen with compatibility badges, collection pills, KPI tiles, 16:9 media preview, and left action dock"><br>
  <sub><b>Big Picture Game Details with collection pills, KPI cards, inline Mods toggle, and 16:9 media preview</b></sub>
</p>

</details>

For the full feature reference across all screens and platforms, visit [irori.app/features](https://irori.app/features/).

## Feature Maturity

| Area | Status | Notes |
| --- | --- | --- |
| Epic Games, GOG, Steam, Sideload | Stable | Native Rust Epic and GOG protocols; local and optional Steam sync with multi-account switching; automatic `.exe` and `.msi` installer executable detection |
| Heroic / Lutris / Bottles / Faugus / Playnite import, Wine / Proton / umu, Split Studio MangoHud / Metal HUD, Unified Controller Hub | Stable | One-click migration, split-pane runtime manager with Steam linking and rollback, `Prepare for first launch`, Ludusavi save backups, live HUD studio, and controller overview/tester/remapper |
| Amazon Games, itch.io, ZOOM Platform, Emulators, Local eXo collections, PC Mod Store | Beta | Functional store installs and updates, itch.io enabled by default with playtime sync, 31 emulated platforms with BIOS/ROM management, local eXo support, and Thunderstore/GameBanana/Nexus mod management |
| PC Recompilations (`Recomp`), News & RSS Reader, Direct link / BitTorrent downloads | Beta | RecompLauncher catalog with SHA-256 web-route GitHub installs and BYOD linking; Steam patch notes, Reader Mode, and Steam Releases; opt-in `aria2c` BitTorrent with zero seeding |
| Xbox / PC Game Pass on Linux (`msixvc`/`msstore` + Nexus Runtime), Lutris scripts, OptiScaler, RenoDX | Experimental | Opt-in integrations; per-game OptiScaler bento UI with upscaler swapping, frame generation, Steam Proton support, and SHA-256 clean removal |
| Non-English translations (18 languages besides English) | Active | Shipped across all 19 locales with automatic OS language detection and English fallback for untranslated keys |

## Performance

Irori runs as a single native Rust process with virtualized library grids, event-driven OS wakeups (`pidfd_open` and `poll` on Linux), and bounded disk caches. Shipped release builds use `mimalloc` as the default global allocator and thin LTO (`codegen-units = 16`), and on Linux Irori releases its Vulkan GPU context when all windows close to tray.

Measured on Linux (`Irori 1.1.0`, CachyOS, KDE Wayland, AMD Radeon RX 9070 XT, Mesa `26.3.1`, `108.1 MB` binary, `--settle 45 --idle 30`, host overlays disabled):

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) |
| --- | --- | --- | --- |
| 0 games (synthetic empty) | 122.4 MiB | 1 | 0.02 % |
| 300 games (rich synthetic + art) | 146.8 MiB | 1 | 0.00 % |
| 1,000 games (rich synthetic + art) | 147.7 MiB | 1 | 0.02 % |
| 1,440 games (real multi-store library) | 385.1 MiB | 1 | 0.03 % |

In the historical `0.2.0` empty-profile comparison (`--settle 45`, `--idle 30`), Irori used 87.5 MiB across 1 process while Heroic 2.22.4 used 478.2 MiB across 7 processes. See [docs/BENCHMARKS.md](docs/BENCHMARKS.md) for methodology, screenshots, hardware details, and limits, and [AGENTS.md](AGENTS.md) for runtime footprint rules and profiling commands.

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
- Opt-in integrations (IGDB, VNDB, SteamGridDB, GG.deals, Discord Rich Presence, Sunshine/Apollo sync, and LaunchBox artwork) stay disabled or idle until you turn them on or look up a game.
- `IRORI_HOME` relocates all config, data, and cache directories under one root (on Windows, a `portable` file next to `irori.exe` does the same).
- Compare trade-offs with Heroic, Lutris, and Playnite on [irori.app/compare](https://irori.app/compare/): mature launchers still hold advantages in battle-tested Flathub distribution (Heroic), legacy community install scripts (Lutris), or Windows plugin ecosystems (Playnite).
- For contribution scope, localization parity across all 19 languages, and engineering guardrails, check [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for bundled assets, vendored crates, upstream store protocol attributions, and behavioral references.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and our [code of conduct](CODE_OF_CONDUCT.md) before opening a pull request. Questions, setup help, and testing happen on the [Irori Discord](https://discord.gg/SxqY7ExZxY).

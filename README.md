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
  <img alt="Irori quick intro tour: multi-store library grid, custom collections, Display popover, Focus mode, built-in PC Mod Store, News and Releases calendar, Deals, and Stores Hub" src="docs/screenshots/flow-hero-overview.gif" width="100%">
</p>

Stop juggling six launchers just to find what you already own. Irori is a native Rust game launcher rendered directly on your GPU with GPUI for Linux, macOS, and Windows. It unifies 14 stores and sources (Steam, Epic Games, GOG, Amazon Games, itch.io, ZOOM Platform, PlayStation Network read-only, self-hosted RomM, Battle.net, EA app, Ubisoft Connect, Rockstar, Microsoft Store / PC Game Pass, and PC recompilations) with 67 emulated platforms (34 curated emulators), a built-in PC Mod Store, Deals, News, and a controller-first Big Picture console shell in one lightweight window with zero Electron bloat.

- Built native in Rust and GPUI: `112.4 MiB` empty, `145.5 MiB` on a real 1,431-game library, `0.00%` idle CPU, and `0 MiB` VRAM when hidden to tray.
- Zero-risk migration: import Heroic (with 15-minute store auto-sync), Lutris, Bottles, Faugus Launcher, or Playnite in one click without modifying your existing setup.
- Click-and-play by default, power tools one click away: Wine/Proton/macOS runtimes, MangoHud Studio, OptiScaler, Frame Generation, ReShade, RenoDX HDR, Hex Patcher, and unified Diagnostics.
- Private and open source (GPL-3.0): zero telemetry, analytics, or remote crash reports, with `AES-256-GCM` encrypted credentials (see [SECURITY.md](SECURITY.md) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)).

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

Irori has been accepted into SignPath Foundation for Windows Authenticode code signing (until production signing is enabled, Windows builds may show a SmartScreen prompt on first launch: choose **More info**, then **Run anyway**). See [SECURITY.md](SECURITY.md#verifying-release-artifacts) for checksum and SLSA provenance verification.

</details>

<details>
<summary><b>Linux repositories (apt, dnf, zypper, pacman)</b></summary>

<br>

Signed repositories hosted at `packages.irori.app` for mutable distributions (on immutable desktops such as SteamOS or Bazzite, use `--user`, the Flatpak bundle, or the AppImage above).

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

With [Scoop](https://scoop.sh):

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

### 14 stores and sources, global priority, and one-click migration

- Native Rust protocols download, update, and repair Epic Games, GOG, Amazon Games, ZOOM Platform, and itch.io directly without running separate store clients, alongside Steam (with automatic multi-account switching and opt-in Aurelia with in-app QR sign-in, Workshop, and launch target/wrapper passthrough), Battle.net, EA app, Ubisoft Connect, Rockstar, Linux Xbox / PC Game Pass, opt-in read-only PlayStation Network (PS4/PS5 library and trophies), and opt-in self-hosted **RomM** (manual sync with zero startup network requests).
- Connect multiple accounts per store with 1-click default stars, drag stores into a global priority order so grouped copies always open your preferred store first, and import Heroic (with 15-minute store auto-sync), Lutris, Bottles, Faugus Launcher, or Playnite in one click.
- Switch between Grid, List, and Focus mode (`Alt+1` to `Alt+3`) with card playtime badges, color-coded Metacritic/OpenCritic/IGDB score badges, smart collection rules with eXo filters and search exclusion operators (`-tag:`, `exo:`, `-exo:`, `collection:`, `-collection:`), unified `Play ▾` / `Install… ▾` split menus on Game Pages, `Recent activity`, `Viewer mode`, `Ctrl+H` hidden toggle, `Surprise me`, `Deals` (14 stores + Free to claim), and `News` (patch notes + RSS Reader).

<p align="center">
  <img src="docs/screenshots/flow-stores-hub.gif" width="100%" alt="Stores Hub showing store sources, PlayStation Network, global store priority drag list, multi-account controls, Steam Aurelia Workshop, and launcher importers"><br>
  <sub><b>Stores Hub with 14 sources (including PlayStation Network and RomM), global store priority, multi-account controls, and 1-click importers</b></sub>
</p>

### Direct links, torrents, and resumable downloads

- Paste any HTTP/HTTPS link, `magnet:` URI, or `.torrent` file into `+ Add download` with optional auto-extract and automatic Library registration.
- Resume multi-chunk Epic, GOG, Amazon, ZOOM, and itch.io installs across pauses or crashes, and run opt-in BitTorrent transfers through local `aria2c` with zero seeding.

<p align="center">
  <img src="docs/screenshots/flow-downloads-link.gif" width="100%" alt="Opening Add download, pasting an open-source Xonotic magnet link, and starting a live BitTorrent transfer via aria2c"><br>
  <sub><b>Direct HTTP/HTTPS links and opt-in BitTorrent magnets with auto-extract and zero seeding</b></sub>
</p>

### Revamped Settings, built-in tuning, unified Diagnostics, and cross-OS runtimes

- Configure Irori across 12 unified Global Settings sections with **Highlight changed** amber indicators and 1-click resets, and tune every game with live-preview **FPS overlay** (including **MangoHud config** global mode that respects your own `MangoHud.conf`), **OptiScaler**, unified **Frame Generation** (`LSFG-VK`, `MAKO`, `afmf-linux`, Smooth Motion), **vkBasalt** (`XDG_DATA_DIRS` implicit layers), **Mesa AMD Anti-Lag**, per-game **Threaded OpenGL**, surgical **ReShade** + 1-click **RenoDX HDR**, unified **Steam Launch Options** composition, and a built-in **Hex Editor** with automatic backups.
- When a game fails to launch, unified **Diagnostics** replaces raw log hunting with a clear status verdict, a single recommended fix button, one-click **Undo**, and a streamlined `All | Problems` Logs hub that filters Wine noise and redacts home paths automatically.
- Run Windows games across platforms without guesswork: nine Linux Wine/Proton/umu families with reusable Winetricks profiles, `umu` identity on prefix creation, **Create prefix** pre-install tools, unified weighted executable detection, and `Prepare for first launch`, macOS **Sikarugir WS12**, **DXMT** (DirectX 10/11-to-Metal + MetalFX), Game Porting Toolkit, CrossOver, and Windows Steam bottles, plus Linux `bubblewrap` and opt-in **Windows Sandbox** isolation (and per-user no-admin installs on Windows).

<p align="center">
  <img src="docs/screenshots/flow-game-settings.gif" width="100%" alt="Revamped Global Settings with Highlight changed indicators and per-game Settings with MangoHud, OptiScaler, Frame Generation, ReShade, RenoDX HDR, and Steam Launch Options"><br>
  <sub><b>Revamped Global Settings (Highlight changed, MangoHud config mode) and per-game tuning (OptiScaler, Frame Gen, ReShade/RenoDX, Hex Editor)</b></sub>
</p>

### Built-in PC Mod Store and 67 emulated platforms

- Install and manage PC mods across Thunderstore, GameBanana, Nexus Mods (including an in-app companion window with gamepad virtual pointer), and opt-in Steam Workshop (via Aurelia) with profiles, `Play Vanilla`, FOMOD installers, and a visual Config Editor.
- Scan and launch **67 emulated platforms** across **34 curated emulators** (adding Xbox 360 via Xenia Canary/Edge, Sega Saturn via Ymir, Atari Jaguar via BigPEmu, ares, RMG, SameBoy, openMSX, Switch 1/2 via Lichii, Amiga, C64, Atari ST, ZX Spectrum, Amstrad CPC, X68000, NAOMI/Atomiswave, ES-DE folder names, MAME arcade naming, pure-Rust CHD v5 + RetroAchievements hashing, RVZ/WIA, keyless Libretro Thumbnails + LaunchBox + web metadata fallback, self-hosted RomM sync, and complete local eXo preservation packs) alongside 1,700+ native PC recompilations.

<p align="center">
  <img src="docs/screenshots/flow-mods-store.gif" width="100%" alt="Built-in PC Mod Store filtering games by collection, browsing Thunderstore, GameBanana, and Nexus mods, and opening a mod detail sheet"><br>
  <sub><b>Built-in PC Mod Store with profiles, FOMOD installers, and visual config editing</b></sub>
</p>

### Couch-ready Big Picture console shell, Wayland session, and Controller Hub

- Launch the revamped **Big Picture** console shell with `Ctrl+Shift+B`, automatically in Steam Deck Game Mode, or straight from your Linux display manager via the optional standalone **`irori-session`** Wayland package (KWin Wayland without `plasmashell`, Sway, or Gamescope). Includes an animated bonfire-and-sword startup splash, 12-cue tactile soundscape, Cinema default layout, 4-tab Quick Access (`Menu`, `Performance`, `Audio` with MPRIS media controls, `Controllers`), `Select + Start` in-game switching (leaving `Guide` free for Steam), 10-foot **Performance Studio** with 1-click Steam Launch Options sync, **Media & Activity** hub, controller-driven **Mod Hub**, floating OSK, and an upgraded Game Page with Achievements, 3-milestone HLTB progress bar, and Ludusavi backup.
- Configure controls across streamlined `Overview | Remaps | Test | Shortcuts` tabs in `Settings > Controller`, export Linux `evdev` keymaps into `EVIOCGRAB`, and test live stick drift, circularity, polling rate, Guide button, and vibration at 60 Hz.

<p align="center">
  <img src="docs/screenshots/flow-big-picture.gif" width="100%" alt="Big Picture console shell showing bonfire startup splash, Cinema layout, Game Page with Achievements, and 4-tab Quick Access"><br>
  <sub><b>Big Picture console shell with bonfire splash, Cinema layout, Game Page Achievements, and 4-tab Quick Access</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/flow-big-picture-perf.gif" width="100%" alt="Big Picture 10-foot Performance Studio configuring live MangoHud presets, MAKO Frame Generation, Gamescope and OptiScaler upscalers, and cover Scope Picker for Steam Launch Options sync"><br>
  <sub><b>10-foot Performance Studio: live MangoHud, MAKO / LSFG-VK / AFMF Frame Gen, Gamescope & OptiScaler, and Steam Launch Options sync</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/flow-big-picture-mods.gif" width="100%" alt="Big Picture Mod Hub browsing and installing PC mods directly with a controller"><br>
  <sub><b>Controller-driven Big Picture Mod Hub for Thunderstore, GameBanana, Steam Workshop, and Nexus Mods</b></sub>
</p>

### Cloud saves, backups, Activity, achievements, Discord, and streaming

- Sync Epic Games and GOG cloud saves (with clear conflict prompts before overwriting), install **Ludusavi** in one click for local save backups, and sync installed games automatically to **Sunshine** or **Apollo** for Moonlight streaming.
- Track playtime, interactive heatmap drill-down, backlog pace, play journals, and Year in Review in **Activity**, show active game names and store links in **Discord Rich Presence**, view unified achievements across Steam, GOG, PlayStation Network, and RetroAchievements (with live achievement toasts), and script headless read-only CLI commands (`irori list`, `irori displays`) without OS keyring prompts.

For the full feature breakdown across every screen and OS, visit [irori.app/features](https://irori.app/features/).

## Performance

Irori runs as one native Rust GPU process (`86.7 MiB` stripped Linux release binary) with virtualized grids, demand-driven rendering, and zero idle polling. Closing to tray releases Linux Vulkan and Windows D3D11 GPU contexts (`0 MiB` VRAM, `0.00%` CPU).

Measured on Linux (`Irori 1.6.5`, CachyOS KDE Wayland, RX 9070 XT `radv`, `docs/benchmarks/compare.py`, 3 rounds, `--settle 45 --idle 30`):

| Scenario | Memory PSS (median) | Processes | Idle CPU (median) |
| --- | --- | --- | --- |
| 0 games (synthetic empty) | 112.4 MiB | 1 | 0.00 % |
| 300 games (rich synthetic + art) | 127.6 MiB | 1 | 0.03 % |
| 1,000 games (rich synthetic + art) | 130.9 MiB | 1 | 0.07 % |
| 1,431 games (real multi-store library) | 145.5 MiB | 1 | 0.23 % (`0.00 %` settled) |

See [docs/BENCHMARKS.md](docs/BENCHMARKS.md) for methodology, five-state VRAM and tray figures, historical baselines, and hardware details.

## Coming from another launcher?

| Launcher | Honest comparison | Migration in Irori |
| --- | --- | --- |
| Heroic Games Launcher | [Irori vs Heroic](https://irori.app/compare/heroic/) | 1-click import + 15-minute store auto-sync (Heroic stays untouched) |
| Lutris | [Irori vs Lutris](https://irori.app/compare/lutris/) | Read-only library import + approved `lutris.net` script runner |
| Playnite | [Irori vs Playnite](https://irori.app/compare/playnite/) | Read-only Windows library, playtime, favorites, and categories import |
| LaunchBox | [Irori vs LaunchBox](https://irori.app/compare/launchbox/) | Open-source GPL-3.0 today on Linux, macOS, and Windows |
| OpenBoxGL | [Irori vs OpenBoxGL](https://irori.app/compare/openboxgl/) | Native GPUI interface with built-in Rust store downloads and Mod Store |

## Feature Maturity

| Area | Status | Notes |
| --- | --- | --- |
| Epic Games, GOG, Steam, Sideload | Stable | Native Rust Epic/GOG protocols, multi-account Steam with macOS Windows bottles and opt-in Workshop, global store priority |
| Importers, Wine/Proton/macOS runtimes, Bento Game Settings, MangoHud, Controller Hub | Stable | Heroic auto-sync, Lutris/Bottles/Faugus/Playnite import, Winetricks profiles, Hex Patcher, Frame Gen, live HUD studio, controller tester |
| Amazon Games, itch.io, ZOOM, PSN (read-only), RomM (opt-in), Emulators (67 platforms), eXo, PC Mod Store | Beta | Native installs, read-only PS4/PS5 trophies, self-hosted RomM sync, 34 emulators with CHD v5/RVZ/ES-DE scanning and retro metadata, full eXo suite, Thunderstore/GameBanana/Nexus/Workshop |
| PC Recompilations, Deals, News & RSS, Direct/BitTorrent downloads, Windows Sandbox | Beta | 1,700+ SHA-256 verified PC ports, 14-store deal tracker, RSS Reader Mode, opt-in `aria2c` zero-seeding downloads, restricted Windows sandbox |
| Xbox / PC Game Pass on Linux, Lutris scripts, OptiScaler, RenoDX | Experimental | Opt-in Linux Xbox runtime, script preview/approval, per-game OptiScaler, surgical `ReShade.ini`, and 1-click RenoDX HDR |
| Translations (19 languages) | Active | Live switching with automatic OS language detection and English fallback |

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
- Opt-in integrations (PlayStation Network, self-hosted RomM, Steam Aurelia, Windows Sandbox, GitHub API token, IGDB, VNDB, SteamGridDB, GG.deals, Discord Rich Presence, Sunshine/Apollo sync, and LaunchBox artwork) stay disabled until you enable them.
- `IRORI_HOME` relocates all config, data, and cache directories under one root (on Windows, a `portable` file next to `irori.exe` does the same).
- Compare trade-offs with Heroic, Lutris, Playnite, LaunchBox, and OpenBoxGL on [irori.app/compare](https://irori.app/compare/).
- For contribution guidelines and localization parity across all 19 languages, check [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for bundled assets, vendored crates, upstream store protocol attributions, and behavioral references.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and our [code of conduct](CODE_OF_CONDUCT.md) before opening a pull request. Questions, setup help, and testing happen on the [Irori Discord](https://discord.gg/SxqY7ExZxY).

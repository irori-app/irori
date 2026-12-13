<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/irori-lockup-dark.svg">
    <img alt="Irori" src="assets/brand/irori-lockup-light.svg" height="96">
  </picture>
</p>

<h3 align="center">Every PC store, emulator, recompilation, mod, and download in one fast native app.</h3>

<p align="center">
  <a href="https://github.com/irori-app/irori/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/irori-app/irori?color=ff6b2c&label=release"></a>
  <a href="https://github.com/irori-app/irori/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/irori-app/irori/total?color=ff6b2c&label=downloads"></a>
  <a href="https://github.com/irori-app/irori/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/irori-app/irori?color=ff6b2c"></a>
  <img alt="Windows, Linux and macOS" src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-ff6b2c">
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-ff6b2c"></a>
</p>

<p align="center">
  <a href="https://irori.app"><b>Website</b></a> ·
  <a href="#download"><b>Download</b></a> ·
  <a href="https://discord.gg/SxqY7ExZxY"><b>Discord</b></a> ·
  <a href="#stores-and-accounts"><b>Features</b></a> ·
  <a href="https://irori.app/features/"><b>Full Features</b></a> ·
  <a href="SECURITY.md"><b>Security & Privacy</b></a>
</p>

<p align="center">
  <img alt="Irori 1.6.5 overview: multi-store library, game page with achievements, emulators, PC recompilations, direct and torrent downloads, and Big Picture" src="docs/screenshots/flow-hero-overview.gif" width="100%">
</p>

Irori unifies your PC library across Steam, Xbox / PC Game Pass, GOG, Epic Games, Amazon Games, itch.io, ZOOM Platform, Battle.net, EA app, Ubisoft Connect, Rockstar, PlayStation Network, and self-hosted RomM libraries, alongside 1,700+ native PC ports and recompilations and 34 emulators covering 67 consoles. Switch between multiple accounts without logging out, download games directly from stores or via HTTP/HTTPS, `.torrent`, and magnet links, track achievements with live in-game popups, install PC mods, and launch into Big Picture mode without keeping separate launchers running.

Built in Rust for Windows, Linux, and macOS with no Electron or bundled browser, Irori [stays light on your PC](#performance) (`0.23%` idle CPU and `145.5 MiB` RAM on a 1,431-game library). It imports existing Heroic (with 15-minute auto-sync), Lutris, Bottles, Faugus Launcher, or Playnite libraries in one click without touching your current setup, and ships everything under GPL-3.0 with zero paid tiers, zero ads, zero telemetry, and logins encrypted locally with your system password vault ([SECURITY.md](SECURITY.md)).

## Download

Linux one-line installer (auto-detects `apt`, `dnf`, `zypper`, and `pacman`, or installs to `~/.local` with `--user`):

```bash
curl -fsSL https://packages.irori.app/install.sh | sh
```

| Platform | Package | Download |
| --- | --- | --- |
| Windows | Installer (no admin rights needed) | [Irori-windows-setup.exe](https://packages.irori.app/download/windows-setup/) |
| Windows | Portable archive | [Irori-windows-portable.zip](https://packages.irori.app/download/windows-portable/) |
| Linux | AppImage (any distro, updates itself) | [Irori-x86_64.AppImage](https://packages.irori.app/download/linux-appimage/) |
| Linux | Flatpak bundle (Steam Deck, Bazzite, immutable Linux) | [Irori-linux.flatpak](https://packages.irori.app/download/linux-flatpak/) |
| Linux | `.deb`, `.rpm`, `.pkg.tar.zst`, ARM64 | [Latest release](https://github.com/irori-app/irori/releases/latest) |
| macOS | Signed and notarized disk image (Apple silicon) | [Irori-macos-arm64.dmg](https://packages.irori.app/download/macos-arm64/) |
| macOS | Signed and notarized disk image (Intel) | [Irori-macos-x86_64.dmg](https://packages.irori.app/download/macos-x86_64/) |

All release binaries and `SHA256SUMS` are on the [latest release](https://github.com/irori-app/irori/releases/latest) and [irori.app/download](https://irori.app/download/).

<details>
<summary><b>How to install</b></summary>

<br>

| System | File | Install |
| --- | --- | --- |
| Windows 10 and 11 (recommended) | `Irori-*-windows-setup.exe` | Run it: installs for your user with no administrator rights required |
| Windows 10 and 11, portable | `Irori-*-windows-portable.zip` | Extract anywhere and run `irori.exe`; config, data, and cache stay in that folder |
| Any Linux distribution (recommended) | `Irori-*-x86_64.AppImage` | `chmod +x Irori-*-x86_64.AppImage && ./Irori-*-x86_64.AppImage` (supports built-in in-app updates with rollback, Gear Lever, and `.zsync` delta updates) |
| Steam Deck, Bazzite, immutable Linux | `Irori-*-linux.flatpak` | `flatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo && flatpak install --user ./Irori-*-linux.flatpak` |
| Debian, Ubuntu, Mint, Pop!_OS | `irori_*-1_amd64.deb` | `sudo apt install ./irori_*_amd64.deb` |
| Fedora, openSUSE | `irori-*-1.x86_64.rpm` | `sudo dnf install ./irori-*.x86_64.rpm` |
| Arch, Manjaro, EndeavourOS, CachyOS | `irori-*-1-x86_64.pkg.tar.zst` | `sudo pacman -U irori-*-x86_64.pkg.tar.zst` |
| NixOS | nixpkgs `irori` | Add `pkgs.irori` to `environment.systemPackages` (see **NixOS (nixpkgs)** below) |
| macOS 12+ (Apple silicon / Intel) | `Irori-*-macos-*.dmg` | Open the `.dmg` and drag Irori to `Applications` |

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
<summary><b>macOS (Homebrew)</b></summary>

<br>

With [Homebrew](https://brew.sh):

```bash
brew install --cask irori-app/tap/irori
```

Run `brew upgrade --cask irori` to install new versions.

</details>

Irori has been accepted into SignPath Foundation for Windows code signing. Until production signing is active, Windows builds may show a SmartScreen prompt on first launch: choose **More info**, then **Run anyway**. See [SECURITY.md](SECURITY.md#verifying-release-artifacts) for checksum and SLSA provenance verification.

## Stores and accounts

- Install, update, and repair Epic Games, GOG, Amazon Games, ZOOM Platform, and itch.io games directly inside Irori without opening their clients.
- Connect Steam (optional QR login and Workshop), Xbox / Microsoft Store (PC Game Pass), Battle.net, EA app, Ubisoft Connect, Rockstar, PlayStation Network (read-only PS4/PS5 library and playtime), and self-hosted RomM libraries.
- Switch between multiple accounts across Steam, Epic Games, GOG, Amazon Games, ZOOM Platform, and itch.io inside one library: pick a default account per store, switch accounts right beside `Play` or `Install` on games owned on more than one account, filter the library by account, and use guided Steam auto-switch across Windows, Linux, and macOS. On Linux, Xbox / PC Game Pass also lets you pair a separate Xbox player account alongside your Microsoft Store account.
- Drag stores into your preferred priority order when you own the same game in more than one place so Irori launches your favorite copy first.
- Switch between Grid, List, and Focus views (`Alt+1` to `Alt+3`), build smart collections, check `Deals` across 14 stores (including Free to claim), and read game patch notes in `News`.

<p align="center">
  <img src="docs/screenshots/flow-stores-hub.gif" width="100%" alt="Stores Hub in Irori 1.6.5 showing connected stores, hidden sources, launcher importers, Deals, and News"><br>
  <sub>Switching between Steam, Epic, GOG, hidden sources, Deals, and News</sub>
</p>

## Downloads and PC Mod Store

- Paste any HTTP/HTTPS URL, `.torrent` file, or magnet link via `+ Add` in Downloads to download files, extract archives automatically, and register portable games straight into your library.
- Resume Epic, GOG, Amazon, ZOOM, and itch.io installs cleanly after pauses or crashes. BitTorrent support is opt-in, runs locally via `aria2c`, and stops at 100% with zero seeding.
- Search and install mods from Thunderstore, GameBanana, Nexus Mods, and optional Steam Workshop inside the built-in PC Mod Store.
- Switch mod profiles per game, start unmodded with `Play Vanilla`, run guided FOMOD installers, and edit mod settings in a visual Config Editor.

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/flow-downloads-link.gif" width="100%" alt="Opening Add download in Irori 1.6.5, entering an open-source Xonotic HTTPS link, and monitoring live transfer speed"><br>
      <sub>Direct HTTPS download with auto-extract and live speed graph</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/flow-mods-store.gif" width="100%" alt="Built-in PC Mod Store in Irori 1.6.5 filtering games for R.E.P.O., browsing Thunderstore mods, opening REPOLib details, and switching to the Config Editor"><br>
      <sub>Browsing Thunderstore mods and editing BepInEx.cfg visually</sub>
    </td>
  </tr>
</table>

## Emulators and PC recompilations

- Point Irori at your ROM or disc folders to organize 67 consoles and retro computers across 34 emulators, including PCSX2, RPCS3, DuckStation, Dolphin, Cemu, Xenia, Lichii (Switch 1/2), Ymir (Saturn), BigPEmu (Jaguar), RetroArch, ScummVM, DOSBox, and MAME.
- Handle compressed disc formats (`.chd`, `.rvz`), standard ROM folder layouts (including ES-DE), automatic retro cover art, self-hosted RomM servers, and eXo retro collections (eXoDOS, eXoWin3x, and more).
- Open the `Recomp` tab to browse and install 1,700+ verified native PC ports and recompilations right alongside your regular PC games.

## Per-game tuning and diagnostics

- Configure the MangoHud FPS overlay (with live preview or your own `MangoHud.conf`), Frame Generation (`LSFG-VK`, `MAKO`, `AFMF`, Smooth Motion), OptiScaler (DLSS, FSR, and XeSS upscaling), ReShade, 1-click RenoDX HDR, combined Steam Launch Options, and a Hex Editor for ultrawide and binary patches with automatic backups.
- Turn on `Highlight changed` in Settings to spot every per-game override at a glance.
- Diagnose launch failures in plain English with one recommended fix button and 1-click Undo.
- Handle runtimes per OS: no-admin installs and optional Windows Sandbox isolation on Windows; Wine and Proton builds with automatic game fixes and app sandboxing on Linux; DXMT (DirectX on Metal), Game Porting Toolkit, CrossOver, and Windows Steam bottles on macOS.

<p align="center">
  <img src="docs/screenshots/flow-game-settings.gif" width="100%" alt="Global and per-game Settings in Irori 1.6.5 with Highlight changed indicators, Wine and Proton, Controller Hub, FPS overlay, and Steam Launch Options"><br>
  <sub>Global and per-game Settings with Highlight changed, Wine/Proton, and FPS overlay</sub>
</p>

## Big Picture and controllers

- Press `Ctrl+Shift+B` for a full controller interface, open it automatically in Steam Deck Game Mode, or boot straight into Irori from your Linux login screen (`irori-session`).
- Use Cinema Home, a Quick Access menu for performance, audio, and controllers, Game Page Achievements, an on-screen keyboard, and a controller tester and remapper in `Settings > Controller`.

<p align="center">
  <img src="docs/screenshots/flow-big-picture.gif" width="100%" alt="Big Picture in Irori 1.6.5 showing bonfire splash, Cinema Home, Game Page Achievements, 4-tab Quick Access, and virtual keyboard"><br>
  <sub>Big Picture Cinema Home, Game Page Achievements, Quick Access, and virtual keyboard</sub>
</p>

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/flow-big-picture-perf.gif" width="100%" alt="Big Picture Performance Studio configuring live MangoHud presets, MAKO Frame Generation, Gamescope and OptiScaler, and Steam Launch Options sync"><br>
      <sub>Performance Studio: live MangoHud, Frame Gen, Gamescope, OptiScaler, and Steam sync</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/flow-big-picture-mods.gif" width="100%" alt="Big Picture Mod Hub browsing and installing Thunderstore mods with a controller"><br>
      <sub>Mod Hub: browse and install PC mods directly with a controller</sub>
    </td>
  </tr>
</table>

## Achievements, saves, and streaming

- Track achievements, history, and live in-game popups across Steam, Epic Games, GOG, Xbox / Microsoft Store, RetroAchievements, and offline or DRM-free local achievement files.
- Keep saves safe with Epic and GOG cloud sync (with conflict prompts before overwriting anything) and 1-click Ludusavi local backups.
- Sync installed games automatically to Sunshine or Apollo for Moonlight streaming, explore playtime heatmaps and Year in Review in Activity, and show your current game in Discord Rich Presence.

For the full breakdown across every screen and OS, visit [irori.app/features](https://irori.app/features/).

## Performance

Typical Electron game launchers spin up 6 to 8 background browser processes and sit near 500 MiB of RAM even when idle. Irori runs as one native Rust binary (`86.7 MiB` on Linux) and releases its GPU context completely when closed to tray (`0 MiB` VRAM, `0.00%` CPU).

Measured on Linux (`Irori 1.6.5`, CachyOS KDE Wayland, RX 9070 XT, `docs/benchmarks/compare.py`, 3 rounds, 45s settle + 30s idle):

| Scenario | Memory (median) | Processes | Idle CPU (median) |
| --- | --- | --- | --- |
| 0 games (empty library) | 112.4 MiB | 1 | 0.00 % |
| 300 games (with artwork) | 127.6 MiB | 1 | 0.03 % |
| 1,000 games (with artwork) | 130.9 MiB | 1 | 0.07 % |
| 1,431 games (real multi-store library) | 145.5 MiB | 1 | 0.23 % (`0.00 %` settled) |

See [docs/BENCHMARKS.md](docs/BENCHMARKS.md) for methodology, VRAM and tray numbers, and hardware details.

## Coming from another launcher?

| Launcher | Honest comparison | Migration in Irori |
| --- | --- | --- |
| Heroic Games Launcher | [Irori vs Heroic](https://irori.app/compare/heroic/) | 1-click import + 15-minute store auto-sync (Heroic stays untouched) |
| Lutris | [Irori vs Lutris](https://irori.app/compare/lutris/) | Read-only library import + approved `lutris.net` script runner |
| Playnite | [Irori vs Playnite](https://irori.app/compare/playnite/) | Read-only Windows library, playtime, favorites, and categories import |
| LaunchBox | [Irori vs LaunchBox](https://irori.app/compare/launchbox/) | Open-source GPL-3.0 today on Windows, Linux, and macOS |
| OpenBoxGL | [Irori vs OpenBoxGL](https://irori.app/compare/openboxgl/) | Native GPU-accelerated interface with built-in store downloads and Mod Store |

<details>
<summary><b>Feature maturity (Stable / Beta / Experimental)</b></summary>

<br>

| Area | Status | Notes |
| --- | --- | --- |
| Epic Games, GOG, Steam, Sideload | Stable | Native Rust Epic/GOG protocols, multi-account switching for Epic, GOG, and Steam, macOS Windows Steam bottles, opt-in Workshop, global store priority |
| Importers, Wine/Proton/macOS runtimes, Game Settings, MangoHud, Controller Hub | Stable | Heroic auto-sync, Lutris/Bottles/Faugus/Playnite import, Winetricks presets, Hex Editor, Frame Gen, live HUD preview, controller tester |
| Amazon Games, itch.io, ZOOM, PSN (read-only), RomM (opt-in), Emulators (67 platforms), eXo, PC Mod Store | Beta | Native multi-account installs (Amazon, itch.io, ZOOM), read-only PS4/PS5 library and playtime, self-hosted RomM sync, 34 emulators with `.chd`/`.rvz`/ES-DE scanning and retro artwork, full eXo suite, Thunderstore/GameBanana/Nexus/Workshop |
| PC Recompilations, Deals, News & RSS, Direct/BitTorrent downloads, Windows Sandbox | Beta | 1,700+ verified PC ports, 14-store deal tracker, RSS Reader Mode, opt-in `aria2c` zero-seeding downloads, Windows Sandbox isolation |
| Xbox / PC Game Pass on Linux, Lutris scripts, OptiScaler, RenoDX | Experimental | Opt-in Linux Xbox runtime, script preview/approval, per-game OptiScaler, built-in ReShade settings, and 1-click RenoDX HDR |
| Translations (19 languages) | Active | Live switching with automatic OS language detection and English fallback |

</details>

## Building

<details>
<summary><b>Build from source (Cargo)</b></summary>

<br>

Requires Rust 1.95+. Linux needs GPUI system libraries (Vulkan, Wayland, X11/xcb, xkbcommon, fontconfig, freetype); the optional `irori-sign-in` helper also uses GTK 3 and WebKitGTK 4.1 (`cargo build -p irori-sign-in`).

```bash
cargo run --release -p irori
# Optional per-user Linux desktop install:
packaging/install.sh
```

</details>

<details>
<summary><b>With Nix</b></summary>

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

</details>

<details>
<summary><b>Repository layout and notes</b></summary>

<br>

| Path | Purpose |
| --- | --- |
| `crates/core`, `crates/secrets`, `crates/services` | Domain model, `Paths`, encrypted logins, library facade |
| `crates/runtime`, `crates/engines`, `crates/mods`, `crates/reshade` | Wine/Proton/umu, emulators, mod store/installers, ReShade/RenoDX/OptiScaler |
| `crates/depot`, `crates/web-downloads`, `crates/epic`, `crates/gog`, `crates/amazon`, `crates/ms*`, `crates/recomp` | Checkpointed downloads, direct/BitTorrent queue, native store protocol crates, Recomp catalog client |
| `crates/store-*`, `crates/extras`, `crates/scripts`, `crates/ludusavi`, `crates/sync`, `crates/troubleshoot` | Store integrations, importers, trackers, Lutris scripts, save backups, sync, diagnostics |
| `crates/ui`, `crates/feature-*`, `crates/irori`, `crates/sign-in` | GPUI interface, screens, shell binary, sign-in helper |

See [AGENTS.md](AGENTS.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for crate rules.

- Store sign-ins use the optional `irori-sign-in` helper window (WebKitGTK on Linux, WKWebView on macOS, WebView2 on Windows) and fall back to your system browser when omitted.
- Opt-in integrations (PlayStation Network, self-hosted RomM, Steam Aurelia, Windows Sandbox, GitHub API token, IGDB, VNDB, SteamGridDB, GG.deals, Discord Rich Presence, Sunshine/Apollo sync, and LaunchBox artwork) stay disabled until you enable them.
- `IRORI_HOME` relocates all config, data, and cache directories under one root (on Windows, a `portable` file next to `irori.exe` does the same).
- For contribution guidelines and localization parity across all 19 languages, check [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md).

</details>

## License and contact

Licensed under GPL-3.0-or-later ([LICENSE](LICENSE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)).

- Bugs and feature requests: [GitHub Issues](https://github.com/irori-app/irori/issues)
- Questions, setup help, and testing: [Irori Discord](https://discord.gg/SxqY7ExZxY)
- Contributing: read [CONTRIBUTING.md](CONTRIBUTING.md) and our [code of conduct](CODE_OF_CONDUCT.md) before opening a pull request
- Security issues: report privately following [SECURITY.md](SECURITY.md)

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/irori-lockup-dark.svg">
    <img alt="Irori" src="assets/brand/irori-lockup-light.svg" height="96">
  </picture>
</p>

<h3 align="center">Stop juggling six launchers. Every store, emulator, PC port, and mod in one fast native app.</h3>

<p align="center">
  <a href="https://github.com/irori-app/irori/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/irori-app/irori?color=ff6b2c&label=release"></a>
  <a href="https://github.com/irori-app/irori/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/irori-app/irori/total?color=ff6b2c&label=downloads"></a>
  <a href="https://github.com/irori-app/irori/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/irori-app/irori?color=ff6b2c"></a>
  <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-ff6b2c">
  <img alt="Windows, Linux and macOS" src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-ff6b2c">
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-ff6b2c"></a>
</p>

<p align="center">
  <a href="https://irori.app"><b>Website</b></a> ·
  <a href="#download"><b>Download</b></a> ·
  <a href="https://discord.gg/SxqY7ExZxY"><b>Discord</b></a> ·
  <a href="#your-library-organized"><b>Features</b></a> ·
  <a href="#light-on-your-pc"><b>Benchmarks</b></a> ·
  <a href="SECURITY.md"><b>Security & Privacy</b></a>
</p>

<p align="center">
  <img alt="Irori overview: multi-store library and side panel, Game Page and Achievements, official Deals, built-in PC Mod Store, and Big Picture with FSR 4 and MAKO Frame Gen" src="docs/screenshots/readme-01-hero.webp" width="100%">
</p>

Irori brings 14 PC stores and launchers, 34 emulators across 67 consoles, and 2,200+ native PC ports into one library. Download games directly from stores or via HTTPS, `.torrent`, magnet, and Cloud Debrid links, install PC mods, track official deals, and switch to Big Picture mode from the same app.

Written from scratch in Rust with no Electron or bundled browser, it holds a real 1,431-game library in `145.5 MiB` of RAM (`112.4 MiB` empty) at `0.00%` idle CPU ([benchmarks](#light-on-your-pc)). Import your existing Heroic, Lutris, Bottles, Faugus, or Playnite setup in one click without changing it. Free and open source under GPL-3.0, with no paid tiers, ads, or telemetry, and store logins stay encrypted in your OS keyring ([SECURITY.md](SECURITY.md)).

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
| Any Linux distribution (recommended) | `Irori-*-x86_64.AppImage` | `chmod +x Irori-*-x86_64.AppImage && ./Irori-*-x86_64.AppImage` (updates itself in-app or via Gear Lever) |
| Steam Deck, Bazzite, immutable Linux | `Irori-*-linux.flatpak` | `flatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo && flatpak install --user flathub org.freedesktop.Platform.Compat.i386//26.08 && flatpak install --user ./Irori-*-linux.flatpak` |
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

<sub>Windows builds are not code-signed yet, so SmartScreen may warn on first launch: choose <b>More info</b>, then <b>Run anyway</b>. See <a href="SECURITY.md#verifying-release-artifacts">SECURITY.md</a> for checksum and SLSA provenance verification.</sub>

---

## Your library, organized

- Continue playing and Favorites banners stay readable in both Dark and Light themes, with one-click collapse and clean blurred backdrops across Grid, List, Focus, and the side panel.
- Drag and drop collection tabs to reorder them, build live-preview Smart Collections, or auto-sync your Steam Favorites and manual Steam collections straight into the tab bar.
- Open any game in the side panel or full Game Page with tabs for `Overview`, `Achievements`, `News`, `Mods`, and `Requirements`, HowLongToBeat times, `Where I left off...` notes, and an Achievements view with clickable rarity filters and spoiler-safe search.
- Press `Ctrl+K` from anywhere to jump to any game, settings screen, or action, or toggle Viewer mode when you just want to browse.

<p align="center">
  <img src="docs/screenshots/readme-02-library-drawer.webp" width="100%" alt="Irori Library with Continue playing banners, drag-and-drop collection tabs, + Add menu, and quick side panel"><br>
  <sub><b>Library and side panel</b>: Continue playing banners, drag-and-drop collection tabs, and quick game details</sub>
</p>

<p align="center">
  <img src="docs/screenshots/readme-03-game-achievements.webp" width="100%" alt="Opening a game with Ctrl+K, Game Page with readable backdrop and top tabs, and desktop Achievements with clickable rarity filters"><br>
  <sub><b>Ctrl+K, Game Page, and Achievements</b>: instant search, readable backdrops, top tabs, and rarity filters</sub>
</p>

## Stores, deals, news, and downloads

- Install, update, and repair Epic Games, GOG, Amazon Games, ZOOM Platform, and itch.io directly without opening their clients.
- Launch Steam games with silent tray startup so the Steam window stops popping over your screen, plus automatic playtime sync and optional QR sign-in and Workshop.
- Connect Xbox / PC Game Pass (including Linux support), Battle.net, EA app, Ubisoft Connect, Rockstar, PlayStation Network (read-only), Game Jolt, and self-hosted RomM servers.
- Switch between multiple accounts across Steam, Epic, GOG, Amazon, ZOOM, and itch.io without logging out, and drag stores into your preferred priority order for duplicate copies.
- Track official-store discounts across 12 regions and currencies in `Deals` (powered by IsThereAnyDeal) with price history charts, a regional max-price slider, expandable Bundles, and claimable freebies.
- Follow read and unread patch notes, gaming press highlighting games in your library, and a week-at-a-glance release calendar in `News`.
- Paste any HTTP/HTTPS URL, `.torrent`, or magnet link (with optional Real-Debrid, TorBox, or AllDebrid API support) for resumable downloads with automatic archive extraction and 1-click library import.

<p align="center">
  <img src="docs/screenshots/readme-04-stores-deals-news.webp" width="100%" alt="Official ITAD Deals in USD with price history, filters, and bundles, plus News Updates, Press, and Releases"><br>
  <sub><b>Official Deals and News</b>: price history, store filters, expandable bundles, patch notes, press, and weekly releases</sub>
</p>

<p align="center">
  <img src="docs/screenshots/readme-05-stores-downloads.webp" width="100%" alt="Stores Hub across Steam, GOG, and third-party launchers, plus direct HTTPS and torrent downloads with auto-extract"><br>
  <sub><b>Stores, launchers, and downloads</b>: 14 stores, Steam silent launch, and direct HTTPS or torrent downloads with auto-extract</sub>
</p>

## Built-in PC Mod Store

- Search and install mods from Thunderstore, GameBanana, Nexus Mods, and optional Steam Workshop right inside Irori.
- Each game shows active mods, loader status, per-game profiles, and separate `Play modded` and `Play vanilla` buttons.
- Drag and drop installed mods to set load order, run FOMOD installers, keep nested archive folders intact, and edit mod `.cfg` and `.ini` files in a visual Config Editor.

<p align="center">
  <img src="docs/screenshots/readme-06-mod-store.webp" width="100%" alt="Irori PC Mod Store for R.E.P.O. showing active mods, Thunderstore mod details, installed mod list, and visual Config Editor"><br>
  <sub><b>PC Mod Store</b>: profiles, mod details, load order management, Play vanilla, and visual config editing</sub>
</p>

## 67 consoles and 2,200+ native PC recompilations

- Organize 67 consoles and retro computers across 34 emulators (PCSX2, RPCS3, DuckStation, Dolphin, Cemu, Xenia, Lichii, Ymir, BigPEmu, RetroArch, ScummVM, DOSBox, MAME, and more) with 1-click installs and updates from GitHub, GitLab, Codeberg, and Flathub plus automatic rollback if an update fails.
- Handle `.chd` and `.rvz` discs, ES-DE folder layouts, BIOS checks, RomM per-platform downloads, full eXo preservation packs, RetroAchievements, and local RPCS3 and shadPS4 trophies.
- Browse 2,200+ verified native PC ports and recompilations in `Recomp`, with automatic detection of compatible games you already own in a `Ready in your library` showcase.

<p align="center">
  <img src="docs/screenshots/readme-07-emulators-recomp.webp" width="100%" alt="Emulators hub covering 67 consoles and 34 emulators with 1-click install and BIOS checks, plus 2,200+ native PC recompilations"><br>
  <sub><b>Emulators and PC Recomp</b>: 67 consoles across 34 emulators with BIOS checks, plus 2,200+ native PC ports</sub>
</p>

## Graphics, controllers, and diagnostics

- Tune per-game `OptiScaler` (DLSS, FSR, XeSS, in-engine frame gen, and low latency) and `Frame gen` (`MAKO`, `LSFG-VK`, `AFMF`, NVIDIA Smooth Motion) in dedicated tabs.
- Preview MangoHud live (or keep your own `MangoHud.conf`), edit `ReShade.ini` visually, install RenoDX HDR in one click, and patch binaries with a built-in Hex Editor that backs up files automatically.
- Configure controllers in a unified studio (`Overview`, `Remaps`, `Test`, `Shortcuts`) with an interactive controller diagram and rumble testing, and manage Wine and Proton builds with pinned versions.
- When a game refuses to start, Diagnostics explains why in plain English, offers one recommended fix button, and lets you undo any setting change in one click.
- Built for every desktop OS: no-admin installs, UAC elevation fallback, and opt-in Windows Sandbox on Windows; Wine/Proton/umu fixes and app sandboxing on Linux; DXMT, Sikarugir, CrossOver, and Windows Steam bottles on macOS.

<p align="center">
  <img src="docs/screenshots/readme-08-tuning-studio.webp" width="100%" alt="Controller Studio interactive diagram and Shortcuts, Wine and Proton Manager, per-game OptiScaler, and active MAKO Frame Gen controls"><br>
  <sub><b>Tuning and hardware studio</b>: Controller Studio, Wine Manager, OptiScaler, and MAKO Frame Gen</sub>
</p>

## Big Picture and Linux gaming session

A controller-first console interface for TVs, HTPCs, and handhelds.

- Cinema Home, full-screen Game Pages with HowLongToBeat and achievements, a 4-tab Quick Access menu (`Menu`, `Performance`, `Audio`, `Controllers`), on-screen keyboard, and a controller Mod Hub.
- Tune FPS limits, MangoHud, Gamescope, OptiScaler, FSR 4, and MAKO Frame Generation from the couch and sync your launch options straight to Steam in one press.
- Give each game its own music from your own files: add songs from Options or the desktop Music dialog, pick a main one, and it plays while the game is focused (and, if you turn it on, on its desktop page).
- Open Big Picture from Desktop mode with a short press of the Guide button, or install `irori-session` on Linux to boot straight into Big Picture from your login screen without loading a desktop environment first.

<p align="center">
  <img src="docs/screenshots/readme-09-big-picture.webp" width="100%" alt="Big Picture Cinema Home, full-screen Game Page, and Options across Performance, Display and Scaling FSR4, and MAKO Frame Gen"><br>
  <sub><b>Big Picture</b>: Cinema Home, full-screen Game Page, live Performance Studio, FSR 4, and MAKO Frame Gen</sub>
</p>

## Activity, saves, and customization

- Explore your play history on a clickable 365-day Activity heatmap, spin Surprise Me when you cannot pick a game, and revisit your year with shareable Year in Review stories.
- Keep Epic and GOG cloud saves synced (with conflict prompts) and back up any game locally in one click with Ludusavi.
- Auto-sync your library to Sunshine or Apollo for Moonlight streaming and show real game cover art on Discord Rich Presence.
- Switch between Dark and Light themes, accent colors, backdrop blur, and 19 languages, inspect disk usage with a visual Storage map, or move a portable folder or external drive anywhere without breaking games, Wine prefixes, or mods.

<p align="center">
  <img src="docs/screenshots/readme-10-activity-customization.webp" width="100%" alt="Activity 365-day heatmap and Year in Review, live Dark and Light theme switching in Appearance, and Storage games-by-size treemap"><br>
  <sub><b>Activity, Appearance, and Storage</b>: 365-day heatmap, Year in Review, live Dark and Light themes, and visual Storage map</sub>
</p>

For the full breakdown across every screen and OS, visit [irori.app/features](https://irori.app/features/).

## Light on your PC

Irori runs as one native Rust binary (`85.6 MiB` on Linux) with no bundled browser processes, instant library search, and zero idle CPU.

Baseline measured on Linux (`Irori 1.6.5`, CachyOS KDE Wayland, RX 9070 XT, `docs/benchmarks/compare.py`, 3 rounds, 45s settle + 30s idle):

| Scenario | Memory (median) | Processes | Idle CPU (median) |
| --- | --- | --- | --- |
| 0 games (empty library) | 112.4 MiB | 1 | 0.00 % |
| 300 games (with artwork) | 127.6 MiB | 1 | 0.03 % |
| 1,000 games (with artwork) | 130.9 MiB | 1 | 0.07 % |
| 1,431 games (real multi-store library) | 145.5 MiB | 1 | 0.00 % settled |

See [docs/BENCHMARKS.md](docs/BENCHMARKS.md) for methodology, tray VRAM numbers, Electron launcher comparisons, and hardware details.

## Coming from another launcher?

| Launcher | Comparison | Migration / notes |
| --- | --- | --- |
| Heroic Games Launcher | [Irori vs Heroic](https://irori.app/compare/heroic/) | 1-click import + auto-sync (Heroic stays untouched) |
| Lutris | [Irori vs Lutris](https://irori.app/compare/lutris/) | Read-only library import + approved `lutris.net` script runner |
| Playnite | [Irori vs Playnite](https://irori.app/compare/playnite/) | Read-only Windows library, playtime, favorites, and categories import |
| LaunchBox | [Irori vs LaunchBox](https://irori.app/compare/launchbox/) | No importer yet; open-source GPL-3.0 on Windows, Linux, and macOS |
| OpenBoxGL | [Irori vs OpenBoxGL](https://irori.app/compare/openboxgl/) | No importer yet; adds built-in store downloads and Mod Store |

<details>
<summary><b>Feature maturity (Stable / Beta / Experimental)</b></summary>

<br>

| Area | Status | Notes |
| --- | --- | --- |
| Epic Games, GOG, Steam, Sideload | Stable | Native Rust Epic/GOG protocols, multi-account switching, Steam silent tray launch, Steam Favorites and collections auto-sync, macOS Windows Steam bottles, opt-in Workshop, global store priority |
| Importers, Wine/Proton/macOS runtimes, Game Settings, MangoHud, Controller Studio | Stable | Heroic auto-sync, Lutris/Bottles/Faugus/Playnite import, Winetricks presets, Hex Editor, Frame Gen (`MAKO`, `LSFG-VK`, `AFMF`), live HUD preview, interactive Controller Studio, portable folder auto-relocation |
| Amazon Games, itch.io, ZOOM, PSN (read-only), Game Jolt, RomM (opt-in), Emulators (67 platforms), eXo, PC Mod Store | Beta | Native multi-account installs (Amazon, itch.io, ZOOM), read-only PS4/PS5 library, opt-in Game Jolt, self-hosted RomM per-platform downloads, 34 emulators with multi-forge updates and RPCS3/shadPS4 trophies, full eXo suite, Thunderstore/GameBanana/Nexus/Workshop with drag-and-drop load order |
| PC Recompilations, Deals, News & RSS, Direct/BitTorrent/Debrid downloads, Windows Sandbox | Beta | 2,200+ verified PC ports with copy detection, official IsThereAnyDeal hub across 12 regions, redesigned Updates/Press/Releases News, opt-in `aria2c` and Cloud Debrid downloads, Windows Sandbox isolation |
| Xbox / PC Game Pass on Linux, Lutris scripts, OptiScaler, RenoDX | Experimental | Opt-in Linux Xbox runtime, script preview/approval, dedicated OptiScaler tab, built-in `ReShade.ini` editor, and 1-click RenoDX HDR |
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

The flake in this repository builds Irori from the checkout, on x86_64 and aarch64 Linux and Apple silicon Macs (flakes must be enabled):

```bash
nix run                          # build and start Irori
nix build && ./result/bin/irori  # build only; the result is in ./result
nix build .#irori-unwrapped      # without the Steam runtime (the default on aarch64 and macOS)
nix develop                      # shell with Rust, the system libraries and the test tools
```

Both the packages and the shell use the Rust version pinned in `rust-toolchain.toml`, the same one CI and releases use. On x86_64 Linux, the default package runs Irori inside the Steam runtime, like the nixpkgs package. `nix develop` provides everything the commands in [AGENTS.md](AGENTS.md#verification-commands-and-pull-request-gate) need (`cargo`, `clippy`, `rustfmt`, `rust-analyzer`, `cargo-nextest`, `cargo-deny`, `cargo-machete`, `python3` and, on Linux, `xvfb-run`), so `cargo run --release -p irori` works inside it. Without cloning, `nix run github:irori-app/irori` builds the latest `main`.

To install a build of `main` on NixOS or nix-darwin, add the flake as an input and use its package in place of `pkgs.irori` (`pkgs.irori-unwrapped` on macOS). Note there is no binary cache, so you will compile irori with this method.

```nix
# flake.nix
inputs.irori.url = "github:irori-app/irori";

# configuration.nix or darwin-configuration.nix (with inputs passed through specialArgs)
environment.systemPackages = [ inputs.irori.packages.${pkgs.stdenv.hostPlatform.system}.default ];
```

On macOS, nix-darwin copies the app to `/Applications/Nix Apps/Irori.app`, and `irori` also works from the terminal.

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
- Opt-in integrations (PlayStation Network, Game Jolt, self-hosted RomM, Steam Aurelia, Cloud Debrid, Windows Sandbox, GitHub API token, IGDB, VNDB, SteamGridDB, Discord Rich Presence, Sunshine/Apollo sync, and LaunchBox artwork) stay disabled until you enable them.
- `IRORI_HOME` relocates all config, data, and cache directories under one root (on Windows, a `portable` file next to `irori.exe` does the same).
- For contribution guidelines and localization parity across all 19 languages, check [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md).

</details>

## Contributors

<a href="https://github.com/irori-app/irori/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=irori-app/irori" alt="Irori contributors" />
</a>

## License and contact

Licensed under GPL-3.0-or-later ([LICENSE](LICENSE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)).

- Bugs and feature requests: [GitHub Issues](https://github.com/irori-app/irori/issues)
- Questions, setup help, and testing: [Irori Discord](https://discord.gg/SxqY7ExZxY)
- Contributing: read [CONTRIBUTING.md](CONTRIBUTING.md) and our [code of conduct](CODE_OF_CONDUCT.md) before opening a pull request
- Security issues: report privately following [SECURITY.md](SECURITY.md)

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
  <img alt="Linux, macOS and Windows" src="https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-ff6b2c">
  <img alt="19 languages" src="https://img.shields.io/badge/languages-19-ff6b2c">
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-ff6b2c"></a>
</p>

<p align="center">
  <a href="https://irori.app"><b>Website</b></a> ·
  <a href="#highlights"><b>Highlights</b></a> ·
  <a href="#install"><b>Install</b></a> ·
  <a href="SECURITY.md"><b>Security & Privacy</b></a> ·
  <a href="THIRD-PARTY-NOTICES.md"><b>Third-Party Notices</b></a> ·
  <a href="docs/FEATURES.md"><b>Full Features</b></a>
</p>

<p align="center">
  <img alt="Irori's library showing custom tabs, a pinned Zombies hybrid collection, connected topbar brand rail, and multi-store game covers" src="docs/screenshots/library-collections.webp" width="100%">
</p>

Irori is a native Rust game launcher rendered on your GPU with GPUI for Linux, macOS, and Windows. It gathers your Epic Games, GOG, Amazon Games, ZOOM Platform, itch.io, Steam, PC recompilations, emulated, eXo, and sideloaded games into one fast library without bundling an embedded browser.

Built around Click-and-Play UX, Irori picks safe defaults automatically so launching or installing a game takes minimal clicks, while keeping deep options (Wine/Proton/umu tuning, HUD presets, upscalers, mods, saves, emulators, and Big Picture) neatly organized until you want them.

Security and privacy guarantees: Irori collects zero telemetry, analytics, or remote crash reports. See [SECURITY.md](SECURITY.md) for the exact network endpoints, encrypted credential storage (`AES-256-GCM`, including SteamGridDB API keys), and how to report vulnerabilities. See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for protocol ports, vendored crates, catalog credits, and behavioral references.

## Highlights

### Click-and-Play in practice

- Starts cleanly with a rebuilt Getting Started guide and 4-step opt-in onboarding (automatic OS language detection, opt-in store connections, drive cards with free space, a guided tour, and a 2-step controller-friendly Big Picture welcome flow).
- Auto-detects installed Proton, Wine, or umu runtimes, default prefixes, controllers, emulators, ROMs, local eXo collections, and install drives so new games launch without manual setup.
- Imports existing libraries, accounts, installs, settings, favorites, categories, and playtime in one click from Heroic, Lutris, Bottles, Faugus Launcher, and Playnite (on Windows).
- Indexes every game, Settings page, individual editable setting, and shell action in Global Search (`Ctrl+K`) and the Quick Launcher (`Ctrl+Alt+K`) with relevance ranking and bilingual, accent-insensitive matching.
- Explains failed launches in plain language with one-click fixes, and centralizes app logs, recent game logs, and crash reports (with automatic home-path redaction) in a unified `Settings > Logs` hub.

### Redesigned Game Pages, PC Recompilations, and News

- Explore games on redesigned two-column Desktop Game Pages featuring a hero banner, compatibility badges, a 4-card progress strip (playtime, achievements, HowLongToBeat, star rating), a unified Cinema trailer and screenshot gallery, inspector cards, and a Steam-linked `News` tab, plus a tabbed 10-foot preview pane in Big Picture.
- Browse, install, and play over 1,700 grouped native PC ports, decompilations, and static recompilations in the dedicated `Stores > Recomp` storefront powered by the open [RecompLauncher](https://recomplauncher.com) catalog, with direct SHA-256 verified GitHub downloads, automatic Proton/Wine binding for Windows-only builds, non-destructive Bring-Your-Own-Data ROM/ISO linking, and save/mod-preserving uninstalls.
- Follow official Steam patch notes for your games (`My games`), read PC gaming articles in a pure-Rust RSS/Atom Reader Mode (`Gaming news` with 5 presets and custom feeds), and check Steam Weekly Releases (WIP) from the built-in `Stores > News` hub without requiring a Steam login or API key.

<p align="center">
  <img src="docs/screenshots/game-page.webp" width="100%" alt="Redesigned desktop Game Page with hero banner, compatibility badges, progress strip, unified trailer and screenshot gallery, HowLongToBeat, and installation details"><br>
  <sub><b>Redesigned desktop Game Page with hero banner, progress strip, Cinema media gallery, and inspector cards</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/recomp.webp" width="100%" alt="PC Recompilations storefront powered by RecompLauncher showing over 1,700 grouped native ports, console filters, and featured titles"><br>
  <sub><b>PC Recompilations storefront (Recomp) powered by the RecompLauncher catalog with one-click install and BYOD linking</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/news.webp" width="100%" alt="Built-in News hub showing unified My games patch notes, Gaming news RSS reader, and Releases tabs"><br>
  <sub><b>Built-in News hub with My games patch notes, pure-Rust RSS Reader Mode, and Steam Weekly Releases (WIP)</b></sub>
</p>

### Windows `.exe` and `.msi` installers without hunting for binaries

- Run Windows setup programs (`.exe` and `.msi`, including Inno Setup repacks) directly inside a game's Wine or Proton prefix from the redesigned `Add game` dialog (with live cover and background preview and a full-width environment variables field).
- When the installer finishes, Irori scans the prefix automatically, selects the installed game executable (filtering out uninstallers, redistributables, and crash handlers), and offers an inline picker if more than one candidate is found.
- Infers clean game titles from parent folders when running `setup.exe` and auto-fills cover, wide banner, and hero art via Steam store search, on-demand Web image search, local files, or SteamGridDB.

### Built-in MangoHud, OptiScaler, and visual tools

- Configure MangoHud on Linux globally or per game with a pinned live preview (`Dark`, `Scene`, `Bright` backdrops and `Live test`), quick presets (`Minimal (FPS)`, `Horizontal`, `Balanced`, `Full`, `Custom`, `Custom Horizontal`), FPS limit with `Late`/`Early` frame pacing, editable low/high FPS color thresholds, OpenGL support enabled by default via `mangohud --dlsym`, live in-game reload, a configurable hotkey to cycle presets in-game, a color wheel with WCAG contrast warnings, a visual monitor position grid, and a side-by-side Steam launch option paste guide (plus Metal HUD on macOS).
- Manage OptiScaler per game (`Stable` and `Nightly` channels, `Mesa (Auto)` with `FakeNVAPI`, `OptiPatcher`, proxy DLL selector, and custom menu shortcut key), ReShade, and RenoDX HDR from official releases with SHA-256 tracking for clean removal, confirmation before overwriting proxy DLLs, Unity render API detection, and Steam Windows games running under Proton on Linux.
- Toggle gamescope, GameMode, DXVK/VKD3D-Proton versions, DLSS/FSR/XeSS upgrades, frame generation (`lsfg-vk` or MAKO), NVIDIA Smooth Motion, Vulkan Reflex, unified FPS caps, and per-game replay clips (`gpu-screen-recorder`) from one place.

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="docs/screenshots/mangohud.webp" width="100%" alt="Irori's built-in MangoHud editor with pinned live preview, quick presets, FPS limit, and metric chips"><br>
      <sub><b>Built-in MangoHud editor with live preview, editable FPS thresholds, and Steam paste guide</b></sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="docs/screenshots/optiscaler.webp" width="100%" alt="Per-game OptiScaler configuration with Stable/Nightly channel, Mesa Auto FakeNVAPI, proxy DLL selector, and OptiPatcher toggle"><br>
      <sub><b>OptiScaler with FakeNVAPI, OptiPatcher, and proxy DLL management</b></sub>
    </td>
  </tr>
</table>

### Library, downloads, emulators, and controller navigation

- Organize large libraries inside a connected topbar and sidebar shell (with an 18 px default desktop scale), customizable tabs (`All`, `Installed`, `Favorites`, `Recently added`), Steam-style hybrid collections (automatic tag/genre rules showing `By tag` matches alongside manual picks and exclusions, 14 colors + color wheel, 64 curated icons, and sidebar pinning), ProtonDB and Steam Deck badges on covers, `On hover` cover captions, a `Surprise me` shuffle card, and bidirectional playtime sync for Epic, GOG, and itch.io.
- Manage all store accounts, external launchers, direct-only "Free to claim" games, multi-currency Deals (with historical lows, ProtonDB ratings, hide-owned filter, and optional GG.deals integration), News, and Recomp from the unified `Stores` destination.
- Track active downloads, queued installs ("Download now" jumps any queued game to the front), verified mid-file checkpointed resume, faster parallel-range single-file transfers, game/component updates, and Irori self-updates in `Downloads`, plus `+ Add download` for direct HTTP/HTTPS links, `.torrent` files, and `magnet:` links (auto-extraction, Library import, and opt-in BitTorrent that stops at 100% with zero seeding).
- Manage Wine and Proton builds in a redesigned two-view Wine Manager (`Builds` side-by-side and `Prefixes`) covering `GE-Proton`, `Proton-CachyOS`, `UMU-Proton`, `DW-Proton`, `Proton-EM`, `Proton-Sarek`, Game Porting Toolkit, Steam linking, `-latest` auto-updates, and one-click rollback.
- Install managed emulators including RetroArch (with a dedicated banner and searchable core modal), DuckStation, PCSX2, PPSSPP, DOSBox Staging, Flycast, melonDS, mGBA, Azahar, Gopher64, DOOM (`IWAD` detection with UZDoom and GZDoom), and one-click Linux Flathub installs (Dolphin, ScummVM, GZDoom, MAME, M64Py, DeSmuME, Ryujinx), plus automatic detection and launching for local eXo collections (`eXoDOS`, `eXoWin3x`, `eXoScummVM`, `eXoDemoscene`).
- Navigate desktop mode in 2D with a controller (column focus zones, 2D card grids, and `LB`/`RB` tab switching), calibrate all 17 buttons per controller with a guided spotlight wizard, and launch Big Picture mode (auto-activating in Steam Gaming Mode on Steam Deck and Bazzite) with an in-game overlay.

<p align="center">
  <img src="docs/screenshots/deals.webp" width="100%" alt="Stores and Deals page showing direct-only Free to claim games, regional historical lows, hide-owned filter, GG.deals integration, and ProtonDB ratings"><br>
  <sub><b>Stores and Deals with direct Free to claim games, regional historical lows, GG.deals, and ProtonDB ratings</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/downloads.webp" width="70%" alt="Add download dialog supporting direct HTTP/HTTPS links, magnet URIs, and local .torrent files with auto-extract and Add to library options"><br>
  <sub><b>Direct HTTP/HTTPS, magnet, and opt-in .torrent download manager with automatic extraction and Library import</b></sub>
</p>

<details>
<summary>More screenshots: hybrid collections, unified Stores &amp; Accounts, Wine/Proton manager, emulators, and personal stats</summary>

<br>

<p align="center">
  <img src="docs/screenshots/collection-creation.webp" width="75%" alt="New collection dialog showing a Souls collection with the Souls-like tag automatically matching 16 games marked By tag, 14 colors, and 64 icons"><br>
  <sub><b>Hybrid collection builder: tag rules pull matching games automatically (By tag) alongside manual picks</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/stores-launchers.webp" width="100%" alt="Unified Stores and Accounts page with GOG, Steam, Epic Games, Amazon Games, ZOOM Platform, Xbox, Sync all, and Disconnect controls"><br>
  <sub><b>Unified Stores and Accounts page with Sync all, Disconnect controls, and third-party launchers</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/wine-manager.webp" width="100%" alt="Redesigned two-view Wine manager showing installed builds side by side with GE-Proton downloads, Steam linking, and one-click rollback"><br>
  <sub><b>Redesigned Wine and Proton manager with side-by-side Builds, Steam linking, -latest auto-updates, and one-click rollback</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/emulators.webp" width="95%" alt="Emulators page with RetroArch banner and Cores button, managed downloads, and Linux Flathub one-click installs"><br>
  <sub><b>Emulators page with RetroArch core manager, managed downloads, and one-click Linux Flathub installs</b></sub>
</p>

<p align="center">
  <img src="docs/screenshots/stats.webp" width="100%" alt="Personal Stats page with playtime summary, goals, achievements, daily chart, and top games"><br>
  <sub><b>Personal Stats with playtime breakdown, goals, achievements, daily activity, and top games</b></sub>
</p>

</details>

For the full feature reference across all screens and platforms, see [docs/FEATURES.md](docs/FEATURES.md).

## Install

Ordered by package trust channel on each operating system (all files are on the [latest release](https://github.com/irori-app/irori/releases/latest) and [irori.app/#download](https://irori.app/#download)):

### Linux

1. Quick install (any distribution):
   ```bash
   # Auto-detects apt, dnf, zypper or pacman (with irori-sign-in on Arch),
   # or installs to ~/.local on SteamOS, Bazzite, Fedora Atomic and NixOS:
   curl -fsSL https://packages.irori.app/install.sh | sh

   # No-sudo user install on any distribution (AppImage/tarball with built-in in-app updates):
   curl -fsSL https://packages.irori.app/install.sh | sh -s -- --user
   ```
2. AppImage: download `Irori-…-x86_64.AppImage` (or `-aarch64.AppImage`), `chmod +x`, and run (supports built-in in-app updates with rollback, plus Gear Lever and `.zsync` delta updates).
3. Flatpak bundle (recommended on Steam Deck, Bazzite, and other immutable Linux desktops; Flathub submission is planned):
   ```bash
   flatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo
   flatpak install --user ./Irori-*-linux.flatpak
   ```
4. Manual GPG-verified `packages.irori.app` repositories for mutable distributions (Fedora COPR and AUR publishing are planned; on immutable Fedora Atomic desktops such as Bazzite, use `--user`, the Flatpak, or the AppImage above):
   <details>
   <summary>Debian, Ubuntu, Mint, Pop!_OS / Fedora / openSUSE / Arch, CachyOS</summary>

   ```bash
   # Debian / Ubuntu / Mint / Pop!_OS
   sudo apt install -y curl
   curl -fsSL https://packages.irori.app/irori.gpg | sudo tee /usr/share/keyrings/irori.gpg > /dev/null
   curl -fsSL https://packages.irori.app/irori.list | sudo tee /etc/apt/sources.list.d/irori.list
   sudo apt update && sudo apt install irori

   # Fedora
   sudo curl -fsSLo /etc/yum.repos.d/irori.repo https://packages.irori.app/irori.repo
   sudo dnf install irori

   # openSUSE (Tumbleweed / Leap)
   sudo rpm --import https://packages.irori.app/irori.asc
   sudo curl -fsSLo /etc/zypp/repos.d/irori.repo https://packages.irori.app/irori.repo
   sudo zypper refresh && sudo zypper install irori

   # Arch / Manjaro / EndeavourOS / CachyOS
   curl -fsSLo /tmp/irori.asc https://packages.irori.app/irori.asc
   sudo pacman-key --add /tmp/irori.asc && sudo pacman-key --lsign-key 6DD7B72703FE3BD5C719F4CE6FE681AB798DF656
   grep -Eq '^[[:space:]]*\[irori\][[:space:]]*$' /etc/pacman.conf || printf '\n[irori]\nServer = https://packages.irori.app/arch/$arch\n' | sudo tee -a /etc/pacman.conf
   sudo pacman -Syu --needed irori irori-sign-in
   ```

   </details>
5. Build from source (see [Building](#building)).

### Windows

1. Scoop (winget publishing is planned):
   ```powershell
   scoop bucket add irori https://github.com/irori-app/scoop-bucket
   scoop install irori
   ```
2. Per-user setup or portable zip: download `Irori-…-windows-setup.exe` (no admin rights required) or `Irori-…-windows-portable.zip` from the latest release. Builds are not yet Authenticode-signed, so SmartScreen may prompt on first launch.

### macOS

1. Homebrew cask: `brew install --cask irori-app/tap/irori`
2. Signed and notarized `.dmg` for Apple silicon and Intel from the latest release.

## Feature Maturity

| Area | Status | Notes |
| --- | --- | --- |
| Epic Games, GOG, Steam, Sideload | Stable | Built-in Rust Epic/GOG protocols; local and optional Steam sync; automatic `.exe`/`.msi` installer executable detection |
| Heroic / Lutris / Bottles / Faugus / Playnite import, Wine / Proton / umu, MangoHud / Metal HUD | Stable | One-click migration, two-view runtime manager with Steam linking and rollback, prefix setup, cloud/Ludusavi saves, and live HUD editor |
| Amazon Games, itch.io, ZOOM Platform, Emulators, Local eXo collections | Beta | Functional store installs/updates, itch.io playtime sync, managed + Linux Flathub emulators, DOOM (`IWAD` + UZDoom/GZDoom), and `eXoDOS`/`eXoWin3x`/`eXoScummVM` support |
| PC Recompilations (`Recomp`), News & RSS Reader, Direct link / BitTorrent downloads | Beta | RecompLauncher catalog with BYOD linking; Steam patch notes and pure-Rust RSS Reader Mode (Steam Weekly Releases is WIP); opt-in `aria2c` BitTorrent with zero seeding |
| Xbox / PC Game Pass on Linux (`msixvc`/`msstore` + Nexus Runtime), Lutris scripts, OptiScaler, RenoDX | Experimental | Opt-in integrations; per-game OptiScaler with Steam Proton support and SHA-256 clean removal, while title and hardware coverage is still evolving |
| Non-English translations (18 languages besides English) | Complete | Full UI coverage across all 18 non-English locales; English is maintained directly and community reviews remain welcome |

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

See [docs/PLATFORMS.md](docs/PLATFORMS.md) for macOS/Windows build details and data paths, [docs/RELEASING.md](docs/RELEASING.md) for release packaging, and [docs/RELEASE_QA.md](docs/RELEASE_QA.md) for the release verification checklist.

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

- Store sign-ins use the optional `irori-sign-in` helper window (WebKitGTK on Linux, WKWebView on macOS, WebView2 on Windows) and fall back cleanly to your system browser when omitted.
- Opt-in integrations (IGDB, VNDB, SteamGridDB, GG.deals, Discord Rich Presence, Sunshine/Apollo sync, and LaunchBox artwork) stay disabled or idle until you turn them on or look up a game.
- `IRORI_HOME` relocates all config, data, and cache directories under one root (on Windows, a `portable` file next to `irori.exe` does the same).
- Compare trade-offs with Heroic, Lutris, and Playnite on [irori.app/compare](https://irori.app/compare/): mature launchers still hold advantages in battle-tested Flathub distribution (Heroic), legacy community install scripts (Lutris), or Windows plugin ecosystems (Playnite).
- For hardware requirements, translation guidelines, and platform-specific data paths, check [docs/PLATFORMS.md](docs/PLATFORMS.md) and [CONTRIBUTING.md](CONTRIBUTING.md).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for bundled assets, vendored crates, upstream store protocol attributions, and behavioral references.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and our [code of conduct](CODE_OF_CONDUCT.md) before opening a pull request.

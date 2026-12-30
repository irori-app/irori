<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/tour/intro-still.webp">
    <img src="docs/tour/logo.webp" width="876" alt="Irori. A sword lands in the logs and lights a bonfire beneath a starry sky.">
  </picture>
</p>

<h3 align="center">One library. Every game you forgot you owned.</h3>

<p align="center">
  <a href="https://github.com/irori-app/irori/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/irori-app/irori?color=ff6b2c&label=release"></a>
  <a href="https://github.com/irori-app/irori/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/irori-app/irori/total?color=ff6b2c&label=downloads"></a>
  <a href="https://github.com/irori-app/irori/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/irori-app/irori?color=ff6b2c"></a>
  <a href="LICENSE"><img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-ff6b2c"></a>
</p>

<p align="center">
  <a href="#download"><b>Download</b></a> ·
  <a href="#your-library-organized"><b>Take the tour</b></a> ·
  <a href="#big-screen"><b>Big Screen</b></a> ·
  <a href="#graphics-and-performance"><b>Graphics &amp; performance</b></a> ·
  <a href="#light-on-your-pc"><b>Benchmarks</b></a> ·
  <a href="https://irori.app/docs/getting-started/"><b>Guides</b></a> ·
  <a href="https://discord.gg/SxqY7ExZxY"><b>Discord</b></a>
</p>

You remember the game. Was it on Steam? GOG? In that bundle you bought three summers ago?

**Irori** is a free, open-source game launcher for Windows, Linux and macOS. Bring your PC games, emulated games and native ports together, find a title and press **Play**.

<p align="center">
  <img src="docs/tour/hero.webp" width="900" alt="Opening Big Screen from the desktop library and browsing Elden Ring, Cyberpunk 2077 and Horizon Zero Dawn.">
</p>

## Download

| Where do you play? | Start here | More options |
| --- | --- | --- |
| Windows | [Installer](https://packages.irori.app/download/windows-setup/) | [Portable ZIP](https://packages.irori.app/download/windows-portable/) |
| Linux | [AppImage](https://packages.irori.app/download/linux-appimage/) | [Package managers](INSTALL.md#linux) |
| Steam Deck or Bazzite | [Flatpak bundle](https://packages.irori.app/download/linux-flatpak/) | [Install in Desktop Mode](INSTALL.md#flatpak-and-steam-deck) |
| macOS | [Apple silicon](https://packages.irori.app/download/macos-arm64/) | [Intel](https://packages.irori.app/download/macos-x86_64/) |

The Windows and Linux links above are for x64. [All downloads, including ARM64](https://github.com/irori-app/irori/releases/latest) · [Verify your download](SECURITY.md#verifying-release-artifacts) · [Installation guide](INSTALL.md)

> This tour follows `main` and includes a few previews. Screens use sample libraries, prices and play times. See the [latest release notes](https://github.com/irori-app/irori/releases/latest) for what's in your download.

<img align="right" alt="" width="38" src="docs/tour/library.svg">

## Your library, organized

Already using Heroic, Lutris, Bottles, Faugus Launcher, Playnite or ScummVM? Import your games and keep your setup.

Browse the covers in **Grid**, skim titles in **List** or use **Focus** to keep a game page open beside your shelf.

<p align="center">
  <img src="docs/tour/layouts.webp" width="805" alt="The View menu switches the same library from Grid to List to Focus, with Spiritfarer beside the covers.">
</p>

### What should we play tonight?

Make a **Smart Collection** called *Ready to play*. Give it one rule, **Installed**, and watch the list fill up. Install another game tomorrow and it joins automatically.

<p align="center">
  <img src="docs/tour/collections.webp" width="750" alt="Adding the Installed rule to Ready to play finds 12 games before the collection is saved.">
</p>

Know the name? Press <kbd>Ctrl</kbd> + <kbd>K</kbd>, type a few letters and open the game's actions. Try it with a setting or a command, too.

<p align="center">
  <img src="docs/tour/search.webp" width="780" alt="Typing Spirit narrows the command palette to Spiritfarer. The actions menu offers Play, Show and Add to favorites.">
</p>

<details>
<summary><b>Where did that cover come from?</b> Choose your artwork and metadata sources.</summary>

When a store leaves a gap, Irori checks other sources for artwork and game details. Move your favorite source up the list, refresh your library or drop in a cover of your own.

<p align="center">
  <img src="docs/tour/artwork.webp" width="730" alt="GameDB moves above IGDB in Source priority. Irori saves the new order and offers to refresh the library.">
</p>

</details>

<img align="right" alt="" width="38" src="docs/tour/stores.svg">

## Your stores, side by side

Your installed **Steam** games show up automatically. Sign in with Steam Guard or a QR code to see the rest of your library, including games shared through Steam Families.

**[Aurelia](https://github.com/Drackrath/Aurelia)** is an optional, unofficial Steam client. Sign in to Aurelia to install, update and launch supported Steam games, sync Steam Cloud saves and subscribe to Steam Workshop items right in Irori.

To set it up, open **Stores** → **Steam** and select **Configure** next to **Aurelia**. Games with Valve Anti-Cheat (VAC) or other active anti-cheat software still launch through the official Steam client.

<p align="center">
  <img src="docs/tour/steam.webp" width="850" alt="Opening the optional Aurelia settings in Stores, with all ten store connections visible beside Steam.">
</p>

Install supported games directly from **Epic Games**, **Battle.net**, **GOG**, **Amazon Games** (Prime Gaming), **ZOOM Platform**, **itch.io** and **Game Jolt**.

<p align="center">
  <img src="docs/tour/battlenet.webp" width="800" alt="Battle.net connected in Stores with Direct downloads available.">
</p>

| More places to find your games | What you can do in Irori |
| --- | --- |
| **Xbox**, **Microsoft Store** and **PC Game Pass** | On Windows, launch games installed through the Xbox app or Microsoft Store. On Linux, install and play supported titles with Proton and the Nexus Runtime. |
| **EA app**, **Ubisoft Connect**, **Rockstar Games Launcher** and **TapTap** | Find and launch installed games. Each launcher handles its own updates. |
| **PlayStation Network (PSN)** | See the PS4 and PS5 games you've played and your playtime for each. This connection is read-only. |
| **RomM** | Sync your catalog and download ROMs from your own server. |

Own a game twice? Pick which copy to install this time without changing your usual store preference.

<p align="center">
  <img src="docs/tour/stores.webp" width="745" alt="The installer switches from the GOG copy of Bō: Path of the Teal Lotus to Epic Games.">
</p>

<details>
<summary><b>Is that really a deal?</b> Narrow a sale down to your favorite stores.</summary>

**Deals** uses IsThereAnyDeal to compare prices across official stores. Filter by store, region or budget, then open a game to check its price history.

<p align="center">
  <img src="docs/tour/deals.webp" width="775" alt="Selecting Steam in the Deals filters narrows a sample sale to Steam offers.">
</p>

You can also follow release dates and patch notes in **News**. **Downloads** handles direct links, torrents and magnet links, with support for pausing and resuming transfers.

</details>

<img align="right" alt="" width="38" src="docs/tour/couch.svg">

## Big Screen

Put your feet up. Pick a game with your controller and linger on the cover to watch its trailer.

<p align="center">
  <img src="docs/tour/trailer.webp" width="825" alt="The selected game starts a trailer above the Big Screen carousel.">
</p>

Got an evening or a whole weekend? Open a game to see how long the main story takes and how much time the extras might add. The new **Overview** and **Details** tabs are in preview.

<p align="center">
  <img src="docs/tour/bigscreen.webp" width="830" alt="The Spiritfarer page shows main story and completion times, then switches to install details.">
</p>

On Linux, the optional `irori-session` package lets you start Big Screen straight from the login screen.

### While you're playing

Can't hear your friends over the boss fight? Open **Quick Access** and turn down just the game. The in-game overlay is available on Windows and supported Linux sessions. Here's a preview of the five tabs on Linux.

<p align="center">
  <img src="docs/tour/overlay.webp" width="365" alt="Quick Access on Linux cycles through Session, Performance, Audio, Controllers and System.">
</p>

<details>
<summary><b>Try a different frame limit for one session</b></summary>

In the Quick Access preview, open **Performance** and pick a frame limit in a supported Gamescope session. Your saved game profile stays as it was.

<p align="center">
  <img src="docs/tour/fps.webp" width="486" alt="The Gamescope frame limit changes from 30 to 45, 60 and 90 FPS before returning to 60.">
</p>

</details>

<img align="right" alt="" width="38" src="docs/tour/retro.svg">

## Bring out the cartridges

Add a folder of ROMs and browse by system. Irori helps you set up emulators and check for missing BIOS files. Switch from box art to cartridges and discs in **Emulated**. In Big Screen, the artwork sits beside the game's logo when available.

<p align="center">
  <img src="docs/tour/cartridges.webp" width="41%" alt="Mario Kart 64 and Super Smash Bros. shown as Nintendo 64 cartridges in the desktop library.">
  <img src="docs/tour/retro.webp" width="56%" alt="The Big Screen carousel and game pages pair each Nintendo 64 logo with its cartridge.">
</p>

### Wait, there's a PC port?

Open **Stores** and choose **Recomp**. The **Quiver** catalog adds more games and native ports alongside **RecompLauncher**. Filter by platform and check which projects need files from an original copy you own.

<p align="center">
  <img src="docs/tour/quiver.webp" width="825" alt="In the combined Recomp catalog, the Nintendo filters narrow the list to Nintendo 64 and Switch.">
</p>

<img align="right" alt="" width="38" src="docs/tour/mods.svg">

## Just one more mod

Pick a game and open **Mods** to browse **GameBanana**, **Nexus Mods**, **Steam Workshop** and **Thunderstore**. Sources vary by game. For Steam Workshop, install and enable **Aurelia** under **Stores** → **Steam**.

Trying a Nexus Mods collection? Check the required files, pick the extras you want and give the collection its own profile.

<p align="center">
  <img src="docs/tour/nexus.webp" width="792" alt="Choosing two optional mods and a clean profile for an example Nexus Mods collection.">
</p>

<details>
<summary><b>Day trips or night walks?</b> Switch mod profiles without rebuilding your load order.</summary>

One profile has a map and quieter rivers. The other adds roadside lanterns and a sky full of stars. Pick a profile and choose **Play modded**, or take the original game for a spin with **Play vanilla**.

<p align="center">
  <img src="docs/tour/mods.webp" width="758" alt="Switching from Day trips to Night walks enables two more mods and changes the load order.">
</p>

Drag mods to change the load order, then fine-tune their settings.

</details>

## Graphics and performance

Want a tiny FPS counter in one game and a graph of frame times in another? Open **FPS Overlay** in the game's settings and choose **Custom**. Your other games keep their usual settings.

| Platform | What you can do |
| --- | --- |
| Linux | Pick the stats, colors and size of your **MangoHud** overlay. With **Gamescope**, you can also set the resolution, scaling and frame limit per game. |
| Windows | Show frame times, CPU and GPU usage with **RivaTuner Statistics Server (RTSS)**. Install and start RTSS separately. |
| macOS | Turn on Apple's **Metal HUD** to check frame rates in games that use Metal. |

<p align="center">
  <img src="docs/tour/fps-overlay.webp" width="704" alt="Switching Spiritfarer to a custom MangoHud overlay and resizing the stats in the Linux preview.">
</p>

### Frame generation

What does **2×** mean? In this Linux preview, **MAKO** adds one extra frame (orange) between each pair of frames the game draws (blue). The preview uses sample data so you can try different frame rates before you launch the game.

<p align="center">
  <img src="docs/tour/frame-gen.webp" width="704" alt="Selecting MAKO at 2x in Frame generation, then trying sample rates of 45, 90 and 60 FPS.">
</p>

On Linux, you can also use **LSFG-VK** with your Steam copy of Lossless Scaling, **AFMF** on supported AMD cards or **NVIDIA Smooth Motion** on compatible GeForce RTX cards.

For supported Windows games, **OptiScaler** lets you switch between DLSS, FSR and XeSS upscaling and adjust frame generation. Try **ReShade** to change the look of a game, or **RenoDX** to add or improve HDR in supported single-player games.

<img align="right" alt="" width="38" src="docs/tour/sync.svg">

## Make it yours

Pick a palette and see how it looks on your own shelf. [Theme and layout packs](docs/EXTENSIONS.md) can change fonts, icons, controller prompts and sounds, too.

[First desktop theme](crates/packs/examples/studio-guide/README.md) · [Five themes and downloads](crates/packs/examples/stage/README.md) · [Design guide](crates/packs/examples/studio-guide/design.md) · [Code guide](crates/packs/examples/studio-guide/code.md) · [Troubleshooting](crates/packs/examples/studio-guide/help.md)

<p align="center">
  <img src="docs/tour/themes.webp" width="648" alt="The library preview changes as Catppuccin, Solarized and Gruvbox palettes are selected.">
</p>

<details>
<summary><b>Give your games a soundtrack</b> and pick your own preview videos.</summary>

Open **Edit details** and drop a video into **Preview video**. Add a theme song for the game, or give an entire collection its own music.

<p align="center">
  <img src="docs/tour/game-media.webp" width="600" alt="Adding Preview.mp4 to Mario Kart 64 in Edit details, next to the Theme music field.">
</p>

</details>

<details>
<summary><b>Try the Steam Controller's right pad as a trackball</b></summary>

Set up buttons and sticks for SDL controllers or tune a layout for one game. On the original Steam Controller, try using the left trigger to turn on gyro aiming and a grip to reach a shoulder button.

<p align="center">
  <img src="docs/tour/controller.webp" width="815" alt="Steam Controller settings for trackball movement, left trigger gyro aiming and a grip button.">
</p>

</details>

### New computer, same favorites

Connect **Google Drive** to sync favorites, playtime, artwork and portable game settings. Store sign-ins and install paths stay on each computer. If **Continue with Google** is disabled, check **Advanced** for the Google client ID your build needs. You can also sync through a folder, WebDAV or rclone.

<p align="center">
  <img src="docs/tour/sync.webp" width="637" alt="Selecting Google Drive in Saves and backup, then choosing to sync artwork links and files.">
</p>

For save files, use supported store cloud saves or back them up with Ludusavi. For streaming, sync your library to Sunshine or Apollo and play through Moonlight.

## Light on your PC

Irori is written in Rust and runs without a bundled browser. Here's how much memory and CPU **Irori 1.6.5** used with the library open on Linux. Each figure is the median of three runs.

| Library | Memory | Processes | Idle CPU |
| --- | ---: | ---: | ---: |
| Empty | 112.4 MiB | 1 | 0.00% |
| 300 sample games with artwork | 127.6 MiB | 1 | 0.03% |
| 1,000 sample games with artwork | 130.9 MiB | 1 | 0.07% |
| 1,431 games from multiple stores | 145.5 MiB | 1 | 0.23% |

With the 1,431-game library, CPU usage dropped to 0.00% once background activity settled.

[Benchmark results and test setup](docs/BENCHMARKS.md#irori-165) · [Full feature list](https://irori.app/features/)

## Help and privacy

[Read the guides](https://irori.app/docs/getting-started/), [ask on Discord](https://discord.gg/SxqY7ExZxY) or [report a bug](https://github.com/irori-app/irori/issues).

Irori has no ads, paid tiers or telemetry. [Security and privacy](SECURITY.md) explains how Irori stores credentials, which services it contacts and how to report a vulnerability privately.

## Building

[Build your first extension](examples/extensions/README.md) · [Desktop Theme Studio](crates/packs/examples/THEME_STUDIO.md) · [Game icons and widgets](crates/packs/examples/DESKTOP_IMAGES.md)

[Build from source](INSTALL.md#build-from-source) · [Build with Nix](INSTALL.md#with-nix) · [Architecture](docs/ARCHITECTURE.md) · [Development guide](AGENTS.md)

## Contributors

Translations, bug reports and testing are welcome. See the [contributing guide](CONTRIBUTING.md) and our [code of conduct](CODE_OF_CONDUCT.md).

<a href="https://github.com/irori-app/irori/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=irori-app/irori" alt="Irori contributors" />
</a>

## License

[GPL-3.0-or-later](LICENSE) · [Third-party notices](THIRD-PARTY-NOTICES.md) · [irori.app](https://irori.app/)

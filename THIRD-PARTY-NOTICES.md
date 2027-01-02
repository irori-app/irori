<p align="center">
  <img alt="Irori" src="assets/brand/irori-glyph.svg" height="64">
</p>

<h1 align="center">Third-Party Notices</h1>

<p align="center"><b>Built with gratitude on open-source foundations.</b></p>

<p align="center">
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-ff6b2c"></a>
  <img alt="Open-source attributions" src="https://img.shields.io/badge/attributions-verified-ff6b2c">
  <a href="SECURITY.md"><img alt="Security & Privacy" src="https://img.shields.io/badge/security-policy-ff6b2c"></a>
</p>

<p align="center">
  <a href="#protocol-ports"><b>Protocol Ports</b></a> ·
  <a href="#vendored-and-patched-crates"><b>Vendored Crates</b></a> ·
  <a href="#bundled-fonts-themes-and-brand-assets"><b>Assets & Binaries</b></a> ·
  <a href="#external-catalog-feeds"><b>Feeds</b></a> ·
  <a href="#behavioral-references"><b>References</b></a> ·
  <a href="#trademark-notice"><b>Trademarks</b></a>
</p>

Irori itself is licensed under [GPL-3.0-or-later](LICENSE). This page credits the upstream projects, vendored crates, bundled assets, and behavioral references that make it possible.

## Protocol Ports

Clean-room Rust protocol implementations ported from open-source store clients:

| Workspace Crate | Upstream Reference | License | Notes |
| --- | --- | --- | --- |
| `crates/epic` | [derrod/legendary](https://github.com/derrod/legendary) | GPL-3.0 | Epic Games Store manifest, chunk download, library, cloud save, and overlay protocols |
| `crates/gog` | [Heroic-Games-Launcher/heroic-gogdl](https://github.com/Heroic-Games-Launcher/heroic-gogdl) | GPL-3.0 | GOG auth, content metadata, depot manifests, installers, and cloud saves |
| `crates/amazon` | [imLinguin/nile](https://github.com/imLinguin/nile) | GPL-3.0 | Amazon Games authentication, signed manifests, and SDK handling |
| `crates/msixvc` | [domsvoboda/nexus-launcher](https://github.com/domsvoboda/nexus-launcher) (Xodus) | MIT | MSIXVC package parsing, AES-XTS decryption, and streaming installation |
| `crates/msstore` | [domsvoboda/nexus-launcher](https://github.com/domsvoboda/nexus-launcher) (Xodus) | MIT | Microsoft Store and Xbox Live device auth, tokens, licensing, and catalog APIs |
| `crates/tact` | [GloriousEggroll/openbnet](https://github.com/GloriousEggroll/openbnet) | GPL-3.0-or-later | TACT/BLTE/CASC/NGDP binary parsers, BPSV tables, install/download manifests, and local CASC data store |
| `crates/battlenet` | [GloriousEggroll/openbnet](https://github.com/GloriousEggroll/openbnet) | GPL-3.0-or-later | Battle.net Ribbit version service, public catalog, product configs, web account library, and TACT/BLTE/CASC installer |
| `crates/core` (`src/fs_part.rs`) | [agalwood/Motrix](https://github.com/agalwood/Motrix) (`packages/finalize-fs`) | MIT | Resilient `.irori-part` finalization with Windows lock retry backoff and filename sanitization |

## Vendored and Patched Crates

These crates live inside the repository with their upstream licenses preserved intact:

| Workspace Path | Component | License | License Files |
| --- | --- | --- | --- |
| `crates/comet` | Fork of [imLinguin/comet](https://github.com/imLinguin/comet) 0.4.1 (protocol definitions from [Yepoleb/gog_protocols](https://github.com/Yepoleb/gog_protocols)) | Apache-2.0 (`comet`), CC0 (`proto`) | [`crates/comet/LICENSE-APACHE`](crates/comet/LICENSE-APACHE), [`crates/comet/proto/LICENSE`](crates/comet/proto/LICENSE) |
| `crates/gpui-pre` | Patched `gpui-pre` 0.3.9 | Apache-2.0 | [`crates/gpui-pre/LICENSE-APACHE`](crates/gpui-pre/LICENSE-APACHE) |
| `crates/gpui-pre-windows` | Patched `gpui-pre-windows` 0.3.9 | Apache-2.0 | [`crates/gpui-pre-windows/LICENSE-APACHE`](crates/gpui-pre-windows/LICENSE-APACHE) |
| `crates/gpui-pre-linux` | Patched `gpui-pre-linux` 0.3.9 | Apache-2.0 | [`crates/gpui-pre-linux/LICENSE-APACHE`](crates/gpui-pre-linux/LICENSE-APACHE) |
| `crates/gpui-pre-wgpu` | Patched `gpui-pre-wgpu` 0.3.9 | Apache-2.0 | [`crates/gpui-pre-wgpu/LICENSE-APACHE`](crates/gpui-pre-wgpu/LICENSE-APACHE) |
| `crates/gilrs` | [Patched `gilrs` 0.11.2](crates/gilrs/PATCHES.md) (with bundled `SDL_GameControllerDB`) | Apache-2.0 OR MIT (`gilrs`), Zlib (`SDL_GameControllerDB`) | [`crates/gilrs/Cargo.toml`](crates/gilrs/Cargo.toml), [`crates/gilrs/LICENSE-MIT`](crates/gilrs/LICENSE-MIT), [`crates/gilrs/SDL_GameControllerDB/LICENSE`](crates/gilrs/SDL_GameControllerDB/LICENSE) |
| `crates/gilrs-core` | [Patched `gilrs-core` 0.6.8](crates/gilrs-core/PATCHES.md) | Apache-2.0 OR MIT | [`crates/gilrs-core/Cargo.toml`](crates/gilrs-core/Cargo.toml), [`crates/gilrs-core/LICENSE-MIT`](crates/gilrs-core/LICENSE-MIT) |
| `crates/zed-xim` | [Patched `zed-xim` 0.4.0-zed](crates/zed-xim/PATCHES.md) | MIT | [`crates/zed-xim/Cargo.toml`](crates/zed-xim/Cargo.toml), [`crates/zed-xim/LICENSE`](crates/zed-xim/LICENSE) |
| `crates/xim-ctext` | [Patched `xim-ctext` 0.3.0](crates/xim-ctext/PATCHES.md) | MIT | [`crates/xim-ctext/Cargo.toml`](crates/xim-ctext/Cargo.toml), [`crates/xim-ctext/LICENSE`](crates/xim-ctext/LICENSE) |

## Bundled Fonts, Themes, and Brand Assets

| Repository Path | Asset | License / Notice | Reference File |
| --- | --- | --- | --- |
| `assets/themes/` | Bundled `gpui-kit` theme presets | Apache-2.0 | [`assets/themes/LICENSE-APACHE-gpui-kit-themes`](assets/themes/LICENSE-APACHE-gpui-kit-themes) |
| `assets/fonts/` | Manrope font family | SIL OFL 1.1 | [`assets/fonts/OFL-Manrope.txt`](assets/fonts/OFL-Manrope.txt) |
| `assets/fonts/` | Noto Sans Mono font family (Regular and SemiBold subset) | SIL OFL 1.1 | [`assets/fonts/OFL-NotoSansMono.txt`](assets/fonts/OFL-NotoSansMono.txt) |
| `assets/brand/stores/` | Store, launcher, and emulator SVG marks (Simple Icons 16.38.1, plus marks from the projects themselves) | CC0 1.0, or each project's own licence as listed (marks remain trademarks of their owners) | [`assets/brand/stores/NOTICE.md`](assets/brand/stores/NOTICE.md) |
| `assets/brand/systems/` | Console and retro platform vector SVG logos (Wikimedia Commons and ScummVM) | Public Domain / CC0-1.0 / GPL-3.0-or-later (marks remain trademarks of their owners) | [`assets/brand/systems/NOTICE.md`](assets/brand/systems/NOTICE.md) |
| `assets/brand/consoles/` | Monochrome 24x24 console collection icons (`libretro/retroarch-assets` XMB monochrome, plus 4 matching original icons) | CC-BY-4.0 / GPL-3.0-or-later (hardware silhouettes remain trademarks of their owners) | [`assets/brand/consoles/NOTICE.md`](assets/brand/consoles/NOTICE.md) |
| `assets/brand/` | Irori logo marks and banners | Original project artwork | [`assets/brand/README.md`](assets/brand/README.md) |
| Packaging (`Flatpak`, `AppImage`, `macOS`, optional Windows download) | [aria2](https://github.com/aria2/aria2) (`aria2c` 1.37.0, opt-in BitTorrent engine) | GPL-2.0-or-later | Official upstream release tarball/binary |

## External Catalog Feeds

| Feature | Feed Source | Notes |
| --- | --- | --- |
| PC Recompilations (`Stores -> Recomp`) | [RecompLauncher](https://recomplauncher.com) (`pc-catalog.json`) | Supplies open PC recompilation catalog metadata (consoles, project links, artwork, and BYOD notes). Release archives download directly from each project's official GitHub releases. |

## Behavioral References

Irori also studies expected launcher, compatibility, and install-script behaviors from fellow open-source Linux gaming projects without copying their source code:

- [Bottles](https://github.com/bottlesdevs/Bottles) (GPL-3.0)
- [Heroic Games Launcher](https://github.com/Heroic-Games-Launcher/HeroicGamesLauncher) (GPL-3.0)
- [Heronite](https://github.com/RafaelGoulartB/Heronite) (GPL-3.0)
- [Lutris](https://github.com/lutris/lutris) (GPL-3.0)

## Trademark Notice

Steam, Steam Deck, Valve, Epic Games, GOG, Amazon Games, Prime Gaming, itch.io, Xbox, Microsoft Store, PlayStation, PlayStation Network, Sony, Nintendo, ZOOM Platform, Battle.net, EA, Ubisoft, Rockstar Games, RetroArch, Dolphin, Lutris, RomM, and all associated logos and marks belong to their respective owners. Names and marks appear in Irori solely to identify compatible stores, platforms, runtimes, and games owned by the user and do not imply affiliation, sponsorship, or endorsement.

# Runtime, GPU Controls, Store Integrations, Mods, and Backups

Platform-specific runtime mechanics for Wine/Proton/umu, GPU selection and hiding, Steam/itch.io/multi-account/Xbox/Playnite integrations, launch troubleshooting, mods, ReShade/RenoDX, storage cleanups, backups/sync, and Sunshine streaming. See [PLATFORMS.md](PLATFORMS.md) for OS paths, macOS layers, packaging, and Linux sandboxing.

## Wine, Proton, and GPU controls

The Wine manager installs the Wine and Proton builds it downloads into `<data>/tools/wine`
and `<data>/tools/proton`, or into `wine` and `proton` folders inside the folder set in
`iroriCompatToolsPath`; "Install Proton downloads into Steam" still sends Proton to Steam's
`compatibilitytools.d`. For `-latest` Proton builds, Irori rewrites `compatibilitytool.vdf`
to keep the stable `<type>-latest` name so Steam games pinned to it keep their selection
across updates and rollbacks. Builds stay where they were installed when the folder changes,
and Irori reads both places.

With that setting on, builds already in Irori's own folder are registered with Steam too:
`compatibilitytools.d/irori-<build>` holds only a `compatibilitytool.vdf` whose
`install_path` points at the build, and a marker file. Registrations follow the builds
(at start, after installs and removals, and when the setting changes), all of them leave
when it is turned off, and only marked folders are ever touched. A Flatpak or Snap Steam
can't read Irori's folders, so nothing is registered there.

Proton-CachyOS and Proton-Wineland publish an x86-64-v3 build (AVX2 and the rest of
that level) beside the baseline one. `iroriProtonCpuLevel` (`auto`, `baseline`, `v3`)
picks which one installs and updates; `auto` takes v3 when the processor runs it.

Wine and Proton builds are also found in every native, Flatpak or Snap Steam that lists
its libraries (Valve's Proton in each of their libraries when shown), in each Steam's
`compatibilitytools.d`, and in the folders `STEAM_EXTRA_COMPAT_TOOLS_PATHS` names
(colon-separated; a folder of tools or one tool), as NixOS packages them. A Wine or Proton update is dropped as soon as its build is
on the computer, wherever it came from (the Wine manager, ProtonUp-Qt, Steam).

The Steam Linux Runtime (`steamRuntime`, run through umu) can be set in the game defaults
as well as per game. A default reaches every native Linux build except the ROM library's,
whose emulators are this computer's programs; a ROM's own choice still applies.

A store game's Windows build starts without Wine when its program (the game's own
program setting, else the store's) is one of this system's, by its first bytes: ELF on
Linux, Mach-O or an app bundle on macOS, a `#!` script on either. That covers native
replacements put in the game folder (OpenJK, fallout2-ce). "Don't use Wine"
(`iroriNoWine`, per game, Wine & Proton section) does the same for a program Irori can't
recognise and hides the Wine fields; a Windows program is never started that way. Cloud
saves keep their Windows paths. An AppImage program gets `APPIMAGE_EXTRACT_AND_RUN=1`
where FUSE can't mount it (inside Irori's Flatpak, or without `/dev/fuse` and
`fusermount`), unless the game's variables set it.

On Linux, games start with room for 10 GiB of shader cache (`iroriShaderCacheSize`, per
game or as a default; 0 keeps the drivers' limits): `__GL_SHADER_DISK_CACHE_SIZE` for
NVIDIA and `MESA_SHADER_CACHE_MAX_SIZE` for Mesa. A value already set in Irori's own
environment or in the game's variables wins.

The Graphics settings of a game are Linux only; on macOS and Windows they show why.
Variables a game's own settings set always win over them; the host environment's
don't, since these are chosen per game.

On Windows the graphics card chooser is replaced by Windows' own **graphics
preference** (`iroriWindowsGpu`: not set, `auto` "Let Windows decide", `powerSaving`,
`highPerformance`), the value Settings › System › Display › Graphics keeps under
`HKCU\Software\Microsoft\DirectX\UserGpuPreferences`, named after the program's full
path (`GpuPreference=2;`). Irori writes it when the game starts, for the `.exe` the
launch command starts inside the install folder (never a store client or a wrapper
outside it), because only the launch says which program that is; it stays afterwards,
so starting the program another way gets the same card. Irori changes only the
`GpuPreference` pair and keeps the others Windows put there (`SwapEffectUpgradeEnable`,
`AutoHDREnable`…). What was there before is noted in `<state>/gpu-preferences.json`:
clearing the setting (or uninstalling the game) puts it back at once, removing the value
when Irori created it, and a choice the user changed in Windows meanwhile is left as it
is. A game that starts through a launcher that hands over to another program gets the
preference on the program Irori starts only. Steam and the third-party launchers start
their own games, so their games don't show it.

For a game that still picks the wrong card, its settings can **hide a graphics card**
(`iroriHideGpu`, one game at a time; Windows only). Windows has no per-program way to
hide one, so Irori disables the card while the game runs and enables it again when the
session ends, when the launch fails or is cancelled, and when Irori itself goes away.
Disabling a device needs an administrator: at each launch Windows' own permission prompt
starts `irori --gpu-helper …` elevated, which disables the card (`CM_Disable_DevNode`,
never persistently: a restart always brings it back), waits on two named events and on
Irori's process, and enables the card again. Nothing is installed and no password is
kept. The list offers only cards that may go: never one showing a display (matched with
`EnumDisplayDevicesW`'s hardware ids, so identical twin cards both count as showing it),
never when Windows can't say which cards show displays, never the last enabled card, and
never a card the user disabled. Every card is written to `<state>/gpu-hidden.json` before
it is disabled; should the helper be killed too, the next start enables what is still
disabled (asking for permission again) or says which card to enable in Device Manager.
The game's log says what was hidden, or why not. Declining the prompt starts the game
with every card.

- **Graphics card** (`iroriGpu`, a PCI address): cards come from `/sys/class/drm`,
  named from `pci.ids`. A Mesa card gets `DRI_PRIME=pci-…` and
  `MESA_VK_DEVICE_SELECT=<vendor>:<device>!` (left out when two cards are the same
  model), which also hides the other cards from DXVK; with an NVIDIA card present,
  `__VK_LAYER_NV_optimus=non_NVIDIA_only`. An NVIDIA card that doesn't drive the desktop
  gets PRIME render offload (`__NV_PRIME_RENDER_OFFLOAD`, `__VK_LAYER_NV_optimus=NVIDIA_only`,
  `__GLX_VENDOR_LIBRARY_NAME=nvidia`). A chosen card replaces "Use the discrete GPU".
- **NVIDIA Smooth Motion** (`iroriSmoothMotion`): `NVPRESENT_ENABLE_SMOOTH_MOTION=1`.
  Needs a GeForce RTX 40 series card or newer and a driver with the `VK_LAYER_NV_present`
  layer (575 and later).
- **NVIDIA Reflex in Vulkan games** (`iroriNvidiaReflex`): `DXVK_NVAPI_VKREFLEX=1` for
  Wine and Proton games while DXVK-NVAPI is on. DirectX 11 and 12 games get Reflex from
  DXVK and VKD3D-Proton without it.
- **Lossless Scaling frame generation** (`iroriLsfg`): needs lsfg-vk 2
  (`VkLayer_LSFGVK_frame_generation.json` in a Vulkan implicit layer folder) and
  Lossless Scaling in a Steam library (`lsfg-vk.dll` from its "lsfg-vk" branch, or
  `Lossless.dll`). Irori passes the game's choice as an environment profile
  (`LSFGVK_ENV=1`, `LSFGVK_MULTIPLIER`, `LSFGVK_FLOW_SCALE`, `LSFGVK_PERFORMANCE_MODE`,
  `LSFGVK_DLL_PATH`) and never writes lsfg-vk's configuration file. Its layer
  (`iroriLsfg.layer`, `lsfg-vk` when missing) can instead be **MAKO** Renderer, lsfg-vk's
  descendant with a model of its own (no Lossless Scaling needed): Irori finds its
  `mako-launch` (or MAKO Decky's `mako-run`) on `PATH` or in `~/.local/bin`, starts the
  game through it (after the user's wrappers, before MangoHud) and passes `MAKO_ENV=1`,
  `MAKO_MULTIPLIER` (2 to 5), `MAKO_FLOW_SCALE` and, for performance mode,
  `MAKO_FG_MODE=performance` and `MAKO_PERFORMANCE_MODE=1`. MAKO's `conf.toml` stays the
  user's; Irori installs neither layer.
- **NTSync** (`iroriNtsync`, on by default, Wine & Proton section): off sets
  `PROTON_NO_NTSYNC=1`, which Proton-GE, Proton-CachyOS and Proton-Wineland read; on, plain
  Wine builds get `WINENTSYNC=1`. Upstream Wine 11 uses `/dev/ntsync` whenever it exists.

## Store and launcher integrations

The Steam library scans that Steam folder and every library in its
`steamapps/libraryfolders.vdf` for `appmanifest_*.acf` files, skipping Proton, the
Steam Linux Runtime and other tools, and watches those `steamapps` folders so installs
and removals made in Steam show at once. Art comes from Steam's own cache
(`appcache/librarycache/<id>`, where newer apps keep each image in a hashed subfolder),
else from the store (`IStoreBrowseService/GetItems`), else from the fixed CDN paths that
only older apps have.

Logging in to Steam is optional (Accounts › Steam). Irori draws Steam's own login: a QR
code for the Steam Mobile app, or the account name and password followed by Steam Guard.
The password goes to Steam only; Irori keeps the account's refresh token (about 200
days) in `<config>/stores/steam/session.json`, stored like every login (below), and renews
the access token itself. With an account, the library adds every game it owns and the games
its Steam Family shares (`library.json` in Steam's cache folder keeps them for offline
starts); Install hands those to Steam (`steam://install/<id>`), as Verify files and
Uninstall do (`steam://validate`, `steam://uninstall`).

Without a login, Accounts › Steam (and a suggestion in the library, the command palette)
can read the whole library from the running Steam client instead. Irori explains first, then
creates an empty `.cef-enable-remote-debugging` in Steam's folder (`~/.steam/steam`, Flatpak
Steam's own folder, `C:\Program Files (x86)\Steam`; on macOS
`~/Library/Application Support/Steam/Steam.AppBundle/Steam/Contents/MacOS`). Steam reads the
file when it starts and then serves Chromium's remote debugging on `127.0.0.1` (port 8080,
or whatever `--remote-debugging-port=` its `steamwebhelper` was given); Irori asks before
restarting Steam, and never restarts it in Game Mode. While the port is open any program on
the computer can control the Steam client, so by default Irori reads once and removes the
file again (the port closes at Steam's next start); "Keep it on" leaves it and re-reads on
library refreshes. A file another program created (Decky Loader) is left alone. The games
read are kept in `client-games.json` in Steam's cache folder and never leave the computer.
The read also gives when each game was last played, installed or bought (its purchase only
when owned), which the Recent activity sort uses first, and each owned game's purchase time,
used as its "date added" (without it, the date added is when Irori first saw the game).
Millennium can open the port itself on another port, or keep it closed; Irori reads the port
from the web helper's command line and says so when it finds none.

Playing opens `steam://rungameid/<id>` through `xdg-open`, `open` or the Windows URL
handler, so Steam applies its own Proton version, launch options and overlay. A game's
launch options in Irori (its menu, `launcherArgs`) are passed with
`steam -applaunch <id> <args>` (`flatpak run com.valvesoftware.Steam` for Flatpak Steam),
or with `steam://run/<id>//<args>/` when Steam's program isn't found, where Steam asks
the user to confirm them. The opener exits at once, so the session follows the game
itself: on Linux Steam's per-game reaper (`reaper SteamLaunch AppId=<id>`), on every
system the processes running from the game's folder, and the manifest's running,
updating and validating flags while Steam prepares the launch. Found processes are
checked again directly every 3 seconds instead of scanning every process. Stop ends
the reaper and the game's processes, never the Steam client. Playtime is the larger of
the minutes Steam keeps in `userdata/<user>/config/localconfig.vdf` (the logged-in
account's own folder when there is one) and the account's own total. Last played is
the latest of that file's `LastPlayed` (for games it records playtime for), the
account's and the client read's, and Irori's own last session. Every `LastPlayed` in the
file, including those an install or first launch set, also counts as the game's activity
for the Recent activity sort. The Web API has no purchase time, so a game a signed-in
account's refresh finds newly owned counts as activity from that refresh (the first fetch
after signing in counts none).

On Linux a Steam game's settings (Wine & Proton) choose the compatibility tool Steam runs
it with, next to its ProtonDB rating: Steam's default, Valve's Proton builds installed in
any Steam library, or the tools in `compatibilitytools.d` (Steam's own folder, plus
`/usr/share/steam`, `/usr/local/share/steam` and `STEAM_EXTRA_COMPAT_TOOLS_PATHS` for a
native Steam; Flatpak Steam sees only its own). Proton builds from the Wine manager are
among them when "Install Proton downloads into Steam" is on. The choice is the game's
entry of `CompatToolMapping` in `<steam>/config/config.vdf`; Irori changes that entry
only, keeps the previous file as `config.vdf.irori-backup` and replaces the file
atomically. Steam rewrites the file when it exits, so Irori writes only while Steam is
closed and otherwise asks to close it first (`steam -shutdown`); in Steam's Game Mode it
can't, and the choice stays with the game's properties in Steam. The choice opens from
the game menu ("Steam Play…"), the command palette and the game page's Settings button.
A Steam game's settings list only what Irori still does around Steam's launch: the
launch arguments, scripts, programs started alongside, the replay buffer, Sunshine, save
backups and art.

itch.io (turned on in Settings › General › Integrations, or from its account card)
signs in with an API key from `https://itch.io/user/settings/api-keys`, kept owner-only
in the store's config folder. Installs download the upload that fits the platform into
`<install folder>/.itch-download/<game id>/` (resumable), then unpack zip and tar
archives (gzip, xz, bzip2) into the game folder; other single files such as AppImages
or portable `.exe` files are copied as they are, and disk images, 7-Zip and RAR files
are refused. Updates unpack next to the game and swap folders, so a failed update leaves
the old files in place. The program to start comes from the game's `.itch.toml` when it
has one, else from a search of the folder.

Epic Games, GOG, Amazon Games, ZOOM Platform and itch.io take several accounts each.
The first account keeps the store's usual folders (`stores/<store>` under the config
and cache roots), exactly as a single login always has. Each further account gets
`stores/<store>/accounts/<n>/` for its login and installs and `accounts/<store>/<n>/`
under the cache root; `stores/<store>/accounts.json` remembers which account each
folder holds. A game installed with one account belongs to it: updates, repairs, cloud
saves and launches use that account. For a game several accounts own, the install
sheet asks which account installs it (the first one listed by default), and the
library's account switcher shows one account's games while its store is shown. GOG's Galaxy service listens on one port, so while a game of one
GOG account runs, a game of another GOG account started alongside it gets no Galaxy
achievements. Galaxy's in-game overlay isn't available in Irori.

On Linux a Steam game's menu offers Protontricks once Steam has made its Proton prefix
(`steamapps/compatdata/<id>/pfx`). Irori runs `protontricks` from `PATH`, or the Flathub
app `com.github.Matoking.protontricks`, with `STEAM_DIR` set to the Steam folder it reads.
protontricks only knows Steam app IDs, so games Irori runs itself keep using winetricks.

### Playnite import (Windows)

Settings → Advanced → "Import from Playnite" (shown when Playnite is installed) and
`irori import-playnite` read Playnite's library: the Playnite its `playnite://` link
opens, installed or portable, with the library folder its `config.json` names.
Playnite keeps its library open for itself while it runs, so close it first; Irori
only reads it. Installed games become added games that Playnite starts
(`playnite://playnite/start/<id>`); their sessions and the Stop button follow the
processes running from the game's folder (an emulated game's ROM folder), as the Xbox
app's games do. Games of Steam, Epic Games, GOG, Amazon Games, itch.io, the Xbox app,
Battle.net, the EA app, Ubisoft Connect and Rockstar are matched to Irori's own
listing instead, so their playtime, favourites and categories join the game Irori
already has. Removing an imported game from Irori leaves its files: Playnite
installed them.

### Launch troubleshooting

When a game closes right after starting, or on "Troubleshoot launch" (game menu,
command palette, Ctrl+Shift+T on its page), Irori lists what it found about the last
run, each cause with the log lines showing it, and offers fixes. Games through Wine
or Proton run with `WINEDEBUG=-all,err+module,err+mscoree` unless the game's
variables or Irori's environment set `WINEDEBUG` or verbose logs are on, so a
missing DLL is named in the log even under Proton (whose own default is `-all`).

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Missing DLLs (log and the program's imports) | Installs `vcrun2022`, `d3dcompiler_47`, `dotnet48`… with winetricks (umu's when umu runs the game; protontricks for Steam's own prefixes), then starts again | Same, with winetricks | Not offered: no Wine |
| Anticheat entry | Explains a denied or broken anticheat; offers the EAC/BattlEye runtimes | Explains it | — |
| `vm.max_map_count` | Below 1048576: explains it and copies the `sysctl` commands. Irori never runs `sudo` | — | — |

A fix tried this session is listed after the others.

### Microsoft Store and PC Game Pass (Linux)

The Xbox store (`iroriXbox`, Settings → General → Integrations) is Linux only: Windows
has the Xbox app, which "Other launchers" lists, and macOS has no runtime for GDK games.

- **Files.** `<config>/stores/xbox/credentials.json` holds the device registration and
  the Microsoft account tokens (through `irori_secrets`); `installed.json` the installed
  games; `licenses/` the device-bound offline licences. The library is cached in
  `<cache>/stores/xbox/library.json`. A game folder keeps its package metadata in
  `.irori-xbox.msixvc`, download checkpoints in `.irori-xbox-journal.jsonl`, an update
  in progress in `.irori-xbox-update/` and `.irori-xbox-update-incomplete` until it
  finishes. A folder Nexus Launcher installed (`.xodus-streaming.msixvc`) can be imported.
- **Runtime.** Games need Proton with `xgameruntime.dll`: the Wine manager's Nexus Runtime
  tab downloads the open-source Nexus Runtime build from
  `github.com/domsvoboda/nexus-runtime` (SHA-512 checked). It runs on the host, never under
  umu, through `proton waitforexitandrun` with `UMU_ID` set and `UMU_USE_STEAM=0`.
  Before each start the runtime's `libnghttp2.dll` (`files/lib/wine/x86_64-windows`) is
  copied into the prefix's `pfx/drive_c/windows/system32`, since its WinHTTP loads it from
  there only (games such as Crimson Desert need HTTP/2), checked against the SHA-256 in
  `XODUS_NEXUS_PATCH.json` when listed; a different file there is kept as
  `libnghttp2.dll.irori-backup`, and the game gets `libnghttp2=n` in `WINEDLLOVERRIDES`.
- **Launch view.** Executables stay encrypted on disk. Each session decrypts them into a
  folder only the user can open (`.irori-xbox-launch-*` beside the game, else in `/tmp`)
  with links to everything else; it is removed when the game exits, and leftovers from a
  crash at the next start.
- **Account service.** Each session runs the service `xgameruntime.dll` talks to inside
  Irori: a Unix socket in a private folder under `<cache>/stores/xbox/service` and a
  keyed loopback port (`XODUS_SOCKET`, `XODUS_BRIDGE_PORT`, `XODUS_BRIDGE_KEY`).
- **Device registration** sends hardware identifiers as Windows does. Irori reads the
  SMBIOS table only when the user may (it never asks for a password); otherwise those
  fields are sent as unavailable.
- **Sign-in** needs the sign-in window (`irori-sign-in`, WebKitGTK 4.1): Microsoft's page
  only works inside its host bridge, so there is no browser fallback.
- **Game language.** A game's "Game language" setting sets the package language and the
  Windows and Unix locale of its session; empty, only the package's resources follow
  Irori's language.
- **Offline play.** Accounts → Xbox → "Offline play" makes this computer the account's
  offline PC (Microsoft allows one, and a few changes a year), so licensed games start
  without a connection.

## Mods, graphics mods, storage, and backups

### Mods

A game's mods sit in `<data>/mods/<runner>/<app>/` and go into the game only
while it runs from Irori:

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| How mods are applied | Overlay with `fuse-overlayfs` when installed (the game folder is never written), else links | Hard links, else symbolic links, else copies | Hard links, else copies (symbolic links need administrator rights or developer mode) |
| `nxm://` links (Nexus Mods "Mod manager download") | On request: `irori-nxm.desktop` in the user's applications folder and `xdg-mime default` | Not available (link handlers come from the app bundle); Premium members install from the mod's page | On request: `HKCU\Software\Classes\nxm` |
| rar archives | `unrar`, `7z` or `bsdtar` on `PATH` | Same | Same, or 7-Zip in Program Files |

Kernel overlayfs is not used: an unprivileged user may mount it only in a user
and mount namespace of its own, which only the processes inside see, and
Steam's runtime container, Proton and Wine's server would all have to start
inside it as a remapped root. Links are recorded in `deployment.json` before
any file is touched, and a game file a mod replaces is renamed beside itself
(`<name>.irori-original`), so a crash at any point is undone exactly when
Irori next starts.

### ReShade

A Windows game Irori installed can get ReShade from its settings (Tools →
ReShade). Irori reads the game program's imports to pick the DLL, as
ReShade's installer does (`dxgi.dll` for Direct3D 10/11/12, `d3d9.dll`,
`opengl32.dll`), follows ReShade's `Compatibility.ini` (refusing games it
marks banned) and asks first when AreWeAntiCheatYet lists anticheat for the
game. Downloads come from reshade.me (the DLLs inside the setup program),
crosire/reshade-shaders (`slim`) and, under Wine, Mozilla's copy of
`d3dcompiler_47.dll`; they are cached in `<cache>/reshade`. Every file written
is recorded with its hash in `<data>/reshade/<runner>/<app>.json`.

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Loading the DLL | `WINEDLLOVERRIDES` gets `<dll>=n,b` (and `d3dcompiler_47=n,b`) at launch, merged with the user's | Same, with Wine, CrossOver or Game Porting Toolkit | Windows loads it from the game folder; nothing to set |
| `d3dcompiler_47.dll` | Installed beside ReShade unless the game ships one | Same | Not needed (part of Windows) |

Turning ReShade off renames its DLL to `<dll>.irori-disabled`. Removing it
deletes only the files Irori wrote that are unchanged, so `ReShade.ini`
(which ReShade rewrites), presets and edited shaders stay. Vulkan games (which
need ReShade's layer registered), Direct3D 8 and DirectDraw games are not
supported, and neither are games other launchers manage (Steam, third-party
launchers).

### RenoDX HDR mods

Below ReShade (game settings → Tools → RenoDX HDR), a
Windows game Irori installed can get a RenoDX HDR mod: a ReShade add-on
(`renodx-<game>.addon64`, or `.addon32` for 32-bit games) that ReShade's build with
add-on support loads from its folder. Irori offers the mods of RenoDX's official
rolling release on GitHub (clshortfuse/renodx, `snapshot`): its own catalog
(`games-index.json`) names each mod's game, aliases and files, and GitHub's listing of
the release gives each file's SHA-256 and build date. The game's mod is preselected
when the catalog names its title or program; any other can be picked, or a mod file
the user downloaded (for mods RenoDX's wiki links on other sites) chosen instead.
Lists are cached a day in `<cache>/reshade/renodx`; an install asks again, checks the
file against the release's digest and the game's architecture, and caches it by
digest. Nothing is bundled.

Installing replaces a standard ReShade with its build with add-on support
(`ReShade_Setup_<version>_Addon.exe` from reshade.me, the same version), or installs
it, then writes the add-on beside ReShade, recorded in
`<data>/reshade/renodx/<runner>/<app>.json`. It is refused when ReShade's list bans
the game, when a file of the same name that Irori didn't write is there, and when
another RenoDX add-on is in the folder; Irori asks first when the game has anticheat
(the add-on build is meant for single-player games). Turning RenoDX off renames the
add-on to `<file>.irori-disabled`; removing it deletes the file if unchanged and
keeps ReShade; removing ReShade removes RenoDX too. Update appears when RenoDX
rebuilt the installed mod.

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| HDR output | Only when the display, the session (an HDR-capable compositor or gamescope) and the Wine build pass HDR through, e.g. `DXVK_HDR=1` for DXVK; Irori sets nothing and the panel says so | Same note; Wine on macOS rarely passes HDR through | Windows HDR on |

### Storage

Settings → Storage (`irori://settings/storage`) groups what Irori measures by the disk
holding it: on Linux and macOS the deepest mount point a folder's real path (links
followed) starts with, so a games folder linked to another disk counts there; on Windows
the drive letter. Steam's and the third-party launchers' games are measured and shown
too, though Irori never removes them. Sizes are the files' lengths, measured on a
background thread and cached in `<cache>/storage.json` by folder and modified time for
up to a week; Rescan measures everything again.

Cleanups delete only what the rebuilt report offers at that moment, each item through
`fs_guard::ensure_deletable`:

| Cleanup | What goes | Never touched |
| --- | --- | --- |
| Download leftovers | `.irori-part` files in installed games with no download queued, folders in the games folder holding only an unfinished install (none while any download is queued), launcher installers in the Launchers cache | Folders without partial files, anything outside the games folder |
| Unused Wine prefixes | Prefixes (`system.reg`, or `pfx/system.reg` for Proton) in the prefix folder that no installed game, no launcher setup and the defaults' prefix use | Custom prefixes elsewhere, the prefix folder itself; none is chosen until the user ticks it |
| Old Wine and Proton builds | Builds Irori downloaded that no installed game, the defaults or a launcher uses, removed through the Wine manager's own removal; the newest of each kind stays | System Wine, Steam's Proton, Lutris and Bottles builds, CrossOver |
| Artwork and store caches | `<cache>/images/thumbs` (resized thumbnails), `<cache>/images/orig` (downloaded covers, backdrops, and logos), and `<cache>/stores` (store catalogs, sparing `launchers/installers`); clearing originals or store catalogs refreshes library metadata | Installed games, connected accounts, saves, settings, and launcher installers |
| Logs | Everything under the logs folder except the current `irori.log` | On Windows a log a running game holds open is skipped and goes next time |

### Backups and sync

Settings › Backup and sync backs up on its own, daily or weekly (weekly unless changed),
and before a new version of Irori first runs. Backups are the same JSON files as one saved
by hand, named `irori-backup-<date>-<time>.json` (`…-before-<version>.json` before an
update), in `<data>/backups` or a folder the user picks; the newest few are kept (10
unless changed, and three made before updates), files saved by hand are never removed.
With "Downloaded game art" on, the art cache is copied into a `.art` folder beside the
backup. A chosen folder that isn't there (an unplugged drive, a share that isn't
mounted) fails the backup instead of being created. `state/backups.json` keeps the last
result and the version that ran last. Store sign-ins never go in, nor do the backup and
sync settings, which belong to each computer.

A backup records where the computer that made it kept its home folder and Irori's
folders, and where store games were installed. Restored on another computer, another
user, another system, or between the Flatpak (`~/.var/app/…`) and a native install, its
paths are moved to this computer's; a path that can only belong to another system (a drive
letter on Linux and macOS, `/home/…` on Windows) is left out so the default applies. The
restore panel checks install folders, prefixes and Wine builds here first and lets the user
locate a moved folder, which moves everything beside it too; installed games found again
are attached to their stores.

Sync shares favourites, hidden games, ratings, play statuses, categories, custom titles
and web art, yearly goals, playtime and the play history between computers. Each
computer writes one file, `Irori sync/<device id>.json`, into a folder another program
keeps in sync (Syncthing, Dropbox, Nextcloud, OneDrive, a network share), or into a
WebDAV folder directly. Install folders, per-game and app settings, art from local files,
recently played and store sign-ins stay on each computer. The WebDAV login is kept like
the store logins (see [Saved logins](PLATFORMS.md#saved-logins)) in `<config>/sync/webdav.json`;
`state/sync.json` keeps the device id and what was last synced. How values merge is
described in `crates/services/src/sync/merge.rs`.

## Streaming with Sunshine

Irori finds Sunshine by its configuration folder: `~/.config/sunshine` on Linux and
macOS (`$XDG_CONFIG_HOME/sunshine` when set), the Flatpak's
`~/.var/app/dev.lizardbyte.app.Sunshine/config/sunshine`, and
`%ProgramFiles%\Sunshine\config` on Windows; Apollo, Sunshine's fork, keeps
`%ProgramFiles%\Apollo\config` on Windows and Sunshine's folder elsewhere. Irori tells the
two apart by their web API. Its web UI listens on `sunshine.conf`'s
`port` plus one (47990 by default); `iroriSunshine.port` overrides it. Irori talks to it on
`127.0.0.1` only.

Sunshine follows the whole process group (on Windows, the job object) of the command it
starts and ends it when the stream quits. `irori --launch … --wait` hands the game to the
running Irori and waits; when no Irori runs it starts one with `--minimized` in a process
group of its own and, on Windows, with `CREATE_BREAKAWAY_FROM_JOB`, so ending the stream
doesn't end Irori. Where a job forbids leaving it, that Irori ends with the stream. An
AppImage gives Sunshine `$APPIMAGE`, not its temporary mount.

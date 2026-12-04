# Desktop platform support

Irori separates the operating system running the launcher from the platform of
each installed game. A Windows build needs Wine on Linux/macOS and runs directly
on Windows. Native macOS, Linux, and browser builds bypass Wine. A build for a
different native OS is rejected before launch.

| Host | Native game builds | Windows game builds | Runtime manager |
| --- | --- | --- | --- |
| Linux x86-64 | Linux, browser | Wine / Proton / umu | GE-Proton, CachyOS, Wineland, DW-Proton, UMU-Proton, Proton-EM, Proton-Sarek, Wine-GE, Kron4ek |
| Linux arm64 | Linux, browser | Wine / Proton / umu | The arm64 builds of GE-Proton and CachyOS |
| macOS Intel | macOS, browser | macOS Wine / CrossOver | Sikarugir, Wine-Crossover, Wine-Staging-macOS |
| macOS Apple silicon | macOS, browser | macOS Wine / CrossOver / Whisky / GPTK | Game-Porting-Toolkit, Sikarugir, Wine-Crossover, Wine-Staging-macOS |
| Windows x64 | Windows, browser | Native execution | No Wine download required |
| Windows arm64 | Windows, browser | Native execution (x64 games through Windows' own emulation) | No Wine download required |

The GPTK tab is shown on macOS, but its builds are compatible only with Apple
silicon on macOS 14 or later. Intel Wine on Apple silicon requires Rosetta 2;
Irori checks it before initializing a prefix. Native Mac games built only for
Intel (their program's Mach-O header has no arm64 slice) start through
`arch -x86_64`, since an Intel-only program spawned from Irori's arm64 process
hangs; a game's Launch › "Run with Rosetta" does the same for a universal
program. When Rosetta is missing, the launch asks to install it and, after the
user agrees (which accepts Apple's licence for it), runs
`softwareupdate --install-rosetta --agree-to-license` and starts the game.
Runtime availability does not guarantee game compatibility. DRM, anticheat,
graphics APIs, CPU instructions, and the selected runtime still matter.

Related platform guides split out for focused lookup:

- [DESKTOP_THEMING.md](DESKTOP_THEMING.md): window translucency, Omarchy, COSMIC, KDE Plasma, wallpaper colours, appearance files, accent colours, and text scaling.
- [OVERLAY_AND_CAPTURE.md](OVERLAY_AND_CAPTURE.md): screenshots, trailers, replay buffer, clip/screenshot hotkeys, in-game overlay, achievement popups, and MangoHud.
- [RUNTIME_AND_STORES.md](RUNTIME_AND_STORES.md): Wine/Proton/umu paths, Linux/Windows GPU preferences and hiding, Steam/itch.io/multi-account/Xbox/Playnite behavior, launch troubleshooting, mods, ReShade/RenoDX, storage, backups/sync, and Sunshine.

## macOS compatibility layers

The manager downloads four macOS source families:

- [Game Porting Toolkit](https://github.com/Gcenx/game-porting-toolkit/releases).
- [Sikarugir](https://github.com/Sikarugir-App/Engines/releases/tag/v1.0) (`WS12` Wine engines listed in `EngineList.txt`; legacy `WS11` engines are filtered out). Installing a Sikarugir engine on macOS also caches the required support dylibs and `GStreamer.framework` from [Sikarugir Template](https://github.com/Sikarugir-App/Template/releases/tag/v1.0) under `<tools>/sikarugir-template`, wires `DYLD_FALLBACK_LIBRARY_PATH` (and `GST_PLUGIN_PATH`) for `wine` and `wineserver`, and sets `SikarugirAppWine11=1` automatically when `ntdll.so` requires it.
- [Wine-Crossover](https://github.com/Heroic-Games-Launcher/wine-crossover/releases).
- [Wine-Staging-macOS](https://github.com/Gcenx/macOS_Wine_builds/releases) (`macos-x64` and legacy `osx64` builds).

Extracted macOS runtimes have `com.apple.quarantine` cleared with `/usr/bin/xattr` and any unsigned Mach-O binaries or shared libraries ad-hoc signed with `/usr/bin/codesign` while leaving validly signed binaries untouched.

Wine-Crossover is a downloadable Wine distribution. It is distinct from the
commercial CrossOver application and does not create CrossOver bottles.

Discovery includes Irori/Heroic downloads, Wine app bundles, Homebrew paths
(Apple silicon's `/opt/homebrew` and Intel's `/usr/local`, named apart),
CrossOver and CrossOver Preview in `/Applications` and `~/Applications`,
Whisky's Wine installation, and the engines of Sikarugir, Kegworks and Wineskin
wrappers in `~/Applications/<maker>` and `/Applications/<maker>` (listed as
`<wrapper> (<maker>)`; `SharedSupport/wine`, else the older
`Frameworks/wswine.bundle`, `wine64` or only `wine`). A wrapper's own prefix
stays its own. A `…-latest` build from the manager shows the version its bundle
holds (`Wine-Crossover-latest (23.7.1)`). Custom paths may point to a runtime
executable.
CrossOver uses the bottle named in a game's Wine settings ("CrossOver bottle"),
located in the folder CrossOver's own preferences name (`BottleDir` in
`~/Library/Preferences/com.codeweavers.CrossOver.plist`), else
`~/Library/Application Support/CrossOver/Bottles`, unless General › Folders ›
"CrossOver bottles folder" points elsewhere. Create the bottle in CrossOver first. Irori uses
`CX_BOTTLE` and `CX_BOTTLE_PATH`, including for setup and wineserver commands, and
does not initialize an external bottle. Uninstall refuses to delete a shared CrossOver bottle; keep the prefix and manage it in CrossOver. Whisky uses its runtime with an Irori
prefix; existing Whisky bottles are not imported automatically.

Winetricks runs with the Homebrew (`/opt/homebrew/bin`, `/usr/local/bin`) and
MacPorts (`/opt/local/bin`) folders added to `PATH`, which an app started from
Finder doesn't get; Homebrew's 7-Zip is `7zz`, so a `7z` link to it is made in
`<data>/tools/winetricks-bin` when no `7z` is there.

After a Mac account is renamed, saved paths under the old `/Users/<old>` home
(settings, install records, library data: whatever Irori reads through its JSON
store) read as the current home when that old home no longer exists, and the
next save keeps them. Other users' homes, `/Users/Shared` and other disks are
left alone (`irori_core::home_rename`, turned on by `main.rs` only).

DXMT (a game's Wine › Graphics translation, `iroriUseDxmt` and `iroriDxmtVersion`)
downloads [`3Shain/dxmt`](https://github.com/3Shain/dxmt/releases) `-builtin`
tarballs (`x86_64-unix/winemetal.so`, `x86_64-windows/*.dll`, and
`i386-windows/*.dll`) into `<tools>/dxmt` and wires them into compatible macOS
Wine builds through `WINEDLLPATH_DXMT` and builtin (`=b`) `WINEDLLOVERRIDES`
without modifying files inside the prefix (Sikarugir engines already ship the
builtin stub names in `system32`/`syswow64`, and `WINEDLLPATH_DXMT` resolves
DXMT's PE DLLs and `winemetal.so` directly from `<tools>/dxmt/<version>/`;
turning DXMT off stops setting `WINEDLLPATH_DXMT`). Before enabling DXMT, Irori
checks that the selected Wine build's `ntdll.so` reads `WINEDLLPATH_DXMT` ahead
of Wine's own builtin directory (as Sikarugir `WS12` engines do); builds that
read upstream `WINEDLLPATH` (such as Wine-Staging-macOS and Wine-Crossover
23.7.1, where Wine's own `dll_dir` takes precedence over `WINEDLLPATH`),
CrossOver bottles, and D3DMetal builds (Game Porting Toolkit, Whisky) are
skipped with a status message explaining why. Stale native DXVK entries for
DXMT's DLLs are overridden to builtin (`=b`). When `iroriMetalFxDlss` is also
enabled on a DXMT-active launch, MetalFX picks up DXMT's `nvngx.dll` and
`nvapi64.dll`, sets `DXMT_ENABLE_NVEXT=1`, and uses `=n,b` overrides so Wine
loads DXMT's builtin-marked NVIDIA extension DLLs.

DLSS through MetalFX (a game's Wine › Display, `iroriMetalFxDlss`) works with
builds that ship the translation: D3DMetal 3's `nvngx-on-metalfx.dll` (Game
Porting Toolkit 3, recent CrossOver) or DXMT's `nvngx.dll` beside
`winemetal.dll`. Before launch Irori copies the build's NGX DLL (as `nvngx.dll`
and `_nvngx.dll`) and `nvapi64.dll` into the prefix's `system32` (a file there
before is set aside), sets `HKLM\Software\NVIDIA Corporation\Global\NGXCore\FullPath`,
prefers those copies in `WINEDLLOVERRIDES` and sets `D3DM_ENABLE_METALFX=1` or
`DXMT_ENABLE_NVEXT=1`. What it wrote is recorded in the prefix
(`.irori-metalfx.json`); turning the setting off, or a build without the
translation (which the game's log and status then name), takes exactly that
back out. The build itself is never changed.

macOS settings include Msync, Metal HUD, Rosetta AVX advertisement and Retina mode.
Retina mode sets `HKCU\Software\Wine\Mac Driver\RetinaMode` in the prefix before
launch, only when it differs from what `user.reg` already holds, so Wine, CrossOver
and Game Porting Toolkit render at the display's full resolution. In-game stats
sets `MTL_HUD_ENABLED` and `MTL_HUD_ALIGNMENT` on macOS for both native and Wine
games, writes managed MangoHud configs and preset files (`<scope>.conf` and `<scope>_presets.conf`)
under Irori's data directory on Linux without touching `~/.config/MangoHud/MangoHud.conf`
or `~/.config/MangoHud/presets.conf`, passes both `MANGOHUD_CONFIGFILE` and `MANGOHUD_PRESETSFILE`
so `toggle_preset` (default `Shift_R+F10`) cycles Irori's own presets in-game, applies automatically
to Irori-launched stores and third-party launchers (Battle.net, EA app, Ubisoft Connect, Rockstar),
provides copyable Launch Options for Steam games, and is hidden on Windows. Linux
wrappers, Fsync, GameMode, gamescope, MangoHud, Linux DXVK/VKD3D/NVAPI installation,
umu, and Linux anticheat runtimes are not automatically applied on macOS or
Windows, even when old settings enable them. Explicit custom environment variables
and wrappers remain user overrides.

Native `.app` launches read `CFBundleExecutable` from XML or binary Info.plist
and spawn that executable with the game's arguments and environment. This keeps
the process attached for exit status, logs, cancellation, and playtime.

ZOOM Platform's Mac builds install on a Mac: a disk image is mounted read-only
with `hdiutil attach -nobrowse -readonly -noautoopen` (a disk image that asks to
accept a licence isn't agreed to, so it fails), its apps (else its visible
folders) are copied out with `ditto`, and it is always detached again; zips and
tarballs are extracted. Installer packages (`.pkg`) are refused. The game is the
shallowest `.app` that isn't an installer, the one named like the game first.

## Build and package

Use Rust 1.95 or newer and Python 3.11+ for packaging; CI uses current stable Rust. Build on the target operating
system. Cross-compiling the complete GPUI/WebView stack is not the supported
release workflow.

```sh
cargo build --locked --release -p irori -p irori-sign-in
python3 packaging/package.py --platform macos --binary-dir target/release --output dist
```

Choose `linux`, `macos`, or `windows` for `--platform`; use `python` on Windows.
The output directory must not already contain the staging `Irori`/`Irori.app`.
Both binaries are required, so a package never silently omits store sign-in.

- Linux needs the GPUI libraries listed in CI, plus GTK 3 and WebKitGTK 4.1 for
  sign-in. `packaging/install.sh` retains the per-user Linux installation flow.
  `--appimage` also writes `Irori-X.Y.Z-x86_64.AppImage` (`-aarch64` on arm64) and its `.zsync` (see
  [AppImage](#appimage)). It needs [appimagetool](https://github.com/AppImage/appimagetool)
  (`IRORI_APPIMAGETOOL`, else on `PATH`), `zsyncmake` and patchelf (`IRORI_PATCHELF`,
  else on `PATH`); `IRORI_APPIMAGE_RUNTIME`
  names the AppImage runtime to use instead of the one appimagetool downloads.
- macOS needs Xcode Command Line Tools. The package includes an `.app` with the
  helper and `irori://` URL declaration. XZ support links statically; packaging rejects
  non-system dynamic libraries so Homebrew paths cannot leak into distributed binaries.
  Move it into Applications before making
  shortcuts. `package.py` ad-hoc signs local builds. Set `IRORI_SIGN_IDENTITY` to
  a Developer ID for distribution signing, then notarize and staple with Apple's
  tools. An ad-hoc signature is not notarization.
- Windows needs the MSVC Rust toolchain, Visual Studio C++ Build Tools/Windows
  SDK, and WebView2 Runtime for sign-in. Unzip and run the included `install.ps1`
  to install under LocalAppData and register a Start-menu shortcut and URL
  handler. Packaging includes the Visual C++ runtime DLLs for the binaries' architecture (x64 or arm64) from the installed
  Visual Studio redistributable directory, so Irori does not depend on build tools
  or an existing VC runtime installation on the user's machine. Set
  `IRORI_WINDOWS_CRT_DIR` to an explicit `x64` or `arm64` `Microsoft.VC*.CRT` directory if
  discovery cannot find it. Keep the build toolchain current and rebuild packages
  to ship runtime security updates; these app-local DLLs are updated with Irori.
  See Microsoft's [deployment guidance](https://learn.microsoft.com/en-us/cpp/windows/deployment-in-visual-cpp).
  No administrator access is required for Irori itself. Game
  redistributables may have their own UAC requirements. Public builds need
  Authenticode signing before distribution. `--portable` also writes
  `Irori-X.Y.Z-windows-portable.zip` (see [Portable Windows build](#portable-windows-build)).

Package names follow the binaries' architecture, read from them: x86-64 packages keep
their plain names (`Irori-X.Y.Z-linux.tar.gz`, `Irori-X.Y.Z-windows.zip`), and arm64 ones
add `-arm64` (`Irori-X.Y.Z-linux-arm64.tar.gz`, `Irori-X.Y.Z-windows-arm64-setup.exe`),
or `-aarch64` for the AppImage. `.deb` and `.rpm` names carry their own (`arm64`,
`aarch64`). Each architecture is built natively; there is no cross-compiling.

CI builds and tests Linux x86-64 and arm64, Windows x64 and arm64, macOS Intel and Apple silicon and uploads
unsigned validation packages using the small `ci` Cargo profile. It does not publish a release.
`release.yml` builds the release packages (tarball, AppImage, `.deb`, `.rpm`, Flatpak,
macOS disk images, the Windows installer, zip and portable zip), tests that they install and start, and
drafts a GitHub release for a `v*` tag; [RELEASING.md](RELEASING.md) covers signing
and the package channels.

### Portable Windows build

`Irori-X.Y.Z-windows-portable.zip` unpacks to an `Irori-portable` folder that runs from
anywhere, a USB drive included. It holds the same programs and Visual C++ runtime as the
other zip, without `install.ps1`, plus a `portable` file. While that file is beside
`irori.exe` (`irori_core::paths::portable_root`), Irori:

- keeps settings, logins, state, logs, Wine builds and caches in `config`, `data` and
  `cache` next to `irori.exe`, never in AppData;
- registers no `irori://` handler and adds no Start menu shortcuts (Settings hides the
  option; "Add shortcut" puts one on the desktop only), so it writes nothing to the
  registry. Games and their own installers may still change Windows as they always do.

Logins stay encrypted with the key in this Windows account's Credential Manager, so on
another computer or account the stores ask to sign in again. Deleting the `portable`
file makes that copy use the usual AppData folders and leaves the folder's data where it
is. The marker is honoured on Windows only: a Unix `bin` folder may hold an unrelated
program called `portable`.

### AppImage

`Irori-X.Y.Z-x86_64.AppImage` (and `Irori-X.Y.Z-aarch64.AppImage` for arm64) holds `irori`, `irori-sign-in`, the desktop entry, the icon
and the AppStream metainfo. It is built on Ubuntu 22.04 from the same binaries as the
tarball and the `.deb`, so it runs where they run (glibc 2.35 or newer) and uses the
system's graphics, Vulkan, Wayland, X11 and font libraries. It sets no `LD_LIBRARY_PATH`,
so nothing of it reaches the Wine, Proton and native games Irori starts. It is compressed
with zstd in 128 KiB blocks, appimagetool's default: its xz setting came out larger
(34 MB), and larger blocks start slower.

- **Libraries.** `irori` links a few libraries that AppImage's
  [excludelist](https://github.com/AppImageCommunity/pkg2appimage/blob/master/excludelist)
  doesn't expect on every system: libxkbcommon, libxkbcommon-x11 (and its libxcb-xkb)
  and libudev. A minimal system without one (a Wayland-only install, a container, an
  immutable image) would stop Irori in the dynamic loader, before it can say anything, so
  the AppImage carries those in `usr/lib` and finds them through `irori`'s `RUNPATH`
  (`$ORIGIN/../lib`, set with patchelf), which the programs Irori starts don't inherit.
  `package.py` follows what `irori` and those libraries link and fails the build on a
  library on neither list (`APPIMAGE_BUNDLED`, `APPIMAGE_EXCLUDED`), so a new native
  dependency is a decision. The release's container test runs the AppImage with only the
  excludelist's libraries installed. Building it needs `patchelf` (`IRORI_PATCHELF`, else
  on `PATH`).

- **Sign-in.** `irori-sign-in` uses the system's WebKitGTK 4.1 and GTK 3. Where they are
  missing the window can't start, and Irori opens the store's page in the browser instead
  and reads the code from the clipboard, as with any install without the window.
  WebKitGTK isn't bundled: it needs its own helper processes, GPU drivers and the
  system's TLS certificates, and a partial copy breaks in ways the fallback doesn't.
  The store window (Stores → Open store) is the same program and falls back to the
  browser the same way.
- **Updates.** The AppImage carries update information
  (`gh-releases-zsync|irori-app|irori|latest|Irori-*-x86_64.AppImage.zsync`, or
  `-aarch64` on arm64, so an AppImage never turns into the other architecture's):
  AppImageUpdate, Gear Lever and AppImageLauncher download only the changed blocks
  from the latest release's `.zsync`. Irori itself treats it as a manual install
  (below) and links to the release page.
- **Desktop.** Shortcuts and the `irori://` handler point at the AppImage file
  (`$APPIMAGE`), not its temporary mount. It needs FUSE to mount itself; without FUSE
  run it with `--appimage-extract-and-run`. `<name>.AppImage.home` and `.config` folders
  beside it (the runtime's `--appimage-portable-home` and `--appimage-portable-config`)
  move Irori's data with it.

### Flatpak

`app.irori.Irori` sees the home folder and other drives, but its sandbox hides the host's
`/usr`, the host's processes and other apps' folders under `~/.var/app`. Programs the
user installed on the host therefore run there through `flatpak-spawn --host`
(`irori_core::host`, allowed by `--talk-name=org.freedesktop.Flatpak`):

- **Steam.** The manifest shares `~/.var/app/com.valvesoftware.Steam`, so a Flatpak
  Steam's library, playtime and `userdata` are read like a native one's. `steam://`
  links open with the host's `xdg-open`, and launches with arguments run the host's
  `steam` or `flatpak run com.valvesoftware.Steam`. The session follows the game on the
  host: `ps` lists the reaper and the game's processes, and Stop sends them `kill`.
- **Ludusavi.** The program chosen in settings is checked on the host, then `ludusavi`
  on the host's `PATH`, `~/.cargo/bin` and `~/.local/bin`, then the Flathub app
  (`flatpak info com.github.mtkennerly.ludusavi`). Each command runs on the host with
  `--watch-bus`, so cancelling it stops Ludusavi. The Ludusavi Flatpak gets the game's
  Wine prefix and the backup folder with `flatpak run --filesystem=…` (`:create` for the
  backup folder), because Irori's own prefixes live under
  `~/.var/app/app.irori.Irori`, which its sandbox hides; a path holding `:` can't be
  passed that way.

### NixOS
Using flakes.

**How to update the repo? (for repo maintainer)**

Update the `version` inside `flake.nix`. E.g. `version = "1.0.0";`
```
printf '%s' "<YOUR_HEX_HASH>" | xxd -r -p | base64 -w0
```
Replace `<YOUR_HEX_HASH>` with the sha256 hash of the tarballs ( `Irori-${version}-linux.tar.gz` and `Irori-${version}-linux-arm64.tar.gz` ). 

This generates a new hash which will be used to replace the value inside `flake.nix`.e.g.

`sha256 = 8a711415c9e54280ae8cd3d82014fed89609ab102d28a1dbf02d92ed25e068bc` gives
`hash = inEUFcnlQoCujNPYIBT+2JYJqxAtKKHb8C2S7SXgaLw=`
```
sources = {
  x86_64-linux = {
    suffix = "";
    hash = "sha256-inEUFcnlQoCujNPYIBT+2JYJqxAtKKHb8C2S7SXgaLw=";
  };
  aarch64-linux = {
    suffix = "-arm64";
    hash = "sha256-w7xXXIWGBLuwQneWBpVEGPH9A30cpXbcghxoOVuLEI0=";
  };
};
```
Repeat the last step for the other tarball.

To update `flake.lock` (if needed): run `nix flake update` in the repo root.

**How to add the flake to NixOS configuration (flakes)? (for system/user installation)**

Add this to `flake.nix`
```
# flake.nix
{
	
	inputs = {
		nixpkgs.url = "nixpkgs/nixos-unstable";
		
		irori = {
			url = "github:irori-app/irori";
			inputs.nixpkgs.follows = "nixpkgs";
		};
	};
	outputs = { self, nixpkgs, irori, ... }@inputs:

}
```
Add this to your configuration file (e.g. `pkgs.nix`):
```
{ inputs, pkgs, ... }:{

	environment.systemPackages = [
		inputs.irori.packages.${pkgs.stdenv.hostPlatform.system}.default
	];
}
```
Rebuild.

## Saved logins

Store logins are JSON files under `<config>/stores/<store>/`, encrypted with AES-256-GCM.
The key is one random value in the system keyring: Secret Service on Linux (GNOME Keyring,
KWallet), Keychain on macOS, Credential Manager on Windows. Irori stores tokens, never
store passwords.

Without a keyring (no Secret Service running, a session without D-Bus), logins stay usable
as plain files only the user can read, and are encrypted the next time they are read with
a keyring available. If the keyring is locked or its key is gone, Irori leaves the files
alone, says so, and the stores look logged out until it is unlocked or the user logs in
again. Sandboxed packages need access to `org.freedesktop.secrets` to use the keyring.

On macOS an ad-hoc signed build asks for Keychain access after each update, because the
signature changes. A build signed with a Developer ID asks once.

## Paths and desktop behavior

The main window opens where it was: its size, maximized state and display are saved a
second after it stops moving (`iroriUi.windowWidth`, `windowHeight`, `windowMaximized`,
`windowDisplay`, the display's UUID), and its place (`windowX`, `windowY`) where the
system lets programs place windows. Wayland doesn't, so there the compositor places it.
A window that no longer fits its display (a smaller TV, a higher scale) or whose
display is gone opens centred and no larger than the display.
With "Start maximized" (`iroriUi.startMaximized`, Settings › General) it always
opens maximized. macOS reports a zoomed window as an ordinary one, so Irori asks the
window whether it is zoomed and keeps the size it had before to come back to.

"Scroll with the middle button" (`iroriUi.middleClickScroll`, Settings › Appearance,
off by default) scrolls whatever is under the pointer while the middle button is held
and the mouse moves, by turning the movement into scroll-wheel events
(`irori_ui::middle_scroll`); Big Picture keeps its own scrolling.

Hidden games can be put behind a PIN (Filters › Hidden, or the palette): until it is
entered they stay out of the library, search, Big Picture, the palette, the stats page
and Year in review, `irori list` and Discord's "Playing" (Sunshine never lists hidden
games). The PIN is a salted, stretched SHA-256 hash in `<config>/hidden-lock.json`,
written through the encrypted logins store; it hides, it doesn't encrypt.

| Data | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Settings/credentials | XDG config / `irori` | `~/Library/Application Support/irori` | RoamingAppData / `irori` |
| Runtimes/data | XDG data / `irori` | `~/Library/Application Support/irori` | LocalAppData / `irori` |
| Cache | XDG cache / `irori` | `~/Library/Caches/irori` | LocalAppData / `irori` (dirs cache location) |
| Steam default | `~/.steam/steam` | `~/Library/Application Support/Steam` | ProgramFiles(x86) / `Steam` |
| Screenshots read | Spectacle's `imageSaveLocation`, Pictures/`Screenshots`, Pictures, replay clips (Videos/`Irori`/<game>) | `com.apple.screencapture` location (else Desktop), Pictures/`Screenshots` | Videos/`Captures` (Game Bar), Pictures/`Screenshots` |
| Start with the system (`iroriStartWithSystem`) | XDG config / `autostart/irori.desktop` | `~/Library/LaunchAgents/app.irori.Irori.autostart.plist` (opens the app bundle) | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `Irori` |

`IRORI_HOME` relocates settings, data and cache under one root and is useful for
isolated testing. On Windows a file named `portable` beside `irori.exe` does the same
with `irori.exe`'s folder as the root (`config`, `data` and `cache` beside it); see
[Portable Windows build](#portable-windows-build). `IRORI_HOME` wins over the file.
The start-with-system entry is one per user and belongs to the usual Irori: a run
with `IRORI_HOME` or a portable folder leaves an entry it didn't write as it is at
startup, writes its own only when the setting is turned on there, and removes only
an entry naming its folder. The Heroic import reads Heroic's native config folder or
the Flatpak's (`~/.var/app/com.heroicgameslauncher.hgl/config/heroic`); when both
exist, the one whose settings, installs or logins changed last. A configured Steam path takes precedence when it holds a Steam
library (`steamapps`); otherwise, on Linux, Irori looks at `~/.steam/steam`,
`~/.local/share/Steam`, `~/.steam/debian-installation`, Flatpak Steam
(`~/.var/app/com.valvesoftware.Steam`, `.steam/steam`, `.local/share/Steam` or
`data/Steam`) and Snap Steam (`~/snap/steam/common/.local/share/Steam`), in that order.
The first that lists its libraries (`steamapps/libraryfolders.vdf`) wins, else the
first with a library, so the empty `steamapps` a removed native Steam leaves behind
doesn't hide a Flatpak Steam. Adding games to Steam looks for `userdata` the same way.

Each configuration root has one running Irori instance, protected by an OS file
lock. Subsequent invocations forward arguments over authenticated loopback IPC.
The tray uses the desktop's native integration. On Linux, Irori shows its own logo in the tray by default, and Settings → General → Window & tray lets you switch to the desktop icon theme's generic games icon (`applications-games`, or `applications-games-symbolic` with Dark tray icon enabled). With "Minimize when a game starts" and
"Close to tray" both on and a tray icon running (not in Steam's Game Mode), a game
starting closes the window to the tray instead of minimizing it, and the window opens
again where it was once the games it closed for have ended, unless the user opened it
meanwhile; Big Picture stays open behind the game. macOS uses Command shortcuts and a native app menu; Windows/Linux retain Control shortcuts. Games inhibit sleep through the
Linux portal, macOS caffeinate, or Windows thread execution state. Desktop/menu
shortcuts use `.desktop`, Finder app bundles, or Windows shell links respectively.
Windows cancellation uses `taskkill /T /F`; games that deliberately escape their
launcher process tree still require game-specific testing. External EA/Ubisoft
launchers may reuse an existing process, which limits playtime tracking.
Xbox app and Microsoft Store games are Windows-only: they start through the shell
(`shell:AppsFolder\<family>!<app id>`), and their sessions and the Stop button
follow the processes running from the package folder. On Linux and macOS the Stores
page explains this instead of listing them.

The Xbox card's optional Xbox (Microsoft) account works on every system: it signs in
on Microsoft's page in the sign-in window (or the browser, pasting the address of the
blank page it ends on) and adds the account's playtime, last played times,
achievements and store art. PC games the account played that aren't installed are
listed as not installed everywhere, so their playtime and achievements count in the
stats on Linux and macOS too; only Windows installs and plays them, from their
Microsoft Store page. Packagers can point `IRORI_XBOX_CLIENT_ID` at their own
Microsoft app, or set it empty to leave the account out.

### Windows files

A Windows program, installer, batch or registry file (`.exe`, `.msi`, `.bat`, `.cmd`,
`.reg`) opened with Irori asks which installed Windows game's Wine prefix opens it
(the most recently played first), then runs it there from its own folder with that
game's Wine build and settings. Registry files go to `regedit`; everything else goes
to Wine as it is, whose `start` hands batch files to `cmd` and packages to `msiexec`.
Steam games, third-party launcher games and ROMs are not offered: their prefixes
belong to someone else.

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Offered under "Open With" | The packaged `irori.desktop` lists the file types | `Irori.app` declares them (`LSHandlerRank` Alternate) | Not offered: Windows runs them itself |
| Opened with a double click | On request (Settings → General → "Open Windows programs with Irori"): `irori-windows-files.desktop` in the user's applications folder and `xdg-mime default` for each type, replacing the current choice (often Wine's) | Finder's Get Info → Open with → Irori → Change All | — |

The file arrives as a path or a `file://` URL (`irori /path/setup.exe`); a second
instance makes a relative path absolute before forwarding it.

On Windows itself, an added app, a before- or after-launch script and a program started
alongside a game may be a script Windows can't start as a program
(`irori_core::process::program_command`): `.ps1` runs through
`powershell.exe -NoProfile -ExecutionPolicy Bypass -File`, and `.vbs`, `.vbe`, `.js`,
`.jse` and `.wsf` through `wscript.exe //NoLogo`. Batch files (`.bat`, `.cmd`) start as
they are.

#### Other programs' links

A link of a scheme that a Windows program registers in its prefix (a game client's
`ddnet:[::1]:8303`, `someapp://join/…`) can reach that program the same way: handed to
Irori, it asks which game's prefix opens it (the same games as for Windows files), then
runs Wine's `start <link>` there, which passes it to the program the prefix registered
for the scheme. Proton runs `start /wait <link>` with `PROTON_VERB=runinprefix`, and
under umu `UMU_CONTAINER_NSENTER=1` sends it into the Steam runtime container of a game
already running in that prefix. The link is one argument of that command and never goes
through a shell.

Irori forwards only links it doesn't open itself
(`irori_runtime::windows_uri::is_forwarded_uri`): never `irori:`, `heroic:`, `lutris:`,
`nxm:` or `file:`, never web pages (`http:`, `https:`, which belong in the user's own
browser, not a Wine one) or a browser's internal schemes (`about:`, `blob:`, `data:`,
`javascript:`), and never a link holding spaces, quotes or control characters, or one
longer than 4,096 characters. A single letter before the colon is a drive (`C:\…`), not
a scheme. Since any web page can open a link, the picker opens only when no other
dialog is showing, and the link starts only when the user picks a game and presses
Open. Windows hands links to their programs itself, so Irori there forwards none.

Irori registers no scheme besides its own: which schemes a prefix's programs take is
unknown, and claiming one would take it from a native client. The user points a scheme
at Irori themselves:

| | How |
| --- | --- |
| Linux | `xdg-mime default irori.desktop x-scheme-handler/<scheme>` (the packaged entry's `Exec=irori %u` passes the link); undo it by choosing another default program |
| macOS | Only from a terminal or script (`/Applications/Irori.app/Contents/MacOS/irori 'ddnet:[::1]:8303'`): macOS hands an app only the schemes its bundle declares, and `Irori.app` declares `irori` alone |
| Any | `irori <link>` from a terminal, a script or another program; a running Irori gets it from the second instance |

### Displays

Settings › About & System (`irori://settings/about`, with `irori://settings/system` as an
alias) lists every display: its name, the mode it runs in, the modes it offers and whether
HDR is on, and "Copy system info" adds the same as text. Nothing is asked with privileges,
and tools run with a 5-second timeout on the backend, never the interface thread; the
answer is kept until Refresh.

| System | Where it comes from | What stays unknown |
| --- | --- | --- |
| Linux | The kernel's connectors (`/sys/class/drm/card*-*`: `status`, `enabled`, `modes`, and `edid` for the monitor's name and whether its HDR static metadata lists PQ or HLG), then the compositor: `kscreen-doctor -j` on KDE Plasma (mode in use, HDR on), `hyprctl -j monitors all` on Hyprland, `wlr-randr --json` on other wlroots compositors, `xrandr --query` on X11 (where HDR is always off). Inside the Flatpak the tools run on the host | GNOME and other compositors without such a tool: the mode in use and whether HDR is on (the kernel's modes carry no refresh rates) |
| Windows | `QueryDisplayConfig` (active displays, exact refresh rate), `DisplayConfigGetDeviceInfo` (monitor name, advanced colour: HDR supported and on), `EnumDisplaySettingsW` (the modes, in full colour) | — |
| macOS | `system_profiler SPDisplaysDataType -json`: the resolution in use and its refresh rate | Other modes, and HDR beyond the XDR displays being capable |

The Linux settings use it too: the HDR switch and gamescope's extra options say which
display has HDR on, could have it (and that it's off in the system's display settings),
or that none reports it; gamescope's output size and frame limit say which mode the
main display runs at. Nothing is said when the system doesn't tell.

### New versions of Irori

Irori checks for its own new versions once a day while online (when `iroriCheckForAppUpdates` is enabled) except for Nix, source builds, and packager builds that set `IRORI_UPDATE_EXPLANATION`. It works out how it was installed when it starts:

| Install | Recognised by | Irori |
| --- | --- | --- |
| Flatpak with remote (such as Flathub) | `FLATPAK_ID` or `/.flatpak-info` and an HTTP(S) origin remote | Checks daily and announces updates; offers `flatpak update app.irori.Irori` (and one-click "Update in terminal" when a host terminal is available) |
| Standalone Flatpak bundle (no remote URL) | `FLATPAK_ID` or `/.flatpak-info` whose `*-origin` remote has no HTTP(S) URL | Checks daily and announces updates; links directly to the release page instead of suggesting `flatpak update` |
| apt, dnf (Irori's repository or Fedora COPR), zypper, pacman (Irori's repository or the AUR) | the program lives under `/usr` (not `/usr/local`), package manager detected from `/etc/os-release` or `/usr/bin` | Checks daily and announces updates; offers one-click "Update in terminal" (with `pacman`/`apt`/`dnf`/`zypper`) alongside the copyable command |
| Nix | the program lives under `/nix/store` | Never checks |
| Built from source | the program lives in a Cargo `target` folder | Never checks |
| Any build with `IRORI_UPDATE_EXPLANATION` | the variable, at build or run time | Never checks; Settings › About shows its text |
| Homebrew | `Caskroom/irori` under `/opt/homebrew` or `/usr/local` | Checks; offers `brew upgrade --cask irori` |
| Scoop | `scoop/apps/irori` in the program's path, or `apps/irori` with Scoop's `manifest.json` and `install.json` beside the program (a moved `SCOOP` root) | Checks; offers `scoop update irori` |
| winget | `install.ini` beside the program says `Channel=winget` (the `/CHANNEL=winget` switch in Irori's winget manifest) | Checks; offers `winget upgrade Irori.Irori` |
| Windows setup, zip or portable zip, disk image, macOS zip, tarball, AppImage | none of the above | Checks; installs the update at the next restart, or links to the release page |

The check asks GitHub's `releases/latest` for `irori-app/irori` (which leaves out drafts
and pre-releases) at most once a day, only while online and only in the app, never in the
commands without a window. Only `vX.Y.Z` tags count. `state/app-update.json` keeps the
time of the last answer, the newest version, the version the user dismissed and the
version that ran last. A newer release shows a notice that stays until closed; closing
it by hand dismisses that version, while starting a self-update keeps the version
undismissed until the install succeeds. When a background download finishes, a notice
offers "Restart to update"; if it fails, a notice offers "Try again"; if a restart rolls
back, a warning notice says so. Available Irori updates also appear as a dedicated opt-in
banner at the top of the Downloads page (separate from "Update all", with install,
restart, progress and copy-command actions) and count toward the idle sidebar Downloads
badge. Settings › About mirrors the live status with the install channel, last-checked
time, download progress bar, release notes link and "Check now", and Settings › General ›
Updates turns the automatic check off (`iroriCheckForAppUpdates`). The first start of a
new version says so, with a link to its release notes.

The installs no package manager updates (the last row) can also install the update:
"Install update" on the Downloads page, in Settings › About, the notice's Install button
or the palette. On Linux, AppImage detection requires both `$APPIMAGE` and a matching
`$APPDIR` containing the running executable so an unrelated parent AppImage environment
never hijacks a tarball install. Irori
asks GitHub for that release's assets and installs only what it can check: the release's
`SHA256SUMS` (which `release.yml` writes over every file it publishes) must list the
package for this install and computer (`Irori-X.Y.Z-linux.tar.gz`, `…-x86_64.AppImage`,
`…-macos-arm64.zip`, `…-windows.zip`, `…-windows-portable.zip`, `…-windows-setup.exe`,
and the arm64 ones), GitHub's own digest of the asset must agree with it, and the
download must match. On macOS the new app's signature must verify, and come from the
same team as the running app when that one is signed by a team. A release without
checksums is never installed; the release page stays offered.

The check passed, the package is unpacked into `.irori-update` beside the install (the
AppImage's folder, the program's folder, or the folder holding `Irori.app`), and nothing
of the install changes until a restart: "Restart to update" starts `irori --apply-update`
(from the AppImage itself, or for the setup from a copy in `.irori-update`) and quits.
Once Irori has quit, it renames each replaced file to `<name>.irori-old` (kept until the
next update, to go back by hand) and moves the new one in: the AppImage file, the
tarball's `irori` and `irori-sign-in`, the zip's programs and libraries, or the whole
`Irori.app`. Then it starts the new Irori; if that one exits with an error within 15
seconds, the old files go back, the old Irori starts and Settings › About says so. The
Windows setup is run silently instead (`/VERYSILENT`), keeping its channel, and Irori
starts again after it. A folder Irori can't write to (an app in a protected place)
keeps the release page as the way to update.

Packagers who build Irori themselves set `IRORI_UPDATE_EXPLANATION` (for example
"Update Irori with your distribution's package manager.") when building.

### Steam Deck and Steam Input

When Steam's controller interface starts Irori (`XDG_CURRENT_DESKTOP=gamescope`
in the Deck's Game Mode, or `SteamGamepadUI=1` from Steam Big Picture), Irori
opens in Big Picture and never starts hidden in the tray; Settings → General →
"Open Big Picture in Steam's Game Mode" turns this off. Controllers listed in
`SDL_GAMECONTROLLER_IGNORE_DEVICES` (or left out of
`SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT`) are not read, because Steam Input
drives them through its virtual controller, and arrow, Enter and Escape key
presses that echo a controller press within 150 ms are dropped. Steam
shortcuts carry an "Irori" collection tag and may point at games that aren't
installed; `--launch` then shows the install options instead of failing.

**Steam's overlay** (per game, "Steam overlay from Steam shortcuts",
`iroriSteamOverlay`, off by default, Linux only). A Steam shortcut runs
`irori --launch <game> --wait`, which hands the game to the running Irori, so
the game isn't Steam's child and would miss the overlay Steam preloads into the
shortcut. With the setting on, the waiting invocation passes on what Steam set
for it: the `gameoverlayrenderer.so` entries of its `LD_PRELOAD` (absolute paths
only, nothing else preloaded) and `SteamOverlayGameId`; the game gets Steam's
libraries before any `LD_PRELOAD` of the user's. Irori never looks for the
overlay itself, so the overlay comes only from Steam's own launch of the
shortcut, while that Steam runs; started from Irori, the game runs without it.
Games in gamescope (whose nested session hides it) or the sandbox (which keeps
the game from Steam) and Steam's own games don't get it.

### Sound output (Big Picture)

Outside a game, Big Picture switches the sound output too: the quick menu's
"Sound output" entry (A or Right for the next output, Left for the previous)
and the speaker in the top bar (a click for the next). It is the same switching
as the in-game overlay's (see [In-game overlay](OVERLAY_AND_CAPTURE.md#in-game-overlay-beta)), on the
same systems; a running game's sound moves along. The outputs are read when Big
Picture and its menu open, never polled. Where outputs can't be switched or read
(`pactl` missing, another system), the entry says "Not available" and A explains
why; with one output it says there is nothing to switch to.

### Turning the screen off while downloading

The Downloads page and the palette offer "Turn the screen off" while downloads run. The
desktop's own display power interface does it, and turns the screen on again at the next
key press or mouse move; nothing needs root (`irori_services::screen`):

| System | Done with |
| --- | --- |
| KDE Plasma | `kscreen-doctor --dpms off` |
| GNOME | Mutter's `org.gnome.Mutter.DisplayConfig` `PowerSaveMode` set to 3 (`gdbus`) |
| Other X11 desktops | `xset dpms force off` |
| macOS | `pmset displaysleepnow` |
| Windows | the `SC_MONITORPOWER` broadcast |

sway, Hyprland and gamescope keep an output off until told otherwise, so the button isn't
offered there. Inside the Flatpak the program runs on the host. While the screen is off and
downloads run, the computer is kept from sleeping (the display isn't) until they are done.

### Power off, restart, sleep and log out (Big Picture)

Big Picture's quick menu ends with Power off, Restart, Sleep and Log out, each
asking first and naming the action. Only the actions the system allows are
listed, asked again whenever the menu opens. Irori uses each system's own,
unprivileged way and never `sudo` (`irori_services::power`):

| System | Asked | Done with |
| --- | --- | --- |
| Linux | logind's `CanPowerOff`, `CanReboot`, `CanSuspend` (`yes` or `challenge`); Log out when a session manager or a logind desktop session is found | logind's `PowerOff`, `Reboot`, `Suspend` (interactive, so polkit may ask for a password); Log out through GNOME's (and MATE's and Cinnamon's) `org.gnome.SessionManager`, Plasma's `org.kde.Shutdown` or `org.kde.ksmserver`, or Xfce's session manager, else logind ends the session (programs get no chance to save then) |
| Windows | Sleep only when `IsPwrSuspendAllowed` and the PC isn't a Modern Standby one | `ExitWindowsEx` with the shutdown privilege enabled; `SetSuspendState` |
| macOS | All four | System Events through `osascript`; macOS asks once whether Irori may control System Events (Privacy & Security → Automation) |

Inside the Flatpak the system bus is the host's, reached through
`--system-talk-name=org.freedesktop.login1`; the session managers are allowed
by name in the manifest. A running game is stopped first and its session ended
in full (recorded, saves uploaded, mods restored) before the system is asked;
a game that hasn't finished closing after five minutes leaves the computer on
with a notice. In Steam's Game Mode, Log out ends the gamescope session.

## Sandboxed games (Linux)

A game, an added app or a Lutris script install can run in a
[bubblewrap](https://github.com/containers/bubblewrap) (`bwrap`) sandbox, for
programs the user doesn't trust. The per-game settings and the game defaults
(Launch → Sandbox) have two switches, `iroriSandbox.noNetwork` ("Block the
network") and `iroriSandbox.noHome` ("Hide the home folder"). The defaults reach
only games a sandbox can hold (not ROMs, web apps, Steam's or launchers' games),
so those keep starting; a game's own switches stand as set. The Lutris installer window
offers the same two, which then apply to the script's programs and to the game
it installs. The game page shows a "Sandboxed" card under Play ("Running
sandboxed" while it plays) that opens to list what the game can and can't
reach.

Inside, the game sees an empty root holding only:

| What | How |
| --- | --- |
| `/usr`, `/etc`, `/opt`, `/lib*`, `/bin`, `/sbin`, `/nix` | read-only (symlinks kept as symlinks) |
| Install folder, Wine prefix, `target_exe`'s folder | read-write |
| Wine or Proton build, umu-run, EAC/BattlEye runtimes, Steam's `legacycompat` | read-only |
| umu's Steam runtime (`~/.local/share/umu`) | read-only with a throwaway writable layer (`--overlay-src`/`--tmp-overlay`, bubblewrap 0.10+; older bubblewrap binds it writable) |
| GPU, controllers, sound | `/dev/dri`, `/dev/nvidia*`, `/dev/input`, `/dev/hidraw*`, `/dev/snd`; never `/dev/uinput` |
| Display, audio | the Wayland, PipeWire and PulseAudio sockets in `$XDG_RUNTIME_DIR`, the socket of `$DISPLAY`'s X server (`/tmp/.X11-unix/X<n>`, no other display's), the X cookie, gamescope's socket when gamescope is on |
| Environment | empty (`env -i`, `--clearenv`), then Irori's display, sound, locale, XDG, graphics driver and Wine/Proton/Steam runtime/umu variables, then every variable of the launch (the game's settings, its store's); nothing else of the session, so its tokens and API keys stay out, `/proc/1/environ` included |
| `/proc`, `/tmp`, `/run`, `/var/tmp`, `/dev/shm` | private (new PID namespace, fresh tmpfs) |
| `/sys`, `/run/udev`, fontconfig's cache, DNS configuration | read-only |

"Hide the home folder" puts `<data>/sandbox/<runner>/<app>` where the home
folder was (same path, so `$HOME` and the paths in Irori's variables stay
valid): native games keep their saves and settings there, the game card opens
it, and other drives (`/mnt`, `/media`, `/run/media`, any other top-level
folder) stay hidden. Without it the home folder and those drives are shown
writable, as outside the sandbox. "Block the network" gives the game a network
namespace with only loopback: no internet, no LAN, nothing listening on the
computer (GOG Galaxy's comet on port 9977 included); X11 clients then reach the
display through its socket in `/tmp/.X11-unix` instead of the abstract socket.
IPC stays shared, as X11 clients use shared memory with the server. In every mode
the session D-Bus is left out (it can start programs outside the sandbox) and
`DBUS_SESSION_BUS_ADDRESS` not passed, `--new-session` stops terminal input
injection, and `--die-with-parent` ends the sandbox with Irori's stop. A plain
Wine game waits for its prefix's wineserver inside the sandbox, as everything
in the sandbox ends with its first process; Proton's `waitforexitandrun` and
umu wait on their own. Under X11 the game still shares the display server with
every other window; the game card says so.

Wrappers: gamescope and gamemoderun run outside the sandbox (they need the
compositor and D-Bus; gamemoderun registers the sandbox, which lives as long as
the game), the user's wrappers, MangoHud and umu-run inside it.

**umu and pressure-vessel.** umu runs Proton in pressure-vessel, which is
itself bubblewrap. It nests inside Irori's sandbox: the outer sandbox has its
own PID namespace and a fresh `/proc`, so pressure-vessel can mount its own,
and it keeps user namespaces (games run without umu get
`--unshare-user --disable-userns` on bubblewrap 0.8+, so they can't create
more namespaces). pressure-vessel's own options are not the layer to restrict
a game with: it shares the home folder, D-Bus and the runtime directory by
design, isn't a security boundary, and doesn't apply to direct Proton, plain
Wine or native games. With the network blocked umu can't update the Steam
runtime (`UMU_RUNTIME_UPDATE=0` inside); Irori's unsandboxed launches keep it
current, and a sandboxed first launch needs the runtime already downloaded.

**When the sandbox can't start, the game doesn't.** Irori checks bubblewrap
before every sandboxed start (`bwrap --unshare-pid --unshare-net … true`) and
refuses with `SandboxUnavailable`, which the UI turns into a dialog with the
fix: bubblewrap missing (with the `apt`/`dnf`/`pacman`/`zypper` command),
unprivileged user namespaces refused (Ubuntu 24.04's AppArmor restriction, with
bubblewrap's own message), or Irori running as a Flatpak, whose seccomp
filter lets no program inside it create namespaces; there the native package
is the way to sandbox games. Emulated games (the ROM library) don't offer the
sandbox yet: their emulators may be Flatpaks, which can't start inside it.

`crates/runtime/src/sandbox.rs` builds the argument list as a pure function of
the host's layout and the game's needs; its tests cover each mode and runner
kind, and three opt-in tests start a real native program, Wine and umu in it:

```bash
IRORI_SANDBOX_SMOKE=1 IRORI_SANDBOX_PROTON="<Proton folder>" cargo test -p irori-runtime sandbox -- --ignored
```

## Verification and remaining machine tests

The regression suite checks the host/build matrix, unsupported runtime families,
Linux environment preservation, macOS environment isolation and CrossOver bottle
selection, release asset architecture selection, macOS bundle layouts and native
launches, argument quoting, instance forwarding, and native shortcuts. Platform
specific process tests run on their native CI hosts.

`tests/postman/simulations/runtime-releases.context.md` explains the local HTTP test for
the three macOS release sources, including GitHub rate-limit errors. No real store
accounts or purchases are used by automated tests.

Before calling a platform release ready, run these checks on actual machines:

1. Sign in to each store using the packaged helper and browser fallback.
2. Install, update, repair, launch and uninstall a native game and a Windows game
   from each applicable store; test prerequisites needing elevation on Windows.
3. On macOS, launch one game with each installed Wine family, including a named
   CrossOver bottle; validate Metal rendering, sound, controllers, cloud saves,
   Rosetta, and Intel/Apple silicon behavior separately.
4. Verify cancellation kills child processes, tray quit/reopen, URL links while
   already running, shortcuts, and sleep inhibition on each desktop.
5. Validate signed/notarized release packages on clean machines without the
   development tools installed. Exercise anticheat/DRM only where the vendor
   supports the chosen runtime.

Automated checks do not establish that every game works. See the task's
verification report for which checks were actually run and their results.

## Reference inspection

Heroic Games Launcher was cloned and inspected at commit
[`509a34feea8541b73c928e289f2cf262d432db4a`](https://github.com/Heroic-Games-Launcher/HeroicGamesLauncher/tree/509a34feea8541b73c928e289f2cf262d432db4a).
The reference covered `src/backend/launcher.ts`,
`src/backend/utils/compatibility_layers.ts`, and
`src/backend/wine/manager/downloader/{constants,main,utilities}.ts`.
Irori uses its own Rust abstractions; the clone is reference material, not a
runtime dependency or a vendored copy.

Windows argument handling follows Microsoft's
[CRT parsing rules](https://learn.microsoft.com/en-us/cpp/c-language/parsing-c-command-line-arguments).
The parser/encoder has exhaustive short-input roundtrip tests covering quotes,
slashes, whitespace, Unicode and metacharacters.

On Windows, Epic Launcher synchronization accepts its native `C:\ProgramData\Epic\EpicGamesLauncher\Data` folder (or `Manifests` beneath it). On Wine hosts it continues to accept a Wine prefix.

macOS base-prefix creation temporarily suppresses Wine’s interactive Mono/Gecko downloader. Its built-in checksum validation is unchanged; the overrides apply only to `wineboot`, never to games or stored prefix settings. Games needing .NET/HTML dependencies must install the appropriate component through Wine tools/Winetricks. A successful prefix smoke test does not verify Mono or a .NET game.

Opt-in real archive/prefix smoke test (downloads roughly 200–240 MB per source; Rosetta required on Apple silicon): set a dedicated absolute `IRORI_HOME`, set `IRORI_RUNTIME_SMOKE` to `Wine-Crossover`, `Wine-Staging-macOS`, or `Game-Porting-Toolkit`, then run `cargo test -p irori-runtime macos_runtime_archive_smoke -- --ignored --nocapture`. Run it separately from the ordinary suite.

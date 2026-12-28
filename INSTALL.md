# Install Irori

[Back to the README](README.md) · [Downloads](https://irori.app/download/) · [Latest release](https://github.com/irori-app/irori/releases/latest) · [Getting started](https://irori.app/docs/getting-started/)

Start with the [release files](https://github.com/irori-app/irori/releases/latest) for your operating system and processor. The downloads page links to the current release. Builds from `main` can include features the release doesn't have yet.

Check your file against `SHA256SUMS` on the release page. The [verification guide](SECURITY.md#verifying-release-artifacts) also covers GitHub build attestations.

## Windows

On Windows 10 or 11, run the [x64 installer](https://packages.irori.app/download/windows-setup/). It installs for your user without administrator rights. Windows on ARM users can find the ARM64 installer and portable ZIP in the release files.

Prefer a portable copy? Extract the [x64 portable ZIP](https://packages.irori.app/download/windows-portable/) and launch `irori.exe`. Keep the `portable` file next to the executable so your settings, data and cache stay in that folder.

Windows may show a SmartScreen warning for unsigned builds. Check the [signing status and verification instructions](SECURITY.md#verifying-release-artifacts) before running a download.

### Scoop

If you use [Scoop](https://scoop.sh), add the Irori bucket first.

```powershell
scoop bucket add irori https://github.com/irori-app/scoop-bucket
scoop install irori
```

Run `scoop update irori` to install new versions.

## Linux

The [Linux installer](https://packages.irori.app/install.sh) detects apt, dnf, zypper and pacman. Review the script before you run it.

```bash
curl -fsSL https://packages.irori.app/install.sh | sh
```

For a per-user install under `~/.local`, use the `--user` option.

```bash
curl -fsSL https://packages.irori.app/install.sh | sh -s -- --user
```

### AppImage

Use the [x86_64 AppImage](https://packages.irori.app/download/linux-appimage/) on systems with glibc 2.35 or newer. Open a terminal in the download folder and run the following commands.

```bash
chmod +x Irori-*-x86_64.AppImage
./Irori-*-x86_64.AppImage
```

For Linux on ARM64, download the `aarch64.AppImage` file from the release page and replace `x86_64` with `aarch64` in both commands. You can update the AppImage inside Irori or through Gear Lever.

### Flatpak and Steam Deck

On Steam Deck, switch to Desktop Mode. Download the [x86_64 Flatpak bundle](https://packages.irori.app/download/linux-flatpak/) and open a terminal in the download folder.

```bash
flatpak remote-add --if-not-exists --user flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.freedesktop.Platform.Compat.i386//26.08
flatpak install --user ./Irori-*-linux.flatpak
```

The i386 extension is for 32-bit games and launchers on x86_64. If needed on AMD or Intel graphics, also install `org.freedesktop.Platform.GL32.default//26.08`. For the ARM64 bundle from the release page, skip the i386 step and use `./Irori-*-linux-arm64.flatpak` in the last command.

### Local packages

Run the command for your distribution in the folder containing the matching package.

| Distribution | x86_64 package |
| --- | --- |
| Debian, Ubuntu, Mint, Pop!_OS | `sudo apt install ./irori_*_amd64.deb` |
| Fedora | `sudo dnf install ./irori-*.x86_64.rpm` |
| openSUSE | `sudo zypper install ./irori-*.x86_64.rpm` |
| Arch, Manjaro, EndeavourOS, CachyOS | `sudo pacman -U irori-*-x86_64.pkg.tar.zst` |

### Signed Linux repositories

Use the instructions for your distribution to get updates through your package manager. On immutable systems such as SteamOS or Bazzite, choose Flatpak, AppImage or a per-user install instead.

#### Debian, Ubuntu, Linux Mint, Pop!_OS

```bash
sudo apt install -y curl
curl -fsSL https://packages.irori.app/irori.gpg | sudo tee /usr/share/keyrings/irori.gpg > /dev/null
curl -fsSL https://packages.irori.app/irori.list | sudo tee /etc/apt/sources.list.d/irori.list
sudo apt update && sudo apt install irori
```

#### Fedora, Nobara, Ultramarine

```bash
sudo curl -fsSLo /etc/yum.repos.d/irori.repo https://packages.irori.app/irori.repo
sudo dnf install irori
```

#### openSUSE (Tumbleweed, Leap)

```bash
sudo rpm --import https://packages.irori.app/irori.asc
sudo curl -fsSLo /etc/zypp/repos.d/irori.repo https://packages.irori.app/irori.repo
sudo zypper refresh && sudo zypper install irori
```

#### Arch Linux, Manjaro, EndeavourOS, CachyOS

```bash
curl -fsSLo /tmp/irori.asc https://packages.irori.app/irori.asc
sudo pacman-key --add /tmp/irori.asc && sudo pacman-key --lsign-key 6DD7B72703FE3BD5C719F4CE6FE681AB798DF656
grep -Eq '^[[:space:]]*\[irori\][[:space:]]*$' /etc/pacman.conf || printf '\n[irori]\nServer = https://packages.irori.app/arch/$arch\n' | sudo tee -a /etc/pacman.conf
sudo pacman -Syu --needed irori irori-sign-in
```

### NixOS and Home Manager

Choose the nixpkgs package for your system.

| Package | Use it on |
| --- | --- |
| `irori` | x86_64. Runs Irori inside the Steam runtime, like nixpkgs' `heroic` and `lutris`, so downloaded tools and native games find the libraries they expect. |
| `irori-unwrapped` | aarch64, or x86_64 without the Steam runtime. |

The example below uses the wrapped package on x86_64. After editing your NixOS configuration, run `sudo nixos-rebuild switch`.

```nix
{ pkgs, ... }:
{
  environment.systemPackages = [ pkgs.irori ];

  # 32-bit graphics drivers for Proton and 32-bit games (already on with programs.steam.enable)
  hardware.graphics.enable32Bit = true;

  # Optional tools
  programs.gamemode.enable = true;
  programs.gamescope.enable = true;
}
```

To try it without installing, run `nix run nixpkgs#irori` (needs flakes enabled) or `nix-shell -p irori --run irori`.

With Home Manager, use `home.packages = [ pkgs.irori ];` instead.

Nixpkgs handles updates. To run the latest `main`, use the [project flake](#with-nix).

On aarch64, Irori downloads arm64 Proton builds with FEX built in, so Windows games need no extra setup. Native x86 programs need an x86 emulator registered through binfmt_misc, such as `boot.binfmt.emulatedSystems = [ "x86_64-linux" ];`.

## macOS

On macOS 12 or newer, download the disk image for [Apple silicon](https://packages.irori.app/download/macos-arm64/) or [Intel](https://packages.irori.app/download/macos-x86_64/). Open the signed and notarized `.dmg` and drag Irori into Applications.

### Homebrew

If you use [Homebrew](https://brew.sh), install the Irori cask.

```bash
brew install --cask irori-app/tap/irori
```

Run `brew upgrade --cask irori` to install new versions.

## Build from source

Clone the repository and run the following commands from its root. Use the Rust toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml). The [contributing guide](CONTRIBUTING.md) lists the build dependencies for each platform.

```bash
cargo run --locked --release -p irori
```

To build the optional sign-in window, run `cargo build --locked --release -p irori-sign-in`. On Linux, this helper requires GTK 3 and WebKitGTK 4.1. Without it, Irori uses your browser.

For an optional per-user Linux desktop install from a checkout, run `packaging/install.sh`.

### With Nix

Enable flakes to build from a checkout on x86_64 Linux, aarch64 Linux or an Apple silicon Mac.

```bash
nix run                          # build and start Irori
nix build && ./result/bin/irori  # build and launch the result in ./result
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

## More information

[Architecture](docs/ARCHITECTURE.md) · [Development checks](AGENTS.md) · [Release process](docs/RELEASING.md)

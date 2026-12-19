# Linux distribution checklist

This document collects the local validation commands, submission steps, ready-to-use pull request texts, and manual maintainer tasks for distributing Irori on Flathub (Bazzite/Bazaar and Nobara Flatpak), CachyOS (source AUR, Chaotic-AUR, and CachyOS-PKGBUILDS), and Nobara/Fedora (native source RPM).

## 1. Local validation commands

Run all commands from the repository root.

### Flathub (Bazzite / Bazaar and Nobara via Flatpak)

Install `org.flatpak.Builder` once if it is not present on the host:

```bash
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.flatpak.Builder
```

Regenerate `cargo-sources.json` whenever `Cargo.lock` changes (do not commit the generated JSON):

```bash
bash packaging/flatpak/generate-cargo-sources.sh
```

Run desktop, AppStream, manifest lint, offline Flatpak build, and repository lint checks:

```bash
bash packaging/flatpak/validate.sh
```

For fast metadata and manifest checks without building:

```bash
bash packaging/flatpak/validate.sh --lint-only
```

### CachyOS (source AUR, Chaotic-AUR, and CachyOS-PKGBUILDS)

Install Arch/CachyOS packaging tools once if missing:

```bash
sudo pacman -S --needed base-devel devtools namcap nvchecker
```

Run static checks (`.SRCINFO`, flag hygiene, `nvchecker`, `namcap` on `PKGBUILD`):

```bash
bash packaging/cachyos/validate.sh --lint-only
```

Build the source split packages (`irori`, `irori-sign-in`, `irori-session`) in a clean chroot and lint every `.pkg.tar.zst` with `namcap`:

```bash
bash packaging/cachyos/validate.sh --chroot
```

To build directly on the current host with `makepkg` instead of a chroot:

```bash
bash packaging/cachyos/validate.sh --makepkg
```

### Nobara and Fedora (native source RPM)

Install RPM packaging tools on Fedora or Nobara:

```bash
sudo dnf install fedpkg mock rpmdevtools rpmlint zstd
sudo usermod -aG mock "$USER"
```

Generate the offline vendored Cargo archive for the current workspace version:

```bash
bash packaging/nobara-fedora/vendor.sh
```

Download `Source0` with `spectool`, build the SRPM with `fedpkg`, rebuild offline in `mock`, and run `rpmlint`:

```bash
# Using Nobara's mock config from a local clone of Nobara-Project/rpm-sources
bash packaging/nobara-fedora/validate.sh \
  --nobara-release 44 \
  --mock-cfg /path/to/rpm-sources/mock/nobara-44-x86_64.cfg

# Or falling back to Fedora 44 mock config
bash packaging/nobara-fedora/validate.sh --nobara-release 44
```

### Repository packaging and guardrail tests

```bash
desktop-file-validate packaging/irori.desktop
appstreamcli validate --pedantic --explain packaging/linux/app.irori.Irori.metainfo.xml
python3 -m unittest discover -s packaging -p "test_*.py" -v
python3 .github/scripts/check_agent_docs.py
```

---

## 2. Submission steps by target

### A. Flathub (`github.com/flathub/flathub`, branch `new-pr`)

Irori keeps `org.gnome.Platform//50` (`org.freedesktop.Platform//25.08` base) with `org.freedesktop.Sdk.Extension.rust-stable` (branch `25.08`, Rust `1.98.1`, satisfying MSRV `1.95`) because the optional `irori-sign-in` helper links `libwebkit2gtk-4.1.so.0` and `libgtk-3.so.0`, which `org.freedesktop.Platform` does not ship.

Steps to submit the initial PR:

1. Fork `https://github.com/flathub/flathub` and clone your fork.
2. Create a branch from `new-pr`:
   ```bash
   git checkout -b app.irori.Irori origin/new-pr
   ```
3. Pin the manifest to the latest release tag and commit using `packaging/release_manifests.py`:
   ```bash
   TAG="v1.6.7"
   COMMIT="$(git -C /path/to/irori rev-list -n 1 "$TAG")"
   python3 -c '
   from pathlib import Path
   import sys
   sys.path.insert(0, "/path/to/irori/packaging")
   import release_manifests
   manifest = Path("/path/to/irori/packaging/flatpak/app.irori.Irori.yml").read_text()
   Path("app.irori.Irori.yml").write_text(
       release_manifests.flathub("1.6.7", "irori-app/irori", "'"$COMMIT"'", manifest)
   )
   '
   bash /path/to/irori/packaging/flatpak/generate-cargo-sources.sh "$PWD/cargo-sources.json"
   ```
4. Add `flathub.json` only if restricting architectures (Irori builds on both `x86_64` and `aarch64`, so no restriction is needed).
5. Commit `app.irori.Irori.yml` and `cargo-sources.json`, push your branch, and open a PR targeting `flathub/flathub` branch `new-pr`.
6. Once Flathub creates `flathub/app.irori.Irori`, configure `FLATHUB_TOKEN` and `PUBLISH_FLATHUB=true` in repository Actions settings so `.github/workflows/publish.yml` opens update PRs automatically on each release.

#### Ready-to-paste Flathub PR description

```markdown
### Summary

Adds **Irori** (`app.irori.Irori`), a native, GPL-3.0-or-later Rust (GPUI) game launcher for Linux supporting Epic Games, GOG, Amazon Games, ZOOM Platform, itch.io, Steam discovery, emulators, and controller-first Big Picture mode.

- Upstream repository: https://github.com/irori-app/irori
- Homepage: https://irori.app
- License: GPL-3.0-or-later
- Architectures: `x86_64`, `aarch64`
- Offline build: all Rust crates are fetched via `cargo-sources.json` (`flatpak-cargo-generator.py`), and the opt-in `aria2` BitTorrent backend (`1.37.0`) is compiled from its pinned upstream tarball.

### Sandbox permission justifications (`finish-args`)

| Permission | Technical justification |
| --- | --- |
| `--share=ipc`, `--socket=wayland`, `--socket=fallback-x11`, `--socket=pulseaudio` | Native GPUI Vulkan rendering on Wayland/X11 and audio playback for launched games and Big Picture soundscape. |
| `--share=network` | Store APIs, game downloads, cloud saves, artwork, and Proton/Wine/emulator updates. |
| `--device=all` | Vulkan GPU rendering and direct evdev/hidraw gamepad access (`gilrs`) for Big Picture and launched games. |
| `--allow=multiarch`, `--allow=per-app-dev-shm` | Required for 32-bit Wine/Proton prefixes (`Compat.i386` + `GL32`) and shared memory used by games. |
| `--filesystem=home`, `--filesystem=/mnt`, `--filesystem=/media`, `--filesystem=/run/media` | Game libraries, Wine/Proton prefixes, ROM folders, save backups, and host `~/.local/share/applications` shortcuts (`crates/core/src/host.rs`) can reside anywhere in `$HOME` or on secondary drives. |
| `--filesystem=~/.var/app/com.valvesoftware.Steam` | Read and sync Flatpak Steam libraries, shortcuts, playtime, and userdata (`--filesystem=home` excludes `~/.var/app`). |
| `--filesystem=~/.var/app/{com.heroicgameslauncher.hgl,net.lutris.Lutris,io.github.Faugus.faugus-launcher,com.usebottles.bottles}:ro` | Read-only library import and discovery from other Flatpak game launchers. |
| `--talk-name=org.freedesktop.Flatpak` | Required by `crates/core/src/host.rs` (`flatpak-spawn --host`) to launch host-installed Steam, Lutris, Ludusavi, system Wine/umu, and native emulators, matching the exception granted to other game launchers (Heroic, Lutris, Bottles). |
| `--talk-name=org.freedesktop.Notifications` | Desktop notifications sent via `notify-rust` (`crates/gpui-pre-linux/src/linux/system_notifications.rs`). |
| `--talk-name=org.kde.StatusNotifierWatcher` | System tray icon via `ksni` (`crates/irori/src/tray.rs`). |
| `--talk-name=org.freedesktop.secrets` | Encrypted storage of store authentication keys via `secret-service` (`crates/secrets/src/os_keyring.rs`). |
| `--system-talk-name=org.freedesktop.login1` | System power/session queries and Big Picture power actions (`crates/services/src/power/linux.rs`, `crates/gpui-pre-linux/src/linux/platform.rs`). Sleep inhibition uses `org.freedesktop.portal.Inhibit` without extra talk-names. |
| `--talk-name=org.gnome.SessionManager`, `org.kde.Shutdown`, `org.kde.ksmserver`, `org.xfce.SessionManager` | Big Picture log-out menu integration across GNOME/MATE/Cinnamon, KDE Plasma, and Xfce (`crates/services/src/power/linux.rs`). |
| `--talk-name=org.kde.KWin`, `--talk-name=org.kde.KWin.ScreenShot2` | Switching/focusing running game windows from Big Picture on Plasma Wayland (`crates/services/src/game_window/linux.rs`) and in-game screenshot capture (`crates/services/src/capture/linux.rs`, paired with `X-KDE-DBUS-Restricted-Interfaces` in `irori.desktop`). |

### Checklist

- [x] `desktop-file-validate packaging/irori.desktop` passes
- [x] `appstreamcli validate --pedantic --explain packaging/linux/app.irori.Irori.metainfo.xml` passes
- [x] Offline build via `flathub-build` (`org.flatpak.Builder --sandbox`) succeeds with `cargo-sources.json`
- [x] `flatpak-builder-lint` on `appstream`, `manifest`, and `repo` passes with zero errors (warnings only: `finish-args-flatpak-spawn-access` and `runtime-update-available-to-org.gnome.Platform-51`)
- [ ] Confirm reviewer sign-off on `finish-args-flatpak-spawn-access` (`org.freedesktop.Flatpak`) and `org.kde.KWin`
```

Note on GNOME runtime version: `flatpak-builder-lint` currently reports a non-blocking warning (`runtime-update-available-to-org.gnome.Platform-51`). Upgrading from `org.gnome.Platform//50` to `51` should be done in a synchronized PR updating `packaging/flatpak/app.irori.Irori.yml` (`Compat.i386//26.08`, `GL32`), `.github/workflows/release.yml` (`flatpak-github-actions:gnome-51`), and `crates/services/src/mangohud/install.rs`.

#### Flathub verified badge and Bazzite Curated (`ublue-os/flatpak-tracker`)

1. Verified badge on Flathub: after Flathub accepts the app, open the Flathub developer portal for `app.irori.Irori`, choose website verification for `irori.app`, copy the verification token, commit it at `website/public/.well-known/org.flathub.VerifiedApps.txt`, deploy the website, and confirm `curl -fsSI https://irori.app/.well-known/org.flathub.VerifiedApps.txt` returns HTTP 200.
2. Bazzite Curated (`ublue-os/flatpak-tracker` and Bazaar): `packaging/linux/app.irori.Irori.metainfo.xml` already provides reverse-DNS ID, SPDX license, dark and light screenshots, branding colors, OARS rating, release notes, and `<url type="donation">https://github.com/sponsors/countradooku</url>` (checked by `ublue-os/flatpak-tracker`). Once `app.irori.Irori` is live and verified on Flathub using a current runtime (`org.gnome.Platform//50`), you can propose it for Bazzite's Bazaar curated gaming list in Universal Blue / Bazzite channels.

---

### B. AUR source package (`irori`) and Chaotic-AUR

`packaging/cachyos/PKGBUILD` compiles `irori`, `irori-sign-in`, and `irori-session` from source without touching `CFLAGS`, `CXXFLAGS`, `LDFLAGS`, or `RUSTFLAGS` (and without `target-cpu=native`), keeping `irori-bin` completely separate.

Steps to publish `irori` on the AUR:

1. Validate locally:
   ```bash
   bash packaging/cachyos/validate.sh --chroot
   ```
2. Clone the empty AUR package base (requires an AUR account with SSH key registered):
   ```bash
   git clone ssh://aur@aur.archlinux.org/irori.git /tmp/aur-irori
   cp packaging/cachyos/PKGBUILD /tmp/aur-irori/PKGBUILD
   cd /tmp/aur-irori
   makepkg --printsrcinfo > .SRCINFO
   git add PKGBUILD .SRCINFO
   git commit -m "Initial upload: irori 1.6.7"
   git push -u origin master
   ```
3. Request inclusion in Chaotic-AUR (`https://github.com/chaotic-aur/packages` or `chaotic-aur/pkgbuilds` issue tracker):
   - Open a package request issue referencing `https://aur.archlinux.org/packages/irori` (Chaotic-AUR builds directly from AUR source packages, not `-bin`).
   - Confirm that `irori` builds cleanly in a standard Arch chroot with `makepkg` and passes `namcap`.

---

### C. Future PR in `CachyOS/CachyOS-PKGBUILDS`

CachyOS prefers source-built packages (so its builders apply `x86-64-v3` and `x86-64-v4` `RUSTFLAGS`/`CFLAGS` from `/etc/makepkg.conf`) and expects a stable track record on the AUR before accepting new packages into official CachyOS repositories.

Directory structure ready for a future PR against `https://github.com/CachyOS/CachyOS-PKGBUILDS`:

```text
irori/
  PKGBUILD
  .SRCINFO
  .nvchecker.toml
```

Preparation steps once `irori` has stable AUR history and user adoption:

1. Fork `CachyOS/CachyOS-PKGBUILDS` and create directory `irori/`.
2. Copy `packaging/cachyos/PKGBUILD` and `packaging/cachyos/.nvchecker.toml` into `irori/`.
3. Generate `irori/.SRCINFO` with `makepkg --printsrcinfo > .SRCINFO`.
4. Run `nvchecker --file irori/.nvchecker.toml` and `bash packaging/cachyos/validate.sh --chroot` to confirm zero `namcap` errors and clean `x86-64-v3`/`v4` flag inheritance.
5. Open a PR citing the AUR package history, Chaotic-AUR build track record, and clean `namcap` output.

---

### D. Nobara (`Nobara-Project/rpm-sources`) and Fedora

Flathub already covers Nobara's Flatpak software center. For native `dnf` installation in Nobara, coordinate with the Nobara maintainers on Discord before opening a PR to `https://github.com/Nobara-Project/rpm-sources`.

#### Ready-to-paste message for the Nobara Discord

```text
Hi team, I maintain Irori (https://irori.app / https://github.com/irori-app/irori), a native GPL-3.0-or-later Rust (GPUI) game launcher for Linux (Epic, GOG, Amazon, ZOOM, itch.io, Steam discovery, emulators, and Big Picture mode).

Before opening a PR to Nobara-Project/rpm-sources, would you be open to carrying a source-built `irori` RPM (split into `irori`, optional `irori-sign-in` for WebKitGTK, and optional `irori-session` for standalone Wayland Big Picture)?

We already prepared a `fedpkg`/`mock`-compatible `irori.spec` that builds completely offline using a locked `cargo vendor` tarball (so `mock` needs no network access) and validates both `.desktop` and AppStream metadata in `%check`. Happy to maintain updates or stick to Flathub + Copr if you prefer keeping rpm-sources focused on Nobara core packages.
```

#### Note on Nobara/Copr vs Fedora official repositories

- Nobara (`Nobara-Project/rpm-sources`) and Fedora Copr: `packaging/nobara-fedora/irori.spec` with `Source1` (`irori-<version>-vendor.tar.zst`, produced by `packaging/nobara-fedora/vendor.sh`) is the practical, reproducible way to build offline in `mock`.
- Fedora official repositories: Fedora packaging guidelines forbid vendored Rust dependencies (`rust2rpm` unbundling policy) without an explicit FESCo exception. Submitting directly to Fedora official repos would require packaging and maintaining hundreds of missing `rust-*` crates (including Irori's local `[patch.crates-io]` forks of `gpui-pre*` and `gilrs*`) and unbundling `rusqlite`, `libmimalloc-sys`, `zstd-sys`, and `xz2`.

---

## 3. Manual maintainer action items

1. Flathub account and initial submission: open the `new-pr` pull request on `flathub/flathub` and respond to reviewer questions on `org.freedesktop.Flatpak` and `org.kde.KWin`.
2. Domain verification for `irori.app`: once Flathub generates the verification token, commit `website/public/.well-known/org.flathub.VerifiedApps.txt` and deploy the site (currently HTTP 404).
3. Screenshots review: all 7 URLs in `packaging/linux/app.irori.Irori.metainfo.xml` return HTTP 200; verify they reflect the current v1.6.7 UI before Flathub review.
4. AUR account and `irori` upload: create the `irori` package base on `aur.archlinux.org` (distinct from `irori-bin`), run `bash packaging/cachyos/validate.sh --chroot` once `devtools` and `namcap` are installed, and submit the Chaotic-AUR request.
5. CachyOS-PKGBUILDS follow-up: after `irori` accumulates stable releases on the AUR, open the PR in `CachyOS/CachyOS-PKGBUILDS`.
6. Nobara coordination and mock test: test `bash packaging/nobara-fedora/validate.sh` on Fedora/Nobara with `fedpkg`, `mock`, and `rpmlint`, and post the Discord inquiry before opening a PR in `Nobara-Project/rpm-sources`.
7. Repository CI variables and secrets: enable `PUBLISH_FLATHUB` (`FLATHUB_TOKEN`), `PUBLISH_AUR` (`AUR_SSH_PRIVATE_KEY`, `AUR_COMMIT_EMAIL`), and `PUBLISH_COPR` (`COPR_CONFIG`, `COPR_PROJECT`) when ready for automated release publishing.

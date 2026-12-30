---
name: irori-packaging
description: Runtime and build dependency rules for Irori's Nix flake and distro packages (Flathub, CachyOS/AUR, Nobara/Fedora). Read before adding an external program, a system library, a `-sys` crate, a test dependency, or a file under `packaging/`.
---

# Irori Packaging and Dependencies

Irori ships through `flake.nix` (`nix/irori-unwrapped.nix`, `nix/irori.nix`), `packaging/flatpak/app.irori.Irori.yml`, `packaging/cachyos/PKGBUILD`, `packaging/nobara-fedora/irori.spec`, and the release archives (`packaging/package.py`). A dependency that only exists on the developer's machine breaks every one of them silently, so each change below lands together with its packaging.

## External Programs

- Look programs up through `irori_core_io::host::find_program`, `find_preferred_program`, or `CommandSpec::new` with a literal name, so `packaging/test_nix_packaging.py` can inventory them.
- A program Irori needs for a feature to work goes on the wrapper `PATH` in `nix/irori-unwrapped.nix` (one line with a short reason) and in `NIX_PATH` in `packaging/test_nix_packaging.py`; add it to the Flatpak modules or `depends`/`optdepends`/`Requires`/`Recommends` of the other packages as fits.
- A program the user installs on purpose (`gamescope`, `mangohud`, Steam, Flatpak) goes in `USER_INSTALLED`, and the UI must say what is missing instead of failing; base system tools go in `HOST_BASE`, Windows and macOS programs in `OTHER_OS`.
- Keep `umu-launcher` and the Steam runtime wrapper behind `isx86_64` until the flake's `nixos-unstable` pin evaluates them for `aarch64-linux` (`nix flake check --no-build --all-systems`).

## Libraries and Build Inputs

- A new `-sys` crate or `pkg-config` probe needs the library in `buildInputs` of `nix/irori-unwrapped.nix` (the dev shell inherits them) and in `BuildRequires`/`makedepends` of the Fedora and Arch packages.
- A library loaded at runtime with `dlopen` (GL, Vulkan, Wayland) goes in the `patchelf --add-rpath` list in `postFixup`, not `buildInputs`.
- Libraries that Wine or native games load belong in `extraLibraries` of `nix/irori.nix`.

## Files Under `packaging/`

- Renaming or adding a desktop file, icon, metainfo file, or session file updates `postInstall` in `nix/irori-unwrapped.nix`, `nix/irori.nix`, the Flatpak manifest, and the path lists in `.github/scripts/ci_changes.py`; `packaging/test_nix_packaging.py` fails on a path the Nix files no longer find.
- The Nix source is a `lib.fileset`: a file read at build time (`include_str!`, `include_bytes!`, build scripts) outside `assets/`, `crates/`, and `packaging/` must be added to it.

## Tests in the Nix Sandbox

- `nix build .#checks.x86_64-linux.irori-unwrapped` runs the workspace suite with `cargo nextest` and the `ci` profile, without network, without a writable `$HOME` or XDG folders, and without a display.
- A test that needs a program or data at run time adds it to `nativeCheckInputs` (today `cacert` for the platform TLS verifier, `perl` and `procps` for process tests), never to the runtime `PATH`.
- A test failing only there reaches the network, the real home folder, or host state (disk space, installed programs, CPU architecture): fix the test so it is hermetic, or derive its expectation from the host (`Host::current()`, `flatpak::is_available()`), instead of skipping it.

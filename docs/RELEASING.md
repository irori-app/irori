<p align="center">
  <img alt="Irori" src="../assets/brand/irori-glyph.svg" height="56">
</p>

<h1 align="center">Releasing Irori</h1>

<p align="center"><b>From git tag to signed packages across Linux, macOS, and Windows.</b></p>

<p align="center">
  <a href="#cutting-a-release"><b>Cut a Release</b></a> ·
  <a href="#release-artifacts"><b>Artifacts</b></a> ·
  <a href="#automated-and-hardware-qa-checklist"><b>QA Checklist</b></a> ·
  <a href="#one-time-channel-setup"><b>Channel Setup</b></a>
</p>

```mermaid
flowchart LR
    T["Push tag (vX.Y.Z)"] --> R["release.yml (Build, Smoke, SBOM, SLSA)"]
    R --> D["Draft GitHub Release"]
    D --> Q["Hardware QA Matrix"]
    Q --> P["Publish Release"]
    P --> C["publish.yml (Repos, Flathub, Brew, Scoop, winget)"]
```

Two GitHub Actions workflows handle releases:

- [`.github/workflows/release.yml`](../.github/workflows/release.yml) builds every package on a `vX.Y.Z` tag, verifies install and startup, and creates a draft release with `SHA256SUMS`, a CycloneDX SBOM, and SLSA build attestations. Manual `workflow_dispatch` runs and PRs labeled `run-release-matrix` run the full matrix without publishing.
- [`.github/workflows/publish.yml`](../.github/workflows/publish.yml) runs when the draft is published and pushes to each enabled channel (channels stay off unless their repository variable is `true`, so forks skip publishing cleanly).

`packaging/release_manifests.py` generates channel manifests (AUR `PKGBUILD`, Homebrew cask, Scoop, COPR, winget, Flathub), tested on code PRs via `packaging/test_release_manifests.py`. PRs labeled `run-release-matrix` also verify `packaging/copr/build.sh`, `packaging/arch/build.sh`, Windows `/CHANNEL=winget`, Flatpak bundle builds, and Scoop zip layout.

### How Updates Work (`crates/app-update`)

Update delivery matches how Irori was installed (`crates/app-update/src/lib.rs`):

| Install type | Update path |
| --- | --- |
| Package managers (`apt`, `dnf`, `zypper`, `pacman`, `flatpak`, `winget`, `brew`, `scoop`) | Never overwrites managed files directly. Linux opens a static command in your terminal (`crates/app-update/src/app_update/terminal.rs`); Windows winget (`Channel=winget` in `install.ini`) offers `winget upgrade`. |
| Standalone (AppImage, Linux `--user` tarball, macOS `.app`, Windows setup/portable) | Verifies `SHA256SUMS` and applies staged updates with rollback via `irori --apply-update` (`crates/app-update/src/self_update.rs`). |

## Cutting a Release

1. Audit `git log` since the last tag and update `website/` and [README.md](../README.md) whenever features, screens, or install channels changed. Merge before tagging so [irori.app](https://irori.app) stays in sync.
2. Bump `version` in root `Cargo.toml` and add the matching `<release>` entry in `packaging/linux/app.irori.Irori.metainfo.xml`. Merge to `main`.
3. Tag `main` and push: `git tag vX.Y.Z && git push origin vX.Y.Z` (`release.yml` fails if tag and `Cargo.toml` differ).
4. Download the draft artifacts and complete the QA checklist below.
5. Generate release notes with `git-cliff` (`cliff.toml`): `git-cliff --unreleased --tag vX.Y.Z --strip header` (or `--output CHANGELOG.md`), attach the QA matrix, and publish the draft release to trigger `publish.yml`.

To re-run channel publishing for an existing tag, trigger **Publish** via `workflow_dispatch` with that tag.

## Release Artifacts

| File | Built on | Signing |
| --- | --- | --- |
| `Irori-X.Y.Z-linux.tar.gz`, `-linux-arm64.tar.gz` | Ubuntu 22.04 (`x86_64`, `arm64`) | `SHA256SUMS` + SLSA |
| `Irori-X.Y.Z-x86_64.AppImage`, `-aarch64.AppImage` (+ `.zsync`) | Ubuntu 22.04 (`x86_64`, `arm64`) | `SHA256SUMS` + SLSA |
| `irori_X.Y.Z-1_amd64.deb`, `irori-sign-in_X.Y.Z-1_amd64.deb` (+ `_arm64.deb`) | Ubuntu 22.04 (`x86_64`, `arm64`) | GPG-signed `apt` repo |
| `irori-X.Y.Z-1.x86_64.rpm`, `irori-sign-in-X.Y.Z-1.x86_64.rpm` (+ `.aarch64.rpm`) | Ubuntu 22.04 (`x86_64`, `arm64`) | GPG-signed `dnf` repo |
| `irori-X.Y.Z-1-x86_64.pkg.tar.zst`, `irori-sign-in-X.Y.Z-1-x86_64.pkg.tar.zst` | Arch Linux (`x86_64`) | GPG-signed `pacman` repo |
| `Irori-X.Y.Z-linux.flatpak`, `-linux-arm64.flatpak` | GNOME 50 SDK (`x86_64`, `arm64`) | Signed by Flathub |
| `Irori-X.Y.Z-macos-arm64.dmg`, `-x86_64.dmg` (+ `.zip`) | macOS 15 (`arm64`, `intel`) | Apple Developer ID + notarized |
| `Irori-X.Y.Z-windows-setup.exe`, `.zip`, `-portable.zip` | Windows Server 2022 (`x64`) | SignPath (when enabled) |
| `Irori-X.Y.Z-windows-arm64-setup.exe`, `.zip`, `-portable.zip` | Windows 11 (`arm64`) | SignPath (when enabled) |

AppImage tooling in `.github/workflows/release.yml` pins `sharun` `v0.8.1` (`sharun-<arch>-lite`), `uruntime` `v0.8.5` (`uruntime-appimage-squashfs-lite-<arch>`), and `cross-libc-dlopen` `v0.2.13` (`<arch>-cross-libc-dlopen.so`) with SHA-256 verification (paired with host `mksquashfs` and `zsyncmake`); update URLs and hashes together when bumping them. `irori-sign-in` stays unwrapped inside the AppImage so it uses host WebKitGTK/GTK3 and falls back to the system browser when absent.

## Automated and Hardware QA Checklist

Attach a copy of this checklist to every release note, marking each target as tested or `Not tested on physical hardware`.

### Automated Checks

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings`
- [ ] `xvfb-run -a cargo test --locked --workspace --no-fail-fast --profile ci`
- [ ] `cargo deny check`
- [ ] `python3 -m unittest discover -s packaging -p "test_*.py"`
- [ ] `python3 -m unittest discover -s .github/scripts -p "test_*.py"` and `python3 .github/scripts/check_agent_docs.py`
- [ ] `appstreamcli validate --pedantic --explain packaging/linux/app.irori.Irori.metainfo.xml`
- [ ] `flatpak-builder-lint appstream packaging/linux/app.irori.Irori.metainfo.xml` and `flatpak-builder-lint manifest packaging/flatpak/app.irori.Irori.yml` (generate `packaging/flatpak/cargo-sources.json` via `flatpak-cargo-generator.py` first, then remove the untracked JSON)
- [ ] `sha256sum -c SHA256SUMS` and `gh attestation verify <artifact> --repo irori-app/irori`

### Physical Hardware Smoke Matrix

| Platform | Target / Package | Status | Notes |
| --- | --- | --- | --- |
| 🐧 Linux (Wayland / X11) | AppImage / tarball / `.deb` / `.rpm` / Arch | Not tested yet | Distro, compositor, GPU, `16:9` / `21:9` / `32:9` |
| 🐧 Linux (Flatpak) | `.flatpak` (`x86_64`) | Not tested yet | `flatpak-spawn --host`, tray, game launch |
| 🎮 Steam Deck (`1280x800` `16:10`) | `.flatpak` or AppImage in Game Mode | Not tested yet | Big Picture auto-open, 100%-200% scale, D-pad focus |
| 🍎 macOS (Apple Silicon) | Signed and notarized `.dmg` | Not tested yet | Gatekeeper, CrossOver / GPTK / Wine launch |
| 🍎 macOS (Intel) | Signed and notarized `.dmg` | Not tested yet | Or `Not tested on physical hardware` |
| 🪟 Windows 11 (`x64`) | Setup `.exe` and portable `.zip` | Not tested yet | Per-user install, `irori://` handler, clean uninstall |
| 🪟 Windows 11 (`arm64`) | `windows-arm64-setup.exe` | Not tested on physical hardware | CI smoke only unless physically tested |

### Core Smoke Scenarios

1. Cold-start from a clean `IRORI_HOME`; check rendering, OS locale selection across all shipped languages, and tray behavior.
2. Connect a store (or scan local Steam); verify cover decoding, search, filters, and `~0%` idle CPU.
3. Launch and stop a game; verify playtime tracking and clean child-process teardown.
4. Exercise Downloads: pause/resume a chunked install across restart, test direct HTTP auto-extract, and confirm opt-in `aria2c` BitTorrent stops at 100% with zero seeding and exits on quit.
5. Open Big Picture (`Ctrl+Shift+B`) and verify gamepad/keyboard navigation across shelves, OSK search, and Game Details.

## Community catalog trust

Set the Actions repository variable `IRORI_ADDONS_ROOT_JSON` to the reviewed **public** `RootPayload` JSON before packaging the client. Use the payload itself, with version, issue and expiry times, threshold, root keys and catalog keys. Obtain it through the release maintainers and verify the public keys independently. Never supply a signing secret, an arbitrary server response or a signed rotation envelope as the initial value. Source builds can set the same variable at compile time.

In repository settings, open **Secrets and variables → Actions → Variables**. If the catalog team has not issued public metadata, leave the variable unset. Packaging reports a warning and new profiles support local files. Obtain the first trusted copy out of band before enabling the remote catalog. An unavailable repository or unverified download cannot establish that trust.

The version job rejects an envelope, additional fields or malformed public metadata before packaging starts. With a configured root the Linux x86-64 job tests the embedded value against the client in an empty directory. It checks validity, active keys and the rotation threshold. These checks do not authenticate the source of the first root.

The isolated Flatpak build needs its own build environment. Both architectures run `python3 packaging/catalog_root.py --flatpak` in a disposable checkout. This sets one build variable in the Irori module without changing runtime permissions. Never commit the generated manifest. For an offline rehearsal use an isolated checkout with reviewed public metadata in the build environment and run the following checks before packaging.

```sh
python3 packaging/catalog_root.py
cargo test --locked --profile ci -p irori-packs --lib catalog::tests::release_root_can_bootstrap -- --exact
```

Start the release candidate with an empty profile. Check that the signed catalog opens, the selected item matches its download and the trust store records the sequence. Repeat with a rotated profile. Check that a build without the variable on a clean profile explains the missing keys and still imports local files. A runtime environment override has no effect.

## One-Time Channel Setup

Configure repository secrets under *Settings -> Secrets and variables -> Actions -> Secrets* and boolean flags under *Variables*. Never commit keys or tokens.

<details>
<summary><b>🍎 macOS signing and notarization</b></summary>

Only `v*` tag builds access signing secrets: `MACOS_CERTIFICATE_P12`, `MACOS_CERTIFICATE_PASSWORD`, `MACOS_SIGN_IDENTITY`, `APPLE_API_KEY_P8`, `APPLE_API_KEY_ID`, and `APPLE_API_ISSUER_ID`.

</details>

<details>
<summary><b>🪟 Windows signing (SignPath Foundation)</b></summary>

[SignPath Foundation](https://signpath.org) provides free open-source code signing using Irori's Code Signing Policy ([`SECURITY.md#code-signing-policy`](../SECURITY.md#code-signing-policy) and `/code-signing/`):

1. Create a SignPath account and accept the OSS organization invitation before confirming the CI user's email address.
2. Create project `irori`, trust this repository's GitHub Actions, and configure policy `release-signing`.
3. Add the two XML artifact configurations from this repo (both expect `<zip-file>` roots and product name `Irori`; verified by `packaging/test_signpath.py`):
   - `executables`: `.signpath/artifact-configurations/executables.xml` (`irori.exe`, `irori-sign-in.exe`)
   - `installer`: `.signpath/artifact-configurations/installer.xml` (`Irori-*-windows*-setup.exe`)
4. Set secret `SIGNPATH_API_TOKEN` and variable `SIGNPATH_ORGANIZATION_ID`.
5. While SignPath is still on the test certificate, also set repository variable `SIGNPATH_TEST_CERTIFICATE=true` so the workflow accepts the untrusted SignPath test root chain while verifying that a signature is attached. Inspect the first signed draft, ask SignPath to issue the production certificate, and delete `SIGNPATH_TEST_CERTIFICATE` once production signing is active so strict `Valid` chain verification is enforced.

</details>

<details>
<summary><b>🐧 Linux package repositories (packages.irori.app)</b></summary>

Served via GitHub Pages (`packaging/install-linux.sh` and `publish.yml`): verify `irori.app` under Organization Pages, point `CNAME packages` to `irori-app.github.io`, allow `v*` tags on `github-pages`, export a dedicated `rsa4096` key (`gpg --quick-gen-key "Irori packages" rsa4096 sign never`) into `PACKAGES_GPG_PRIVATE_KEY`, and set `PUBLISH_PACKAGE_REPOSITORIES=true`.

</details>

<details>
<summary><b>📦 AUR, Homebrew, Scoop, winget, COPR, and Flathub</b></summary>

- AUR (`irori-bin`, `irori-sign-in-bin`): set `AUR_SSH_PRIVATE_KEY`, `AUR_COMMIT_EMAIL`, and `PUBLISH_AUR=true`.
- Homebrew and Scoop (`<owner>/homebrew-tap`, `<owner>/scoop-bucket`): add write deploy keys `HOMEBREW_TAP_DEPLOY_KEY` and `SCOOP_BUCKET_DEPLOY_KEY`, then set `PUBLISH_HOMEBREW=true` and `PUBLISH_SCOOP=true`.
- winget (`Irori.Irori` with `/CHANNEL=winget`): fork `microsoft/winget-pkgs`, set `WINGET_TOKEN` (`public_repo`), and set `PUBLISH_WINGET=true`.
- Fedora COPR: create the COPR project with `x86_64` and `aarch64` chroots, set `COPR_CONFIG` and `COPR_PROJECT`, and set `PUBLISH_COPR=true`.
- Flathub (`flathub/app.irori.Irori` from `packaging/flatpak/app.irori.Irori.yml`): add `.well-known/org.flathub.VerifiedApps.txt` under `website/public/`, set `FLATHUB_TOKEN`, and set `PUBLISH_FLATHUB=true`.

</details>

<details>
<summary><b>ScreenScraper developer key</b></summary>

Documented exception to the repository secret policy: `crates/extras/src/screenscraper/credentials.rs` ships an obfuscated application identifier (`EMBEDDED_DEVID` and `EMBEDDED_DEVPASSWORD`, never `DebugPassword`) so Flathub, Nix, and source builds work out of the box with each user's own free ScreenScraper account. The application key only identifies Irori; daily request quotas and thread limits are enforced per user account (`ssid` / `sspassword`).

For key rotation without a source change, `v*` tag builds in `release.yml` also accept optional repository secrets `IRORI_SCREENSCRAPER_DEVID` and `IRORI_SCREENSCRAPER_DEVPASSWORD`, which override the built-in key at compile time. Users can also supply a runtime override under *Settings -> Advanced -> Media* (sealed in `<config>/screenscraper_dev.json`).

</details>

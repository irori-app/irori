# Releasing Irori

Two GitHub Actions workflows build and publish Irori releases:

- `.github/workflows/release.yml` builds every package and verifies that it installs and starts. Pushing a `vX.Y.Z` tag runs it and produces a draft GitHub release containing all packages, `SHA256SUMS`, CycloneDX SBOM, and SLSA build attestations. Manual `workflow_dispatch` runs and pull requests labeled `run-release-matrix` execute the full matrix without publishing.
- `.github/workflows/publish.yml` runs when a draft release is published and dispatches artifacts to each enabled package channel. Every channel stays off until its repository variable is `true`, so forks without release secrets skip publishing cleanly.

`packaging/release_manifests.py` generates channel manifests from the release files (AUR `PKGBUILD`, Homebrew cask, Scoop manifest, COPR spec, winget manifests, and Flathub manifest), tested on every code PR via `packaging/test_release_manifests.py`. Pull requests labeled `run-release-matrix` also verify the COPR source RPM (`packaging/copr/build.sh`), AUR `makepkg --printsrcinfo` (`packaging/arch/build.sh`), Windows winget `/CHANNEL=winget` installer switch, Flatpak bundle build, and Scoop zip layout.

### How application updates work (`crates/app-update`)

Update delivery matches how Irori was installed (`crates/app-update/src/lib.rs`):

- Package-manager installs (`apt`, `dnf`, `zypper`, `pacman`, `flatpak`, `winget`, `brew`, `scoop`) never overwrite managed files directly; Linux package-manager installs offer one-click interactive handoff in the user's terminal emulator (`crates/app-update/src/app_update/terminal.rs`), and Windows winget installs (`Channel=winget` in `install.ini`) offer `winget upgrade`.
- Standalone installs (Linux AppImage, Linux `--user` tarball under `~/.local`, macOS `.app`, Windows `windows-setup.exe`, Windows `.zip`, and Windows portable `.zip`) verify SHA-256 checksums against `SHA256SUMS` and apply staged updates with rollback via `irori --apply-update` (`crates/app-update/src/self_update.rs`).

## Cutting a Release

1. Audit `git log` since the previous tag and update `website/` (screenshots, feature pages, comparisons, install tabs) and `README.md` whenever user-facing capabilities, UI screens, or packaging channels changed. Merge the website/docs PR before publishing the release so `https://irori.app` stays synchronized.
2. Bump `version` in root `Cargo.toml` and add the matching `<release>` entry in `packaging/linux/app.irori.Irori.metainfo.xml`. Merge to `main`.
3. Tag `main` and push the tag: `git tag v1.5.0 && git push origin v1.5.0`. `release.yml` fails if the tag and `Cargo.toml` version differ.
4. Download the draft release artifacts and complete the Automated and Hardware QA Checklist below.
5. Generate release notes with `git-cliff` (`cliff.toml`): `git-cliff --unreleased --tag v1.5.0 --strip header` (or `git-cliff --tag v1.5.0 --output CHANGELOG.md`), attach the completed QA matrix to the draft notes, and publish the draft release to trigger `publish.yml`.

To re-run channel publishing for an existing tag, trigger **Publish** manually via `workflow_dispatch` with that tag.

## Release Artifacts

| File | Built on | Signed when |
| --- | --- | --- |
| `Irori-X.Y.Z-linux.tar.gz`, `Irori-X.Y.Z-linux-arm64.tar.gz` | Ubuntu 22.04 (`x86_64`, `arm64`) | Unsigned tarball (covered by `SHA256SUMS` + SLSA) |
| `Irori-X.Y.Z-x86_64.AppImage`, `Irori-X.Y.Z-aarch64.AppImage` (plus `.AppImage.zsync`) | Ubuntu 22.04 (`x86_64`, `arm64`) | Unsigned AppImage (covered by `SHA256SUMS` + SLSA) |
| `irori_X.Y.Z-1_amd64.deb`, `irori-sign-in_X.Y.Z-1_amd64.deb` (and `_arm64.deb`) | Ubuntu 22.04 (`x86_64`, `arm64`) | `apt` repository metadata is GPG-signed |
| `irori-X.Y.Z-1.x86_64.rpm`, `irori-sign-in-X.Y.Z-1.x86_64.rpm` (and `.aarch64.rpm`) | Ubuntu 22.04 (`x86_64`, `arm64`) | GPG-signed when published to the `dnf` repository |
| `irori-X.Y.Z-1-x86_64.pkg.tar.zst`, `irori-sign-in-X.Y.Z-1-x86_64.pkg.tar.zst` | Arch Linux (`x86_64`) | GPG-signed when published to the `pacman` repository |
| `Irori-X.Y.Z-linux.flatpak`, `Irori-X.Y.Z-linux-arm64.flatpak` | GNOME 50 SDK (`x86_64`, `arm64`) | Signed by Flathub on official Flathub builds |
| `Irori-X.Y.Z-macos-arm64.dmg` / `-x86_64.dmg` (and `.zip`) | macOS 15 (`macos-15`, `macos-15-intel`) | `MACOS_*` secrets; notarized when `APPLE_*` secrets are set |
| `Irori-X.Y.Z-windows-setup.exe`, `Irori-X.Y.Z-windows.zip`, `Irori-X.Y.Z-windows-portable.zip` | Windows Server 2022 (`x64`) | SignPath is configured |
| `Irori-X.Y.Z-windows-arm64-setup.exe`, `Irori-X.Y.Z-windows-arm64.zip`, `Irori-X.Y.Z-windows-arm64-portable.zip` | Windows 11 (`arm64`) | SignPath is configured |

AppImage tooling in `.github/workflows/release.yml` pins `appimagetool` `1.9.1` and type-2 runtime `20251108` with SHA-256 verification; update URLs and hashes together when bumping them.

## Automated and Hardware QA Checklist

Attach a copy of this checklist to every GitHub release note, marking each physical target as tested or `Not tested on physical hardware`.

### Automated supply-chain and lint checks

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings`
- [ ] `xvfb-run -a cargo test --locked --workspace --no-fail-fast --profile ci`
- [ ] `cargo deny check`
- [ ] `python3 -m unittest discover -s packaging -p "test_*.py"`
- [ ] `python3 -m unittest discover -s .github/scripts -p "test_*.py"` and `python3 .github/scripts/check_agent_docs.py`
- [ ] `appstreamcli validate --pedantic --explain packaging/linux/app.irori.Irori.metainfo.xml`
- [ ] `flatpak-builder-lint appstream packaging/linux/app.irori.Irori.metainfo.xml` and `flatpak-builder-lint manifest packaging/flatpak/app.irori.Irori.yml` (in a clean checkout, generate `packaging/flatpak/cargo-sources.json` from `Cargo.lock` with `flatpak-cargo-generator.py` first as in `.github/workflows/release.yml`, then remove the untracked JSON afterward)
- [ ] `sha256sum -c SHA256SUMS` and `gh attestation verify <artifact> --repo irori-app/irori`

### Physical hardware smoke matrix

| Platform | Target / Package | Status | Tester & notes |
| --- | --- | --- | --- |
| Linux (Wayland / X11) | AppImage / tarball / `.deb` / `.rpm` / Arch | Not tested yet | Record distro, compositor, GPU, `16:9` and `21:9` layout |
| Linux (Flatpak) | `.flatpak` bundle (`x86_64`) | Not tested yet | Verify `flatpak-spawn --host`, tray, and game launch |
| Steam Deck (`1280x800` `16:10`) | `.flatpak` or AppImage in Game Mode | Not tested yet | Verify Big Picture auto-open, 100%-200% scale, and D-pad focus |
| macOS (Apple Silicon) | Signed and notarized `.dmg` | Not tested yet | Verify Gatekeeper, CrossOver/GPTK/Wine launch |
| macOS (Intel) | Signed and notarized `.dmg` | Not tested yet | Or mark `Not tested on physical hardware` |
| Windows 11 (`x64`) | Setup `.exe` and portable `.zip` | Not tested yet | Verify per-user install, `irori://` handler, and clean uninstall |
| Windows 11 (`arm64`) | `windows-arm64-setup.exe` | Not tested on physical hardware | CI install smoke only unless physically verified |

### Core smoke scenarios on each tested machine

1. Cold-start from a clean `IRORI_HOME` and verify window rendering, OS locale selection across the 19 shipped languages, and tray integration.
2. Connect at least one store (or scan local Steam games) and verify cover decoding, search, filters, and idle CPU settling to ~0%.
3. Launch and stop a game, confirming playtime recording and clean child-process teardown.
4. Exercise Downloads: pause/resume a chunked store install across an app restart, test a direct HTTP archive download with auto-extract, and verify opt-in `aria2c` BitTorrent stops at 100% with zero seeding and exits on quit.
5. Toggle Big Picture (`Ctrl+Shift+B`) and verify controller/keyboard navigation across shelves, OSK search, and Game Details.

## One-Time Channel Setup

Configure repository secrets under *Settings -> Secrets and variables -> Actions -> Secrets* and boolean flags under *Variables*. Never commit keys or tokens.

### macOS signing and notarization

Only `v*` tag builds access signing secrets (`MACOS_CERTIFICATE_P12`, `MACOS_CERTIFICATE_PASSWORD`, `MACOS_SIGN_IDENTITY`, `APPLE_API_KEY_P8`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER_ID`).

### Windows signing (SignPath)

[SignPath Foundation](https://signpath.org) signs open-source projects for free,
and has accepted Irori. The code signing policy it requires is the website's
`/code-signing/` page. To set it up:

1. Create a SignPath account and accept the invitation to the OSS organization
   first, and only then confirm the CI user's email address: the confirmation
   can't go through before the invitation is accepted.
2. Create a project with the slug `irori`, with this repository's GitHub
   Actions as its trusted build system, and a signing policy `release-signing`.
3. Add two artifact configurations, pasting the XML kept in this repository
   (GitHub hands every artifact over as a zip, so both have a `<zip-file>` root):
   - `executables`: `.signpath/artifact-configurations/executables.xml`, signs
     `irori.exe` and `irori-sign-in.exe`;
   - `installer`: `.signpath/artifact-configurations/installer.xml`, signs the
     `Irori-*-windows*-setup.exe` of either architecture.

   Both sign only files whose version details name the product `Irori`. When
   one changes here, paste it into SignPath too; `packaging/test_signpath.py`
   checks that they match what `release.yml` uploads.
4. Set secret `SIGNPATH_API_TOKEN` and variable `SIGNPATH_ORGANIZATION_ID`.
5. Until SignPath imports the production certificate, requests are signed with
   its self-signed test certificate. The release stays a draft, so check the
   Windows packages of the first signed release before publishing it (or delete
   the draft), then ask SignPath to review the setup and order the production
   certificate. Nothing in this repository changes when it arrives.

### `apt`, `dnf`, `zypper`, and `pacman` repositories (`packages.irori.app`)

Served via GitHub Pages (`packaging/install-linux.sh` and `publish.yml`). Verify `irori.app` under Organization Pages, point `CNAME packages` to `irori-app.github.io`, allow `v*` tags on the `github-pages` environment, export a dedicated `rsa4096` signing key (`gpg --quick-gen-key "Irori packages" rsa4096 sign never`, compatible with openSUSE `rpm`) into `PACKAGES_GPG_PRIVATE_KEY`, and set `PUBLISH_PACKAGE_REPOSITORIES=true`.

### AUR, Homebrew, Scoop, winget, COPR, and Flathub

- AUR (`irori-bin`, `irori-sign-in-bin`): set `AUR_SSH_PRIVATE_KEY`, `AUR_COMMIT_EMAIL`, and `PUBLISH_AUR=true`.
- Homebrew and Scoop (`<owner>/homebrew-tap`, `<owner>/scoop-bucket`): add write deploy keys `HOMEBREW_TAP_DEPLOY_KEY` and `SCOOP_BUCKET_DEPLOY_KEY`, then set `PUBLISH_HOMEBREW=true` and `PUBLISH_SCOOP=true`.
- winget (`Irori.Irori` with `/CHANNEL=winget`): fork `microsoft/winget-pkgs`, set `WINGET_TOKEN` (`public_repo`), and set `PUBLISH_WINGET=true`.
- Fedora COPR: create the COPR project with `x86_64` and `aarch64` chroots, set `COPR_CONFIG` and `COPR_PROJECT`, and set `PUBLISH_COPR=true`.
- Flathub (`flathub/app.irori.Irori` from `packaging/flatpak/app.irori.Irori.yml`): add `.well-known/org.flathub.VerifiedApps.txt` under `website/public/`, set `FLATHUB_TOKEN`, and set `PUBLISH_FLATHUB=true`.

# Security Policy

## Supported Versions

Security fixes apply to `main` and the latest `v1.x` minor release. Older `v1.x` releases receive fixes through the next `v1.x` release rather than backported patch branches.

| Version | Supported |
| --- | --- |
| `main` | Yes |
| Latest `v1.x` release | Yes |
| Older `v1.x` releases | Upgrade to latest `v1.x` |

## Reporting a Vulnerability

Report security issues privately through GitHub Security Advisories:

https://github.com/irori-app/irori/security/advisories/new

Do not open public GitHub issues, discussions, or pull requests for suspected vulnerabilities, credential leaks, or unsafe script execution paths.

When reporting an issue, include:

- The affected Irori version or commit SHA and your operating system.
- Clear steps to reproduce the issue, including any sample script or configuration involved.
- What data, file path, or capability is exposed or affected.

We aim to acknowledge reports within 72 hours and coordinate a fix and release before any details are published.

## Credential Storage

Store credentials, refresh tokens, session cookies, and third-party API keys (IGDB, GG.deals, SteamGridDB, Nexus Mods, RetroAchievements, Sunshine, WebDAV) are managed by [`crates/secrets`](crates/secrets/src/lib.rs) and [`crates/sign-in`](crates/sign-in/src/lib.rs):

- Per-store login files, API key files (including `<config>/steamgriddb.json`, `<config>/igdb.json`, and `<config>/ggdeals.json`), and Windows sandbox credentials (`<config>/windows-sandbox.json`) are encrypted with AES-256-GCM (`aes_gcm::Aes256Gcm`) inside a versioned JSON envelope (`irori_sealed`, `nonce`, `data`).
- Legacy SteamGridDB keys stored in `settings.json` by earlier versions are migrated automatically into `irori-secrets` on first read and cleared from `settings.json`.
- The encryption key is kept in the OS keyring through `keyring-core` (`zbus-secret-service-keyring-store` on Linux, `apple-native-keyring-store` on macOS, and `windows-native-keyring-store` on Windows) and loaded on demand with a 30-second unlock wait.
- When no usable keyring is available in the environment, Irori writes files atomically using temporary files created with user-only (`0o600` on Unix) permissions.
- Interactive web logins run in the separate `irori-sign-in` helper process (`crates/sign-in`). OAuth codes, passwords, cookies, tokens, and authorization headers are kept out of logs and crash dumps.
- One-click package-manager updates on Linux (`crates/app-update/src/app_update/terminal.rs`) only ever launch static package-manager commands (`pacman`, `apt`, `dnf`, `zypper`, or `flatpak update`) inside the user's visible system terminal emulator (via `flatpak-spawn --host` when running inside a Flatpak) so authentication prompts and package conflicts remain transparent and interactive.

## Memory Safety Guarantees

Every first-party crate that does not call OS FFI directly (42 of 48 workspace crates — covering all store APIs, store adapters, UI features, runtime orchestration, mod staging, cryptography wrappers, archive handlers, script interpreters, PE header readers, and credential vaults) prohibits `unsafe` Rust code at compile time by default via `[workspace.lints.rust] unsafe_code = "forbid"` in `Cargo.toml` (only the 6 OS FFI crates — `core`, `feature-bigpicture`, `irori`, `services`, `sign-in`, and `ui` — opt out for audited OS calls), and `[workspace.lints.clippy]` enforces `unwrap_used = "deny"` across all 48 crates in production code:

- `crates/amazon` (`crates/amazon/src/lib.rs`)
- `crates/app-update` (`crates/app-update/src/lib.rs`)
- `crates/depot` (`crates/depot/src/lib.rs`)
- `crates/engines` (`crates/engines/src/lib.rs`)
- `crates/epic` (`crates/epic/src/lib.rs`)
- `crates/extras` (`crates/extras/src/lib.rs`)
- `crates/feature-game` (`crates/feature-game/src/lib.rs`)
- `crates/feature-library` (`crates/feature-library/src/lib.rs`)
- `crates/feature-manage` (`crates/feature-manage/src/lib.rs`)
- `crates/feature-settings` (`crates/feature-settings/src/lib.rs`)
- `crates/file-achievements` (`crates/file-achievements/src/lib.rs`)
- `crates/gog` (`crates/gog/src/lib.rs`)
- `crates/gog-galaxy` (`crates/gog-galaxy/src/lib.rs`)
- `crates/itch` (`crates/itch/src/lib.rs`)
- `crates/launchers` (`crates/launchers/src/lib.rs`)
- `crates/ludusavi` (`crates/ludusavi/src/lib.rs`)
- `crates/mods` (`crates/mods/src/lib.rs`)
- `crates/msixvc` (`crates/msixvc/src/lib.rs`)
- `crates/msstore` (`crates/msstore/src/lib.rs`)
- `crates/recomp` (`crates/recomp/src/lib.rs`)
- `crates/reshade` (`crates/reshade/src/lib.rs`)
- `crates/retroachievements` (`crates/retroachievements/src/lib.rs`)
- `crates/runtime` (`crates/runtime/src/lib.rs`)
- `crates/scripts` (`crates/scripts/src/lib.rs`)
- `crates/secrets` (`crates/secrets/src/lib.rs`)
- `crates/steam` (`crates/steam/src/lib.rs`)
- `crates/store-amazon` (`crates/store-amazon/src/lib.rs`)
- `crates/store-emulation` (`crates/store-emulation/src/lib.rs`)
- `crates/store-epic` (`crates/store-epic/src/lib.rs`)
- `crates/store-gog` (`crates/store-gog/src/lib.rs`)
- `crates/store-itch` (`crates/store-itch/src/lib.rs`)
- `crates/store-launchers` (`crates/store-launchers/src/lib.rs`)
- `crates/store-recomp` (`crates/store-recomp/src/lib.rs`)
- `crates/store-sideload` (`crates/store-sideload/src/lib.rs`)
- `crates/store-steam` (`crates/store-steam/src/lib.rs`)
- `crates/store-xbox` (`crates/store-xbox/src/lib.rs`)
- `crates/store-zoom` (`crates/store-zoom/src/lib.rs`)
- `crates/sunshine` (`crates/sunshine/src/lib.rs`)
- `crates/sync` (`crates/sync/src/lib.rs`)
- `crates/troubleshoot` (`crates/troubleshoot/src/lib.rs`)
- `crates/web-downloads` (`crates/web-downloads/src/lib.rs`)
- `crates/xbox` (`crates/xbox/src/lib.rs`)

## Filesystem and Install Script Guardrails

### Recursive Deletion Guard

[`crates/core/src/fs_guard.rs`](crates/core/src/fs_guard.rs) (`check_deletable` and `ensure_deletable`) checks every recursive deletion target before removing a game, Wine prefix, or download directory. Deletions are refused for:

- Relative paths or paths containing `..` parent traversal segments.
- Paths shallower than two components.
- System directories (`/bin`, `/boot`, `/dev`, `/etc`, `/lib`, `/lib32`, `/lib64`, `/proc`, `/root`, `/run`, `/sbin`, `/snap`, `/sys`, `/usr`, `/var`).
- The user's home directory, its ancestors, or its direct children (such as `~/Games` or `~/Downloads`).
- Protected folders, including directories managed by other game launchers.

### Same-Volume Mod Staging Mirror

On Windows, when a game is installed on a different drive or mount from Irori's data directory, `crates/mods/src/mirror.rs` creates a per-game mirror beside the game folder (`<game_parent>/.irori-mods/<runner>/<app>/`) so enabled mods can be hard-linked into the game folder without copying gigabytes on every launch. The mirror never lives inside the game directory, keeps `<data>/mods` immutable, is accounted for in `Settings > Storage`, and is removed through `fs_guard::ensure_deletable` when mods or the game are removed.

### Windows Game Sandbox (`--sandbox-helper`)

Opt-in Windows game sandboxing (`crates/services/src/windows_sandbox/`) isolates managed store games under a restricted, non-administrator local Windows account (`irori-sandbox`). No elevation happens until the user enables sandboxing, clicks "Run in sandbox", or explicitly sets up or removes the sandbox in settings:

- Elevated helper (`irori --sandbox-helper`): runs through `ShellExecuteExW` (`runas`) with strictly typed, validated subcommands (`provision`, `grant`, `firewall-block`, `firewall-clear`, `teardown`) and zero shell interpolation.
- Account and credential handling: `provision` creates `irori-sandbox` as a standard local user (never an administrator), hides it from the Windows sign-in screen under `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\SpecialAccounts\UserList` (`REG_DWORD 0`), and receives a cryptographically random 32-byte password over a single-instance local named pipe (`\\.\pipe\irori-sandbox-*`, never via CLI arguments or logs). Password buffers are zeroized in memory after use, and the password is stored encrypted in `<config>/windows-sandbox.json` through `irori-secrets`.
- Scoped ACLs: before launch, `grant` assigns Modify permissions to `irori-sandbox` only on the specific game install folder and isolated `<data>/sandbox/<runner>/<app>` home folder. Every grant target is validated against `fs_guard::check_deletable` to reject relative paths, `..` traversal, drive roots, system directories, the user's home directory, its direct children, and Irori's protected roots.
- Outbound firewall rules: when `iroriSandbox.noNetwork` is enabled, `firewall-block` adds an outbound Windows Firewall block rule strictly prefixed with `IroriSandbox-` scoped to the validated game executable via `System32\netsh.exe`. Active rules are journaled in `state/sandbox-firewall.json` and removed on exit, `Drop`, teardown, or startup recovery.
- Process isolation: games launch via `CreateProcessWithLogonW` (`LOGON_WITH_PROFILE`) with a filtered environment (`is_secret_var` variables stripped and `USERPROFILE`/`APPDATA`/`LOCALAPPDATA`/`TEMP`/`TMP` pointed at the isolated sandbox folder) and are attached while suspended to a Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) so child processes terminate cleanly on exit or Stop.

### Community Install Script Interpreter

[`crates/scripts`](crates/scripts/src/lib.rs) parses Lutris community install scripts into a typed execution plan rather than evaluating arbitrary code:

- Unknown commands, tasks, parameters, and variables fail parsing and name the offending step.
- Wine scripts that install store clients Irori already supports natively (Epic Games Launcher, EA app, Ubisoft Connect) are refused with `ScriptError::PreferNative`.
- `consent` enumerates all downloads, executables, verbatim shell commands, registry edits, and writes outside the game directory so the user reviews and approves them explicitly via `Approvals` before execution.
- File operations are confined to the game directory, cache, prefix, and approved paths. Failed or cancelled installations roll back changes made to the game directory.

## Network and Privacy Policy

Irori collects zero telemetry, embeds no analytics SDKs, and does not upload crash dumps automatically.

Network requests fall into four categories (enforced in CI by [`.github/scripts/check_security_domains.py`](.github/scripts/check_security_domains.py)):

1. Store backends and third-party launchers you sign in to or enable:
   - Steam (`store.steampowered.com`, `api.steampowered.com`, `login.steampowered.com`, `steamcommunity.com`, `steamstatic.com`, `steamdb.info`)
   - Epic Games (`epicgames.com`, `heroic.legendary.gl`)
   - GOG (`gog.com`, `gog-statics.com`)
   - Amazon Games (`amazon.com`, `gaming.amazon.com`)
   - itch.io (`itch.io`)
   - ZOOM Platform (`zoom-platform.com`)
   - Xbox / Microsoft Store (`xboxlive.com`, `xboxservices.com`, `xbox.com`, `microsoft.com`, `login.live.com`, `passport.net`, `gamepass.com`)
   - Third-party Windows launcher installers and artwork (`battle.net`, `origin-a.akamaihd.net`, `static3.cdn.ubi.com`, `ubistatic3-a.akamaihd.net`, `rockstargames.com`)
2. Optional or user-triggered integrations (stay idle until enabled or explicitly triggered by the user):
   - Metadata and compatibility: IGDB / Twitch (`igdb.com`, `id.twitch.tv`), SteamGridDB (`steamgriddb.com`), VNDB (`vndb.org`), LaunchBox (`launchbox-app.com`), ProtonDB (`protondb.com`), PCGamingWiki (`pcgamingwiki.com`), HowLongToBeat (`howlongtobeat.com`), OpenCritic (`opencritic.com`), Metacritic (`metacritic.com`), RetroAchievements (`retroachievements.org`), libretro thumbnails and cores (`libretro.com`), and AreWeAntiCheatYet (`raw.githubusercontent.com`)
   - On-demand Art Picker web image search: DuckDuckGo (`duckduckgo.com`), Bing (`www.bing.com`), and Google (`www.google.com`) (only when clicking "Find online…" in Add game or the "Web" tab in the Art Picker; never automatically or in the background)
   - Deals and giveaways: CheapShark (`cheapshark.com`), GamerPower (`gamerpower.com`), and opt-in GG.deals (`gg.deals`)
   - Steam announcement embeds: inline announcement images from Steam CDNs (`steamstatic.com`, `steamcdn-a.akamaihd.net`), publisher HTTPS image hosts, and YouTube video thumbnails (`i.ytimg.com`) loaded lazily into the local art cache only when you open an announcement online; direct Steam announcement videos play inline through the system `ffmpeg` on click, and YouTube videos (`www.youtube.com`) either resolve on click through `yt-dlp` (with an optional 1-click SHA-256 verified download from `github.com` into Irori's tools directory) for inline `ffmpeg` playback or open in your external browser
   - Gaming news RSS/Atom feeds (contacted only when the user opens Stores -> News -> Gaming news): Rock Paper Shotgun (`rockpapershotgun.com`), Eurogamer (`eurogamer.net`), GamingOnLinux (`gamingonlinux.com`), PCGamesN (`pcgamesn.com`), and Polygon (`polygon.com`), plus any custom RSS or Atom feed URLs added by the user
   - Recompilations catalog: RecompLauncher (`recomplauncher.com`), cover artwork (`recompstore.com`), and upstream project repository links (`github.com`, `gitlab.com`), fetched lazily only when the user opens the Stores Recomp tab
   - Mods, graphics mods, and install scripts: Nexus Mods (`nexusmods.com`), Thunderstore (`thunderstore.io`), GameBanana (`gamebanana.com`), Lutris (`lutris.net`), ReShade (`reshade.me`), RenoDX / OptiScaler / Wine / Proton / emulator / Ludusavi releases (`github.com`, `githubusercontent.com`, `dawn.wine`, `umu.openwinecomponents.org`), official Windows runtime redistributable help links (`aka.ms`), Flathub info links and user-scope Flatpak emulator installs via `flatpak` (`flathub.org`, `dl.flathub.org`), Sunshine docs (`lizardbyte.dev`), and rclone downloads (`rclone.org`)
   - Voluntary log / crash report uploads: `dpaste.com` (only when you explicitly click upload, after home-path redaction)
3. Connectivity check in automatic network mode (`iroriNetworkMode = auto`):
   - Irori queries the operating system first (`ashpd::NetworkMonitor` on Linux and `GetNetworkConnectivityHint` on Windows) without sending external traffic.
   - Only when the operating system cannot report connectivity (such as macOS or minimal Linux sessions without a desktop portal) does Irori send a lightweight `HEAD` request to `www.gstatic.com/generate_204` to pause/resume downloads when going offline. Working offline (`iroriNetworkMode = offline`) disables all probes and outbound requests.
4. Opt-in BitTorrent downloads (`iroriWebDownloads.bittorrent`, disabled by default):
   - When explicitly enabled by the user, Irori launches an external `aria2c` process on demand bound exclusively to loopback (`127.0.0.1`, `rpc-listen-all=false`) and authenticated with a random per-session `rpc-secret` stored in a `0o600` config file under Irori's cache directory (never passed in command-line arguments). Irori communicates with `aria2c` over local WebSocket JSON-RPC, enforces `--seed-time=0` and immediate download removal on `aria2.onBtDownloadComplete` so completed torrents do not seed, and shuts `aria2c` down when idle, offline, or exiting. Because BitTorrent is a peer-to-peer protocol, downloading a torrent or magnet link exposes your IP address to peers and trackers participating in that swarm.

## Verifying Release Artifacts

Release artifacts published on GitHub include integrity checksums and build provenance:

1. Check downloaded archives and installers against the `SHA256SUMS` file attached to the release.
2. Inspect the deterministic CycloneDX 1.5 SBOM (`Irori-<version>-sbom.cdx.json`) generated from `Cargo.lock` by [`.github/scripts/generate_sbom.py`](.github/scripts/generate_sbom.py), covered by `SHA256SUMS` and SLSA build provenance.
3. Verify SLSA build provenance generated by `actions/attest-build-provenance` in [`.github/workflows/release.yml`](.github/workflows/release.yml):

   ```bash
   gh attestation verify <downloaded-artifact> --repo irori-app/irori
   ```

Official release workflows also run Apple notarization (`xcrun notarytool`) for macOS builds and SignPath code signing for Windows builds when release signing credentials are configured. See the public [Code Signing Policy](https://irori.app/code-signing/) for details on build provenance, approvers, and verification. Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

## Fuzzing Untrusted Parsers

An isolated `cargo-fuzz` workspace lives in [`fuzz/`](fuzz/README.md) (excluded from the default Cargo workspace so stable builds stay unaffected) with `libFuzzer` harnesses for untrusted-input parsers: PE headers (`pe_parse`), BitTorrent metadata (`torrent_meta`), community install scripts (`scripts_parse`), store HTML/Markdown (`rich_text_html`), archive path guards (`archive_guard`), and Playnite LiteDB 4 files (`playnite_litedb`).

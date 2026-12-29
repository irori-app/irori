<p align="center">
  <img alt="Irori" src="assets/brand/irori-glyph.svg" height="64">
</p>

<h1 align="center">Security Policy</h1>

<p align="center"><b>Zero telemetry. Sealed secrets. Open by default.</b></p>

<p align="center">
  <img alt="Zero telemetry" src="https://img.shields.io/badge/telemetry-none-ff6b2c">
  <img alt="Encrypted credentials" src="https://img.shields.io/badge/secrets-AES--256--GCM-ff6b2c">
  <img alt="Memory safe by default" src="https://img.shields.io/badge/rust-forbid(unsafe__code)-ff6b2c">
  <img alt="SLSA build provenance" src="https://img.shields.io/badge/releases-SLSA%20%2B%20SBOM-ff6b2c">
  <a href="https://github.com/irori-app/irori/security/advisories/new"><img alt="Report a vulnerability privately" src="https://img.shields.io/badge/report-private%20advisory-ff6b2c"></a>
</p>

<p align="center">
  <a href="#reporting-a-vulnerability"><b>Report a Bug</b></a> ·
  <a href="#credential-storage"><b>Secrets</b></a> ·
  <a href="#memory-safety-guarantees"><b>Memory Safety</b></a> ·
  <a href="#sandboxing-and-runtime-guardrails"><b>Sandboxing</b></a> ·
  <a href="#network-and-privacy-policy"><b>Network & Privacy</b></a> ·
  <a href="#verifying-release-artifacts"><b>Verify Releases</b></a>
</p>

## Security at a Glance

| Pillar | How Irori protects you |
| --- | --- |
| 🔒 Local-first privacy | Zero telemetry, zero analytics SDKs, and zero automatic crash uploads. Everything stays on your machine unless you sign in or trigger a feature. |
| 🔑 Sealed credentials | Store tokens, API keys, and hidden-library locks are encrypted with `AES-256-GCM` using a key held in your OS keyring (`crates/secrets/src/lib.rs`). |
| 🦀 Compile-time memory safety | All non-FFI first-party crates prohibit `unsafe` Rust at compile time and deny production `.unwrap()` calls. |
| 🧹 Disk and archive guards | Recursive deletes, archive extractions, and community install scripts are validated before touching disk (`fs_guard`, `archive_guard`, typed script plans). |
| 🛡️ Opt-in game sandboxing | Isolate games with Linux `bubblewrap` or a restricted Windows sandbox account with SID-scoped WFP network blocking. |
| 📦 Verifiable releases | Published builds ship with `SHA256SUMS`, a deterministic CycloneDX 1.5 SBOM, SLSA build provenance, and platform signing. |

```mermaid
flowchart LR
    subgraph Local["On Your Machine (Local Only)"]
        L["Game Library and Logs"]
        S["irori-secrets (AES-256-GCM + OS Keyring)"]
        G["fs_guard and archive_guard"]
        B["Game Sandbox (Linux bwrap / Windows Sandbox)"]
    end

    subgraph Net["Outbound HTTPS (Opt-In or On-Demand)"]
        ST["Stores You Signed In To"]
        OPT["Optional Metadata, Mods, News, Deals"]
        CHK["Connectivity Fallback (Only if OS Unreported)"]
    end

    L --> S
    L --> G
    L --> B
    L -. "Zero telemetry" .-> ST
    L -. "Only when enabled or clicked" .-> OPT
    L -. "Disabled in offline mode" .-> CHK
```

## Supported Versions

Security fixes ship on `main` and in the [latest stable release](https://github.com/irori-app/irori/releases/latest). Older releases receive fixes by upgrading to the latest release rather than backported patch branches.

| Version | Status |
| --- | --- |
| `main` | ✅ Supported |
| [Latest stable release](https://github.com/irori-app/irori/releases/latest) | ✅ Supported |
| Older releases | ⬆️ Upgrade to latest release |

## Reporting a Vulnerability

> [!CAUTION]
> Never open a public GitHub issue, discussion, or pull request for a suspected vulnerability, credential leak, sandbox escape, or unsafe script execution path.

Report security issues privately through GitHub Security Advisories:

https://github.com/irori-app/irori/security/advisories/new

To help us reproduce and fix the issue quickly, please include:

- The affected Irori version or commit SHA and your operating system.
- Clear steps to reproduce the problem, along with any sample script, archive, or config involved.
- What data, file path, or capability is exposed or affected.

We aim to acknowledge reports within **72 hours** and coordinate a fix and release before details are published. If you research and test in good faith on your own machine and report privately without accessing anyone else's data, we will work with you openly and credit you in the release notes if you would like.

| Report channel | Use for |
| --- | --- |
| 🛡️ Private Security Advisory | Credential or token leaks, sandbox escapes, `fs_guard` or `archive_guard` bypasses, unsafe script or parser execution, privilege escalation in `--sandbox-helper`, or supply-chain/signature issues. |
| 🐛 Public GitHub Issue | Crashes without security impact, UI glitches, Wine/Proton compatibility quirks, or third-party store outages. |

## Credential Storage

Store sessions, API keys, and sensitive local state are managed by [`crates/secrets`](crates/secrets/src/lib.rs) and [`crates/sign-in`](crates/sign-in/src/lib.rs):

| What is sealed | How it is protected |
| --- | --- |
| Store logins and private branch passwords (Steam, Epic, GOG, Amazon, itch.io, Game Jolt, ZOOM, Xbox/MS Store, PlayStation Network, Battle.net) | Encrypted with `AES-256-GCM` (`aes_gcm::Aes256Gcm`) inside a versioned JSON envelope (`irori_sealed`, `nonce`, `data`). |
| Third-party API keys and sync logins (`<config>/steamgriddb.json`, `<config>/github.json`, `<config>/igdb.json`, `<config>/itad.json`, `<config>/debrid.json`, `<config>/screenscraper.json`, `<config>/screenscraper_dev.json`, `<config>/sync/gdrive.json`, `<config>/sync/gdrive_oauth.json`, Nexus Mods, RetroAchievements, RomM API tokens, Sunshine, WebDAV, Google Drive) | Sealed with `AES-256-GCM`. Legacy SteamGridDB keys from older `settings.json` files migrate automatically into `irori-secrets` on first read and are cleared from `settings.json`. |
| Hidden-library lock (`crates/services/src/hidden_lock.rs`) and Windows sandbox credentials (`<config>/windows-sandbox.json`) | Sealed through `irori-secrets` using the same envelope and OS keyring master key. |
| Interactive web logins (`crates/sign-in`) | Run in the separate `irori-sign-in` helper process. OAuth codes, passwords, cookies, tokens, and authorization headers are kept out of logs and crash dumps. |

Key handling and boundaries:

- The encryption key lives in your OS keyring through `keyring-core` (`zbus-secret-service-keyring-store` on Linux, `apple-native-keyring-store` on macOS, and `windows-native-keyring-store` on Windows) and is loaded on demand with a 30-second unlock wait.
- When no usable keyring exists in the environment, Irori writes secret files atomically with user-only permissions (`0o600` on Unix) and upgrades them to sealed envelopes automatically as soon as a keyring is available.
- An optional GitHub API token (saved in `<config>/github.json`, or read from `GITHUB_TOKEN` when none is saved) is sent as an `Authorization: Bearer` header strictly to `https://api.github.com/` release-check requests (never to third-party release hosts or asset download hosts) and is checked against `https://api.github.com/rate_limit` only when you explicitly ask.

- ScreenScraper integration stores user credentials (`ssid` / `sspassword`) exclusively in `<config>/screenscraper.json` and optional runtime developer key overrides (`devid` / `devpassword`) in `<config>/screenscraper_dev.json` via `irori-secrets`, while the built-in application client identifier (`softname = "Irori"`) uses obfuscated bytes in `credentials.rs` (overridable at compile time via `IRORI_SCREENSCRAPER_DEVID` / `IRORI_SCREENSCRAPER_DEVPASSWORD`). Every `reqwest` error passes through `.without_url()`, and `<data>/media/screenscraper/index.json` stores relative local paths only (never raw credential-bearing URLs).
- Google Drive sync stores OAuth access and refresh tokens exclusively in `<config>/sync/gdrive.json` and optional BYOK Google OAuth desktop client credentials (entered manually or imported from a Google Cloud Console desktop OAuth JSON file, reading only `client_id` and `client_secret` and never retaining the secret in UI state) in `<config>/sync/gdrive_oauth.json`, both sealed with `AES-256-GCM` via `irori-secrets`. Release builds can optionally provide built-in client credentials at compile time via `IRORI_GDRIVE_CLIENT_ID` and `IRORI_GDRIVE_CLIENT_SECRET` (zero keys are committed to git).
- Local preview video and background music playback restricts `ffmpeg` to `-protocol_whitelist file,pipe` (remote store trailers remain on `https,tls,tcp,crypto`). On Windows, combined video and audio streams route raw PCM over a per-session local-only named pipe (`\\.\pipe\irori-audio-*`) created with `FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED | PIPE_REJECT_REMOTE_CLIENTS` into an event-driven WASAPI sink.

## Memory Safety Guarantees

Every active first-party crate inherits `[workspace.lints.rust] unsafe_code = "deny"` (plus `undocumented_unsafe_blocks = "deny"` and `allow_attributes_without_reason = "deny"`) via `[lints] workspace = true` in `Cargo.toml`. Across all 97 active workspace crates, only the ten audited OS FFI crates (`bnet-gamelogin`, `core`, `feature-bp-overlay`, `gamepad`, `irori`, `platform`, `rtss`, `sign-in`, `ui`, and `windows-sandbox`) carry scoped `unsafe_code` overrides with `// SAFETY:` comments (`irori-services`, its five `irori-services-*` satellites, `irori-steam-controller`, `irori-helper-ipc`, `irori-rich-text`, `irori-media-hls`, `irori-packs`, `irori-extensions`, `irori-extensions-ui`, `irori-ext-host`, `irori-store-extension`, `irori-ui-bigpicture`, `irori-bigpicture`, `irori-bp-tuning`, `irori-bp-store`, `irori-tact`, `irori-battlenet-api`, and `irori-battlenet` enforce `#![forbid(unsafe_code)]`; vendored `crates/comet`, `crates/gpui-pre*`, and `crates/gilrs*` sit in `[workspace].exclude`). Out-of-process isolation keeps GOG Galaxy `comet` inside `irori --galaxy-service`, QuickJS extensions inside `irori-ext-host`, and Battle.net Windows DPAPI token handoff inside `irori-bnet-gamelogin` (`crates/bnet-gamelogin/src/windows.rs`, `#[cfg(windows)]` only: calls `CryptProtectData`, `RegCreateKeyExW`/`RegSetValueExW`/`RegDeleteValueW`, and Win32 Job Object APIs after deleting the `0600` request file and clears `WEB_TOKEN` on game exit).

| Scope | Compile-time guarantees |
| --- | --- |
| Non-FFI first-party crates (`[lints] workspace = true`) | `unsafe_code = "deny"` (zero overrides allowed), `unwrap_used = "deny"`, `expect_used = "deny"`, `string_slice = "deny"`, `undocumented_unsafe_blocks = "deny"`, `allow_attributes_without_reason = "deny"`, `dbg_macro = "deny"`, `todo = "deny"`, `unimplemented = "deny"`. |
| Audited OS FFI crates (`bnet-gamelogin`, `core`, `feature-bp-overlay`, `gamepad`, `irori`, `platform`, `rtss`, `sign-in`, `ui`, `windows-sandbox`) | Inherit `[lints] workspace = true`; `unsafe` is permitted only inside explicitly annotated blocks/modules (`#[expect(unsafe_code, reason = "...")]`) and every `unsafe` block requires a `// SAFETY:` justification. |

The list below is verified continuously against `Cargo.toml` by [`.github/scripts/check_agent_docs.py`](.github/scripts/check_agent_docs.py):

<details>
<summary><b>View workspace crates enforcing unsafe_code = "deny" with zero unsafe overrides</b></summary>

- `crates/amazon` (`crates/amazon/src/lib.rs`)
- `crates/app-update` (`crates/app-update/src/lib.rs`)
- `crates/battlenet` (`crates/battlenet/src/lib.rs`)
- `crates/depot` (`crates/depot/src/lib.rs`)
- `crates/engines` (`crates/engines/src/lib.rs`)
- `crates/epic` (`crates/epic/src/lib.rs`)
- `crates/ext-host` (`crates/ext-host/src/main.rs`)
- `crates/extensions` (`crates/extensions/src/lib.rs`)
- `crates/extras` (`crates/extras/src/lib.rs`)
- `crates/feature-backups-ui` (`crates/feature-backups-ui/src/lib.rs`)
- `crates/feature-bigpicture` (`crates/feature-bigpicture/src/lib.rs`)
- `crates/feature-bp-store` (`crates/feature-bp-store/src/lib.rs`)
- `crates/prefix-ui` (`crates/prefix-ui/src/lib.rs`)
- `crates/feature-bp-tuning` (`crates/feature-bp-tuning/src/lib.rs`)
- `crates/feature-controller` (`crates/feature-controller/src/lib.rs`)
- `crates/feature-discover` (`crates/feature-discover/src/lib.rs`)
- `crates/feature-downloads` (`crates/feature-downloads/src/lib.rs`)
- `crates/feature-emulators` (`crates/feature-emulators/src/lib.rs`)
- `crates/feature-extensions` (`crates/feature-extensions/src/lib.rs`)
- `crates/feature-game` (`crates/feature-game/src/lib.rs`)
- `crates/feature-graphics-tuning` (`crates/feature-graphics-tuning/src/lib.rs`)
- `crates/feature-hud` (`crates/feature-hud/src/lib.rs`)
- `crates/feature-import-dialogs` (`crates/feature-import-dialogs/src/lib.rs`)
- `crates/feature-library` (`crates/feature-library/src/lib.rs`)
- `crates/feature-manage` (`crates/feature-manage/src/lib.rs`)
- `crates/feature-mods` (`crates/feature-mods/src/lib.rs`)
- `crates/feature-onboarding` (`crates/feature-onboarding/src/lib.rs`)
- `crates/feature-settings` (`crates/feature-settings/src/lib.rs`)
- `crates/feature-stats` (`crates/feature-stats/src/lib.rs`)
- `crates/feature-wine` (`crates/feature-wine/src/lib.rs`)
- `crates/file-achievements` (`crates/file-achievements/src/lib.rs`)
- `crates/framegen` (`crates/framegen/src/lib.rs`)
- `crates/gamejolt` (`crates/gamejolt/src/lib.rs`)
- `crates/gog` (`crates/gog/src/lib.rs`)
- `crates/gog-galaxy` (`crates/gog-galaxy/src/lib.rs`)
- `crates/helper-ipc` (`crates/helper-ipc/src/lib.rs`)
- `crates/itch` (`crates/itch/src/lib.rs`)
- `crates/launchers` (`crates/launchers/src/lib.rs`)
- `crates/ludusavi` (`crates/ludusavi/src/lib.rs`)
- `crates/media-hls` (`crates/media-hls/src/lib.rs`)
- `crates/mods` (`crates/mods/src/lib.rs`)
- `crates/msixvc` (`crates/msixvc/src/lib.rs`)
- `crates/msstore` (`crates/msstore/src/lib.rs`)
- `crates/packs` (`crates/packs/src/lib.rs`)
- `crates/psn` (`crates/psn/src/lib.rs`)
- `crates/recomp` (`crates/recomp/src/lib.rs`)
- `crates/reshade` (`crates/reshade/src/lib.rs`)
- `crates/retroachievements` (`crates/retroachievements/src/lib.rs`)
- `crates/rich-text` (`crates/rich-text/src/lib.rs`)
- `crates/romm` (`crates/romm/src/lib.rs`)
- `crates/runtime` (`crates/runtime/src/lib.rs`)
- `crates/scripts` (`crates/scripts/src/lib.rs`)
- `crates/steam-controller` (`crates/steam-controller/src/lib.rs`)
- `crates/secrets` (`crates/secrets/src/lib.rs`)
- `crates/services` (`crates/services/src/lib.rs`)
- `crates/services-backups` (`crates/services-backups/src/lib.rs`)
- `crates/services-discover` (`crates/services-discover/src/lib.rs`)
- `crates/services-emulation` (`crates/services-emulation/src/lib.rs`)
- `crates/services-media-tuning` (`crates/services-media-tuning/src/lib.rs`)
- `crates/services-mods` (`crates/services-mods/src/lib.rs`)
- `crates/services-prefixes` (`crates/services-prefixes/src/lib.rs`)
- `crates/session` (`crates/session/src/main.rs`)
- `crates/steam` (`crates/steam/src/lib.rs`)
- `crates/store-amazon` (`crates/store-amazon/src/lib.rs`)
- `crates/store-battlenet` (`crates/store-battlenet/src/lib.rs`)
- `crates/store-emulation` (`crates/store-emulation/src/lib.rs`)
- `crates/store-epic` (`crates/store-epic/src/lib.rs`)
- `crates/store-extension` (`crates/store-extension/src/lib.rs`)
- `crates/store-gamejolt` (`crates/store-gamejolt/src/lib.rs`)
- `crates/store-gog` (`crates/store-gog/src/lib.rs`)
- `crates/store-itch` (`crates/store-itch/src/lib.rs`)
- `crates/store-launchers` (`crates/store-launchers/src/lib.rs`)
- `crates/store-psn` (`crates/store-psn/src/lib.rs`)
- `crates/store-recomp` (`crates/store-recomp/src/lib.rs`)
- `crates/store-sideload` (`crates/store-sideload/src/lib.rs`)
- `crates/store-steam` (`crates/store-steam/src/lib.rs`)
- `crates/store-xbox` (`crates/store-xbox/src/lib.rs`)
- `crates/store-zoom` (`crates/store-zoom/src/lib.rs`)
- `crates/sunshine` (`crates/sunshine/src/lib.rs`)
- `crates/sync` (`crates/sync/src/lib.rs`)
- `crates/tact` (`crates/tact/src/lib.rs`)
- `crates/troubleshoot` (`crates/troubleshoot/src/lib.rs`)
- `crates/settings-registry` (`crates/settings-registry/src/lib.rs`)
- `crates/ui-bigpicture` (`crates/ui-bigpicture/src/lib.rs`)
- `crates/ui-kit` (`crates/ui-kit/src/lib.rs`)
- `crates/web-downloads` (`crates/web-downloads/src/lib.rs`)
- `crates/xbox` (`crates/xbox/src/lib.rs`)

</details>

## Filesystem, Archive, and Script Guardrails

### Recursive Deletion Guard

Before deleting a game, Wine prefix, mod mirror, or download folder, [`crates/core/src/fs_guard.rs`](crates/core/src/fs_guard.rs) (`check_deletable` and `ensure_deletable`) resolves symlinks and refuses unsafe paths across all platforms:

| Guard | Refused targets |
| --- | --- |
| Path shape | Relative paths, `..` parent traversal segments, and paths shallower than two components. |
| 🐧 Linux / Unix system roots | `/bin`, `/boot`, `/dev`, `/etc`, `/lib`, `/lib32`, `/lib64`, `/proc`, `/root`, `/run`, `/sbin`, `/snap`, `/sys`, `/usr`, `/var` (excluding subfolders strictly inside the user's home under `/var/home`, ostree drive mounts under `/var/mnt/<mount>/...`, and automounts under `/run/media/<mount>/...`). |
| 🍎 macOS system roots | `/System`, `/Library`, `/private`. |
| 🪟 Windows system roots | `SystemRoot`, `WINDIR`, and `ProgramData`. |
| User and launcher folders | Your home directory, its ancestors, its direct children (such as `~/Games` or `~/Downloads`), Irori's own config/data/cache roots, and folders managed by other game launchers. |

### Archive Extraction Guard

Downloaded archives are treated as untrusted input. [`crates/core/src/archive_guard.rs`](crates/core/src/archive_guard.rs) validates every entry before extraction so nothing can write outside the target folder via absolute paths, `..` traversal, symlink-through-parent tricks, or symlinks pointing outside the destination.

### Same-Volume Mod Staging Mirror

On Windows, when a game lives on a different drive or mount from Irori's data directory, [`crates/mods/src/mirror.rs`](crates/mods/src/mirror.rs) creates a per-game mirror beside the game folder (`<game_parent>/.irori-mods/<runner>/<app>/`) so enabled mods can be hard-linked into the game folder without copying gigabytes on every launch. The mirror stays outside the game folder, keeps `<data>/mods` immutable, is tracked in `Settings > Storage`, and is removed through `fs_guard::ensure_deletable`.

### Community Install Script Interpreter

[`crates/scripts`](crates/scripts/src/lib.rs) parses Lutris community install scripts into a typed execution plan instead of running arbitrary code:

- Unknown commands, tasks, parameters, and variables fail parsing and name the offending step.
- Wine scripts that install store clients Irori already supports natively (Epic Games Launcher, EA app, Ubisoft Connect) are refused with `ScriptError::PreferNative`.
- `consent` lists every download, executable, verbatim shell command, registry edit, and write outside the game directory so you review and approve them explicitly via `Approvals` before anything runs.
- File operations stay confined to the game directory, cache, prefix, and approved paths, and failed or cancelled installs roll back changes made to the game directory.

## Sandboxing and Runtime Guardrails

### Linux Game Sandbox (`bubblewrap`)

Opt-in Linux game sandboxing ([`crates/runtime/src/sandbox.rs`](crates/runtime/src/sandbox.rs)) wraps launches in `bubblewrap` (`bwrap`) with an empty root containing only read-only system folders, the game folder, its prefix, the chosen Wine/Proton build, GPU/audio/controller devices (excluding `/dev/uinput`), display sockets, and private `/tmp`, `/run`, and `/proc`.

- Launches start from a clean environment (`env -i`) carrying only display, sound, locale, and game launch variables so session tokens stay out of the game process.
- Enabling "No home folder" isolates the game inside its own home directory and hides other drives; enabling "No network" gives the game a loopback-only network namespace.
- If sandboxing is enabled and `bubblewrap` cannot run, Irori fails closed with `SandboxUnavailable` instead of silently launching unsandboxed.

### Windows Game Sandbox (`--sandbox-helper`)

Opt-in Windows game sandboxing ([`crates/windows-sandbox/src/`](crates/windows-sandbox/src/)) runs managed store games under a restricted, non-administrator local account (`irori-sandbox`) with filtered environment variables, scoped folder ACLs, optional SID-scoped Windows Filtering Platform (WFP) network blocking, and Win32 Job Object process tracking. No elevation happens until you enable sandboxing, click "Run in sandbox", or explicitly set up or remove the sandbox in settings.

<details>
<summary><b>Technical details: elevated helper, ACLs, WFP firewall, and Job Object</b></summary>

- Elevated helper (`irori --sandbox-helper`) runs via `ShellExecuteExW` (`runas`) with strictly typed, validated subcommands (`provision`, `grant`, `firewall-block`, `firewall-clear`, `firewall-app-block`, `firewall-app-clear`, `teardown`) and zero shell interpolation.
- `provision` creates `irori-sandbox` as a standard local user (never an administrator), hides it from the sign-in screen under `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\SpecialAccounts\UserList` (`REG_DWORD 0`), and receives a cryptographically random 32-byte password over a single-instance local named pipe (`\\.\pipe\irori-sandbox-*`, never via CLI arguments or logs). Password buffers are zeroized in memory after use and stored encrypted in `<config>/windows-sandbox.json` through `irori-secrets`.
- Before launch, Irori inspects each target DACL via `GetAclInformation`, `GetAce`, and `EqualSid`, calling `SetEntriesInAclW` / `SetNamedSecurityInfoW` (elevating only on `ERROR_ACCESS_DENIED`) only when no non-inherit-only `ACCESS_ALLOWED_ACE` for `irori-sandbox` already covers `Modify` with `OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE`, or when a matching `ACCESS_DENIED_ACE` is present. The game install folder keeps `Modify` permissions for parity with Linux `bubblewrap` so portable games can still write local saves and configs beside their executable. Every grant target is checked through `fs_guard::check_deletable`.
- When `iroriSandbox.noNetwork` and `iroriSandbox.noHome` are both enabled, `firewall-block` installs WFP block filters (`FWP_ACTION_BLOCK`) under a dedicated Irori provider and sublayer across `FWPM_LAYER_ALE_AUTH_CONNECT_V4`, `FWPM_LAYER_ALE_AUTH_CONNECT_V6`, `FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4`, and `FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6` conditioned on `FWPM_CONDITION_ALE_USER_ID` for the `irori-sandbox` SID. When `iroriSandbox.noNetwork` is enabled and `iroriSandbox.noHome` is disabled, the game runs as the normal Windows user (keeping real `%USERPROFILE%` and `%APPDATA%` without `irori-sandbox`) and `firewall-app-block` installs deterministic per-executable WFP filters conditioned on `FWPM_CONDITION_ALE_APP_ID` (`FwpmGetAppIdFromFileName0`) on a dedicated Irori app-block sublayer across the same 4 ALE layers. Firewall state is tracked unprivileged in `state/sandbox-firewall.json` (`sidBlocked`, `blockedGames`, `appBlocks`, `mode`): default `Persistent` mode (`iroriFirewallMode = persistent`) requires zero UAC prompts on repeat launches; `Temporary` mode clears filters on game exit and crash recovery. Launching a `noNetwork = false` sandboxed game is refused while a `noNetwork = true` game is active in the matching firewall scope, and toggling `noNetwork` off, switching `noHome`, switching to `Temporary`, uninstalling, or running `teardown` clears WFP filters and any legacy `IroriSandbox-*` `netsh` rules idempotently.
- External shell links (`.lnk`, `.url`), URI schemes, `rundll32 ShellExec_RunDLL` / `cmd /c start` / `explorer.exe` dispatchers, and watched handoff sessions fail closed with `SandboxProblem::ExternalLauncher` instead of running untracked or unsandboxed. Tracked games launch via `CreateProcessWithLogonW` (`LOGON_WITH_PROFILE`) with a filtered environment (`is_secret_var` stripped; `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP`, and `TMP` pointed at the isolated sandbox folder) and attach while suspended to a Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) bound to an I/O completion port (`JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO`).

</details>

### Extension Worker Sandbox (`irori-ext-host`)

QuickJS extensions run out of process inside [`crates/ext-host/src/main.rs`](crates/ext-host/src/main.rs), isolated per OS without requiring elevation, while read-only host filesystem access is mediated through TOCTOU-free root-confined opening ([`crates/platform/src/confined_fs.rs`](crates/platform/src/confined_fs.rs): Unix `openat` + `O_NOFOLLOW` traversal, Windows reparse-point checks + `GetFinalPathNameByHandleW`):

| Platform | Primary worker sandbox | Fallback / additional guardrails |
| --- | --- | --- |
| 🐧 Linux (native) | `bubblewrap` (`bwrap --unshare-all --die-with-parent --new-session --clearenv --disable-userns --tmpfs /tmp`), mounting `irori-ext-host` at a fixed path outside `/tmp` (AppImage compatible) with read-only `/.host-etc` and `/nix` when present. | `PR_SET_NO_NEW_PRIVS` + `RLIMIT` (`RLIMIT_CORE = 0`, `RLIMIT_NOFILE`, `RLIMIT_AS`, `RLIMIT_DATA`) applied async-signal-safely in `pre_exec` ([`crates/platform/src/process_hardening.rs`](crates/platform/src/process_hardening.rs)). |
| 🐧 Linux (Flatpak) | `flatpak-spawn --sandbox --no-network --clear-env --watch-bus` (reaps the worker on parent D-Bus disconnect, plus immediate exit on stdin EOF). | `PR_SET_NO_NEW_PRIVS` + `RLIMIT` via [`crates/platform/src/process_hardening.rs`](crates/platform/src/process_hardening.rs) if the Flatpak portal is unavailable. |
| 🪟 Windows (zero UAC) | `CreateRestrictedToken` (`DISABLE_MAX_PRIVILEGE \| LUA_TOKEN`, Low Integrity `S-1-16-4096`), Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, `ActiveProcessLimit = 1`, 128 MiB committed memory cap, `JOB_OBJECT_UILIMIT_ALL`), and `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` inheriting strictly `stdin`/`stdout`/`stderr` ([`crates/windows-sandbox/src/ext_worker.rs`](crates/windows-sandbox/src/ext_worker.rs), [`crates/windows-sandbox/src/windows_ext_worker.rs`](crates/windows-sandbox/src/windows_ext_worker.rs)). | Zero UAC prompts; `instance.lock` and SQLite database handles cannot leak to the worker. |
| 🍎 macOS | Cleared environment + `RLIMIT` (`RLIMIT_CORE = 0`, `RLIMIT_NOFILE`, `RLIMIT_DATA`) via [`crates/platform/src/process_hardening.rs`](crates/platform/src/process_hardening.rs). | Signed with hardened runtime and minimal entitlements in [`packaging/macos-ext-host.entitlements`](packaging/macos-ext-host.entitlements) without `com.apple.security.cs.allow-jit` (QuickJS uses no JIT). |

### OS Package Updates and macOS Runtime Verification

- One-click Linux package-manager updates ([`crates/app-update/src/app_update/terminal.rs`](crates/app-update/src/app_update/terminal.rs)) only launch static commands (`pacman`, `apt`, `dnf`, `zypper`, or `flatpak update`) inside your visible system terminal (via `flatpak-spawn --host` inside Flatpak) so authentication prompts and package conflicts stay transparent and interactive.
- On macOS, downloaded Wine runtimes and DXMT builtin libraries ([`crates/runtime/src/sikarugir.rs`](crates/runtime/src/sikarugir.rs)) clear `com.apple.quarantine` on the extracted staging folder via `/usr/bin/xattr` and verify Mach-O binaries and shared libraries via `/usr/bin/codesign --verify`, applying an ad-hoc signature (`--force --sign -`) only to unsigned files without altering validly signed binaries.

### Linux System Bus and Backlight Access

Big Picture's `System` tab ([`crates/platform/src/wifi/`](crates/platform/src/wifi/), [`crates/platform/src/bluetooth/`](crates/platform/src/bluetooth/), [`crates/platform/src/brightness.rs`](crates/platform/src/brightness.rs)) queries host hardware only on demand while the drawer or sheet is open (no background polling):

- `org.freedesktop.NetworkManager` (declared as `--system-talk-name=org.freedesktop.NetworkManager` in [`packaging/flatpak/app.irori.Irori.yml`](packaging/flatpak/app.irori.Irori.yml)): lists, scans, toggles, connects, disconnects, and forgets Wi-Fi networks in Big Picture. Passphrases are never logged and are cleared when closing the prompt.
- `org.bluez` (declared as `--system-talk-name=org.bluez` in [`packaging/flatpak/app.irori.Irori.yml`](packaging/flatpak/app.irori.Irori.yml)): lists devices and battery levels, runs on-demand discovery (stopped automatically when closing the sheet), toggles adapter power, pairs, connects, disconnects, and removes Bluetooth devices.
- `/sys/class/backlight/*/{type,brightness,max_brightness}` (read-only) and `org.freedesktop.login1.Session.SetBrightness` on `/org/freedesktop/login1/session/auto`: reads and adjusts built-in panel brightness (clamped to a 5% floor) without root privileges. Reuses the existing `org.freedesktop.login1` Flatpak permission.
- `org.freedesktop.login1.Manager.PrepareForSleep` on `/org/freedesktop/login1` ([`crates/platform/src/sleep_watch.rs`](crates/platform/src/sleep_watch.rs)): event-driven D-Bus signal subscription (zero polling) used to mute running games during suspend, optionally send `SIGSTOP`/`SIGCONT` to offline non-anti-cheat games when opt-in `pauseGameOnSleep` is enabled, and re-probe displays and wireless hardware once on wake. Reuses the existing `org.freedesktop.login1` Flatpak permission.
- `/dev/uinput` ([`crates/gamepad/src/uinput_linux.rs`](crates/gamepad/src/uinput_linux.rs), [`crates/gamepad/src/uinput_linux/kernel.rs`](crates/gamepad/src/uinput_linux/kernel.rs)): opt-in Linux-only local virtual Xbox 360 controller created only while a game runs with `virtualXboxPad` enabled (zero network access, zero runtime privilege escalation; relies on standard user `udev` rules such as `steam-devices` or `game-devices-udev` or membership in the `input` group). The virtual device is destroyed via `UI_DEV_DESTROY` and physical `EVIOCGRAB` descriptors are closed immediately on game exit or process crash, and sandboxed games still exclude `/dev/uinput` inside `bubblewrap`.
- Local DSU/cemuhook motion server ([`crates/gamepad/src/dsu.rs`](crates/gamepad/src/dsu.rs), [`crates/gamepad/src/dsu/imu_linux.rs`](crates/gamepad/src/dsu/imu_linux.rs)): opt-in UDP motion server (`dsuServerEnabled`, default off) bound strictly to IPv4 loopback (`127.0.0.1:<dsuPort>`, never `0.0.0.0`, no LAN or WAN exposure). Opens `/dev/input/event*` devices advertising `INPUT_PROP_ACCELEROMETER` read-only only while a local emulator holds an active 5-second subscription and closes all IMU descriptors immediately on expiry or shutdown.

## Network and Privacy Policy

> [!NOTE]
> Irori collects zero telemetry, embeds no analytics SDKs, and never uploads crash dumps automatically. Every external domain in production Rust code is checked automatically in CI by [`.github/scripts/check_security_domains.py`](.github/scripts/check_security_domains.py).

### Optional local game detection

The two switches in Settings > Library default to on independently when
their keys are absent. Saved choices, including false values from older
profiles, are preserved. Detection does not enable the Steam integration.
Neither source starts a watcher or scans processes without an eligible
installed game. Hidden games behind a lock and excluded games do not
qualify, but their paths can still prevent ambiguous matches.

Steam detection reads a bounded tail of the local `logs/console_log.txt` and follows
new lines. It requires the local Steam library. Other-game detection compares
installed paths with running executables and, for supported runtimes, examines
arguments such as a ROM or JAR path in memory. It checks on focus changes,
resume and library refresh. X11 window-list changes and the optional Wayland
foreign toplevel list can trigger a fresh match. No window content is captured.
For plausible Wine and Flatpak candidates, the observer uses the local
process directory, a bounded environment read for WINEPREFIX, HOME or
FLATPAK_ID, and Wine drive mappings. It does not retain the environment.
Snap identities preserve the package and relative executable across updates.
On Linux, the program detector uses inotify on up to 512 eligible local
executable and content paths. It watches opens and invalidations without
watching parent directories or reading file contents. An open only requests
a process check. Disabling observation drops the watches.
Only enabled integrations with eligible titles retry incomplete coverage.
Steam backs off to 15, 30 and then 60 seconds. Programs retry after 5 seconds
when file or window events cannot cover the index, including on platforms
with window notifications alone. Short sessions can be missed during a gap.

Windows uses out-of-context window notifications, limited process handles
and an optional read-only watch on HKCU Software/Valve/Steam/Apps. A Running
value needs a matching installed executable. The hook runs on the observer
thread. It never loads code into the game. To exclude a title, enable
**Ignore external launches** in its launch settings.

The [activity service](crates/services/src/observed.rs) checks game identity,
installation, privacy and process start time. A log line, window event or PID
alone grants no control. These observations can show an indicator, defer
optional work and inhibit automatic idle shutdown. They cannot stop a process,
send input, record playtime, update presence, run launch hooks or sync saves.
Neither detector sends process data to a remote service. The optional
`irori_activity` diagnostics contain event names, local counters and timings,
without titles, paths, command lines or Steam log contents.

Outbound requests fall into four clear categories:

### 1. Store Backends and Third-Party Launchers You Sign In To or Enable

| Store or launcher | Domains |
| --- | --- |
| Steam | `store.steampowered.com`, `api.steampowered.com`, `login.steampowered.com`, `steamcommunity.com`, `steamstatic.com`, `cdn.fastly.steamstatic.com`, `steamdb.info` |
| Epic Games | `epicgames.com`, `heroic.legendary.gl` |
| GOG | `gog.com`, `gog-statics.com`, `gogdb.org` |
| Amazon Games | `amazon.com`, `gaming.amazon.com` |
| itch.io | `itch.io` |
| Game Jolt (opt-in) | `gamejolt.com`, `download.gamejolt.net` |
| ZOOM Platform | `zoom-platform.com` |
| Xbox / Microsoft Store | `xboxlive.com`, `xboxservices.com`, `xbox.com`, `microsoft.com`, `login.live.com`, `passport.net`, `gamepass.com` |
| PlayStation Network (opt-in read-only) | `ca.account.sony.com`, `m.np.playstation.com`, `store.playstation.com`, `image.api.playstation.com` |
| Battle.net (opt-in) | `version.battle.net`, `us.cdn.blizzard.com`, `level3.ssl.blizzard.com`, `cdn.blizzard.com`, `ssl.blizzard.com`, `downloader.battle.net` and `blizzard.com.edgesuite.net` (classic Diablo II legacy piece installer), `account.battle.net`, `us.account.battle.net`, `shop.battle.net`, and `actual.battle.net` (`wss://{region}.actual.battle.net:1119/` is contacted on demand only when opt-in `iroriBattlenetServices` is enabled, closes immediately after issuing a one-time game launch token, and never runs social, friends, chat, or Vivox) |
| Third-party Windows launchers and artwork | `battle.net`, `origin-a.akamaihd.net`, `static3.cdn.ubi.com`, `ubistatic3-a.akamaihd.net`, `rockstargames.com`, `d.taptap.cn`, `pc-packaging.tapimg.cn`, `www.taptap.cn`, `img-tc.tapimg.com` |

<details>
<summary><b>macOS managed Windows Steam bottle safeguards</b></summary>

When you explicitly create a managed Windows Steam prefix on macOS, Irori downloads Valve's official `SteamSetup.exe` from `cdn.fastly.steamstatic.com` (never silently). Bottle `libraryfolders.vdf` translation rejects `..` traversal, incompatible Wine 7.x/8.x and Game Porting Toolkit builds are rejected when creating or launching `steam.exe`, non-CrossOver bottles launch `steam.exe` with `-no-cef-sandbox`, scoped bottle shutdown never touches native macOS Steam, and account switching updates `loginusers.vdf` and `user.reg` (`AutoLoginUser`) with `.irori-backup` copies and read-back verification.

</details>

### 2. Optional or User-Triggered Integrations

These stay completely idle until you enable them or click the feature:

| Feature | Domains |
| --- | --- |
| MangoHud Next dependency | `deb.debian.org` (pinned amd64 libyaml-cpp package, SHA-256 verified before extraction for the optional managed runtime) |
| Metadata, artwork, and compatibility | `igdb.com`, `id.twitch.tv`, `lizardbyte.dev` (keyless LizardByte GameDB PC metadata fallback, on demand, toggleable in Settings), `lutris.net` (keyless Lutris catalogue fallback, on demand, toggleable in Settings), `wikipedia.org` (last-resort localized game summary fallback when no other source has a description, on demand, toggleable in Settings), `steamgriddb.com`, `vndb.org`, `launchbox-app.com`, `protondb.com`, `pcgamingwiki.com`, `howlongtobeat.com`, `opencritic.com`, `metacritic.com`, `retroachievements.org`, `libretro.com`, `api.github.com` and `raw.githubusercontent.com` (Irori PCGamingWiki fallback buckets, AreWeAntiCheatYet, the MAME 2003-Plus machine list when LaunchBox database is on, and `libretro-thumbnails` index/artwork lookups for emulated games) |
| ScreenScraper media downloads (opt-in, user-triggered, account in `<config>/screenscraper.json`) | `api.screenscraper.fr`, `screenscraper.fr`, `www.screenscraper.fr` (zero startup traffic; downloads write `.part` siblings atomically into `<data>/media/screenscraper/` and never overwrite manually selected files; URLs stripped from transport errors) |
| Art Picker web image search (manual click only) | `duckduckgo.com`, `www.bing.com`, `www.google.com` |
| Deals and giveaways | `gamerpower.com`, `isthereanydeal.com`, `api.isthereanydeal.com` (opt-in BYOK), `raw.githubusercontent.com` (`deals-feed` regional ITAD snapshots), `gaming.amazon.com`, `luna.amazon.com` |
| Steam announcements and inline video (on click) | `steamstatic.com`, `steamcdn-a.akamaihd.net`, publisher HTTPS image hosts, `i.ytimg.com`, `www.youtube.com` (direct videos play through system `ffmpeg`; YouTube resolves via `yt-dlp` with an optional SHA-256 verified download from `github.com`, or opens in your browser) |
| Gaming news RSS/Atom feeds (when opening Gaming news) | `rockpapershotgun.com`, `eurogamer.net`, `gamingonlinux.com`, `pcgamesn.com`, `polygon.com`, plus any custom feeds you add |
| Recompilations catalog (when opening Stores Recomp) | `recomplauncher.com`, `recompstore.com`, `api.quiverlauncher.com`, `quiverlauncher.com`, `github.com`, `gitlab.com` |
| RomM self-hosted ROM library (opt-in, manual sync and downloads only) | User-configured RomM server URL (`https://` with OS trust store or opt-in TOFU certificate pinning for self-signed LAN servers; `http://` restricted to loopback and private LAN by default; Bearer token sent only to the configured server origin) |
| Mods, runtimes, emulators, scripts, and tools | `nexusmods.com`, `thunderstore.io`, `gamebanana.com`, `lutris.net`, `reshade.me`, `apexcompute.com` (Apex Neural Rendering docs link), `builds.lsfg-vk.dev` and `lsfg-vk.dev` (official `lsfg-vk` prebuilt Linux Vulkan layer releases and automatic daily updates for Irori-managed installs), `github.com`, `githubusercontent.com`, `raw.githubusercontent.com` (LOOT masterlists for sorting Bethesda mod plugins, cached for a day), `gitlab.com`, `codeberg.org`, `rpcs3.net` (user-triggered official RPCS3 patch database refresh), `archive.org` (user-triggered HD texture pack discovery and SHA-1 verified downloads for emulated games), `irori-app.github.io` (pre-resolved emulator catalog and release index), `dawn.wine`, `umu.openwinecomponents.org`, `aarongiles.com` (DREAMM releases), `richwhitehouse.com` (BigPEmu releases), `aka.ms` (Windows runtime help links), `flathub.org`, `dl.flathub.org`, `lizardbyte.dev`, `rclone.org`, plus any user-subscribed HTTPS JSON emulator catalogs and self-hosted GitLab/Forgejo origins (strict `https://`, validated manifests/paths, official IDs protected from override, and `fs_guard`-checked in-place updates) |
| Community themes and extensions catalog (opt-in / user-triggered) | `addons.irori.app` (signed catalog index, theme/pack downloads, anonymous metrics, and user-initiated submissions; zero startup traffic unless enabled or browsed) |
| Voluntary log upload (explicit button click, paths redacted) | `dpaste.com` |
| Cloud debrid for `.torrent` and `magnet:` downloads (opt-in, user API key in `<config>/debrid.json`) | `api.real-debrid.com`, `real-debrid.com`, `api.torbox.app`, `torbox.app`, `api.alldebrid.com`, `alldebrid.com` (zero startup traffic; Bearer/API key sent only to the selected provider; URLs stripped from transport errors) |
| Google Drive sync (opt-in, OAuth tokens in `<config>/sync/gdrive.json`) | `accounts.google.com`, `oauth2.googleapis.com`, `www.googleapis.com` (non-sensitive `drive.file` scope restricting access strictly to files Irori itself created; sign-in uses a short-lived `http://127.0.0.1:<ephemeral>/callback` loopback OAuth 2.0 PKCE listener closed immediately on callback, cancel, or timeout with zero idle ports; transport errors strip URLs via `.without_url()`; zero startup traffic when sync is off or offline) |
| Linux SC Controller profile switching (opt-in per game, local only) | Local UNIX domain socket `$XDG_CONFIG_HOME/scc/daemon.socket` only when the user runs an external `scc-daemon` and assigns a per-game profile (`iroriScControllerProfile`); zero network traffic, zero subprocesses, and completely idle when absent |

<details>
<summary><b>Optional external Aurelia Steam extension safeguards</b></summary>

The external Aurelia extension (`iroriSteamUseAurelia`) is disabled by default and never bundled in Irori releases (the Nix flake puts nixpkgs' `aurelia` on `PATH`, where it stays unused until enabled). It makes zero network calls and starts zero subprocesses until you explicitly enable it after acknowledging the Steam Terms of Service risk notice. When downloaded on demand from `Drackrath/Aurelia` on `github.com`, Irori verifies the binary's SHA-256 digest against the release `SHA256SUMS` file (failing closed on missing or mismatched checksums) before installing into `<data>/tools/aurelia/`. Irori never passes Steam credentials in CLI arguments or environment variables, and when `iroriSteamAureliaLaunch` is enabled, games with Valve Anti-Cheat (Steam category 8) or active AreWeAntiCheatYet anti-cheat automatically fall back to the official Steam client.

</details>

### 3. Connectivity Check (`iroriNetworkMode = auto`)

- Irori queries your operating system locally first (`ashpd::NetworkMonitor` cached via `CachedMonitor` on Linux, `GetNetworkConnectivityHint` on Windows, and `SCNetworkReachabilityGetFlags` on macOS in [`crates/platform/src/network.rs`](crates/platform/src/network.rs)) without sending external traffic.
- Only when the OS cannot report connectivity (for example minimal Linux sessions without a desktop portal) does Irori send a lightweight `HEAD` request to `www.gstatic.com/generate_204` so downloads pause and resume cleanly when going offline.
- Switching to offline mode (`iroriNetworkMode = offline`) disables all probes and outbound requests.

### 4. Opt-In BitTorrent Downloads (`iroriWebDownloads.bittorrent`)

Disabled by default. When explicitly turned on, Irori launches an external `aria2c` process on demand bound exclusively to loopback (`127.0.0.1`, `rpc-listen-all=false`) and authenticated with a random per-session `rpc-secret` stored in a `0o600` config file under Irori's cache directory (never passed in command-line arguments). Irori speaks to `aria2c` over local WebSocket JSON-RPC, enforces `--seed-time=0` and immediate removal on `aria2.onBtDownloadComplete` so completed torrents do not seed, and shuts `aria2c` down when idle, offline, or exiting.

> [!WARNING]
> Because BitTorrent is a peer-to-peer protocol, downloading a `.torrent` file or `magnet:` link exposes your IP address to peers and trackers in that swarm.

## Verifying Release Artifacts

Every official GitHub release ships with layered integrity checks and build provenance:

| Layer | How to verify |
| --- | --- |
| 🔍 Checksums | Compare your downloaded archive or installer against the `SHA256SUMS` file attached to the release. |
| 🧾 Software Bill of Materials | Inspect the deterministic CycloneDX 1.5 SBOM (`Irori-<version>-sbom.cdx.json`) generated from `Cargo.lock` by [`.github/scripts/generate_sbom.py`](.github/scripts/generate_sbom.py), covered by `SHA256SUMS` and SLSA provenance. |
| ✅ SLSA Build Provenance | Verify the GitHub Actions attestation produced by `actions/attest-build-provenance` in [`.github/workflows/release.yml`](.github/workflows/release.yml) with `gh attestation verify <downloaded-artifact> --repo irori-app/irori`. |
| 🍎 macOS Signing | Official `.dmg` releases are signed with Irori's Apple Developer ID and notarized via `xcrun notarytool`. |
| 🐧 Linux Repositories | Packages in `packages.irori.app` (`apt`, `dnf`, `zypper`, `pacman`) are signed with Irori's GPG packaging key. |
| 🪟 Windows Signing | Official release workflows integrate SignPath code signing when signing credentials are enabled. |

```bash
gh attestation verify <downloaded-artifact> --repo irori-app/irori
```

See the public [Code Signing Policy](https://irori.app/code-signing/) or the repository policy below for current signing status, key fingerprints, approvers, and verification details.

### Code Signing Policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

| Policy item | Details |
| --- | --- |
| Signed artifacts | Windows release binaries (`irori.exe`, `irori-sign-in.exe`, `irori-ext-host.exe`) and Inno Setup installers (`Irori-*-windows-setup.exe`, `Irori-*-windows-arm64-setup.exe`) published at `github.com/irori-app/irori`. |
| Build provenance | Every signed Windows artifact is compiled directly from public source in `irori-app/irori` by GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)) from a version tag (`v*`) on `main`. No binaries built on personal workstations are submitted for signing, and every Windows signing request requires manual approval. |
| Current status | Irori has been accepted into SignPath Foundation's open-source code signing program with release artifact configurations in [`.signpath/artifact-configurations/executables.xml`](.signpath/artifact-configurations/executables.xml) and [`.signpath/artifact-configurations/installer.xml`](.signpath/artifact-configurations/installer.xml); Windows builds remain unsigned until the production certificate is enabled. |
| Privacy | Irori collects no telemetry, analytics, or crash reports. All automatic and user-triggered network connections are documented in [Network and Privacy Policy](#network-and-privacy-policy) above. |

| Role | GitHub accounts |
| --- | --- |
| Committers and reviewers | `@EdwardTheBanker`, `@countradooku` |
| Approvers (repository administrators of `irori-app/irori`, 2FA required) | `@EdwardTheBanker`, `@countradooku` |

## Fuzzing Untrusted Parsers

An isolated `cargo-fuzz` workspace lives in [`fuzz/`](fuzz/README.md) (excluded from the default Cargo workspace so stable builds stay unaffected) with `libFuzzer` harnesses for untrusted-input parsers:

| Target | Untrusted input covered |
| --- | --- |
| `pe_parse` | Windows PE/COFF headers |
| `torrent_meta` | Bencoded `.torrent` files and `magnet:` URIs |
| `scripts_parse` | Community YAML/JSON install scripts |
| `rich_text_html` | Store HTML, BBCode, and Markdown announcements |
| `archive_guard` | Archive extraction paths and traversal attempts |
| `playnite_litedb` | Playnite LiteDB 4 database files |

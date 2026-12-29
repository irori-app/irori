//! Application-wide settings schema (`AppSettings`).
//!
//! `game` is merged into the top-level JSON object by custom `Serialize` /
//! `Deserialize` impls (`serde_flat`) to preserve Heroic's `config.json` layout
//! without `#[serde(flatten)]` monomorphization overhead. Irori-only fields use
//! the `irori*` camelCase prefix; never store credentials or API tokens here
//! (use `irori-secrets`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    AchievementToastPrefs, AmbientMediaPrefs, BackupPrefs, DEFAULT_ART_CACHE_LIMIT,
    DEFAULT_STEAM_TAG_LIMIT, FirewallMode, GameSettings, LauncherPaths, MacSteamBottleConfig,
    OverlayPrefs, ProtonCpuLevel, SandboxSettings, ScreenScraperPrefs, SunshinePrefs, SyncPrefs,
    UiPrefs, WebDownloadPrefs,
};

mod methods;
mod serde_flat;
pub(super) mod types;
pub use types::{
    DEFAULT_SAVE_SNAPSHOTS, DealsLayout, LauncherImports, LibraryFolder, LibraryTopSection,
    NotificationTime, TrayIconMode, folder_name, library_folder_of, same_folder,
};

/// Default Battle.net Ribbit region before the user picks one (`iroriBattlenetRegion`).
pub const DEFAULT_BATTLENET_REGION: &str = "us";

fn default_battlenet_region() -> String {
    DEFAULT_BATTLENET_REGION.into()
}

serde_flat::define_app_settings! {
    pub add_desktop_shortcuts: bool,
    pub add_start_menu_shortcuts: bool,
    pub add_steam_shortcuts: bool,
    pub auto_update_games: bool,
    pub check_for_updates_on_startup: bool,
    /// Minutes between background update checks.
    pub check_updates_interval: u32,
    pub custom_wine_paths: Vec<String>,
    pub dark_tray_icon: bool,
    /// Use the desktop icon theme's generic games icon (`applications-games`
    /// or `applications-games-symbolic`) in the Linux system tray instead of
    /// Irori's logo. Irori-only.
    #[serde(rename = "iroriGenericTrayIcon")]
    pub generic_tray_icon: bool,
    pub default_install_path: String,
    /// Install each store's games in a folder of the store's own inside
    /// `defaultInstallPath` (`Games/Irori/GOG/<game>`). Irori-only.
    #[serde(rename = "iroriInstallPerStore")]
    pub install_per_store: bool,
    /// Optional per-store install folder overrides (`runner.id()` -> folder path).
    /// Takes precedence over `defaultInstallPath` when set. Irori-only.
    #[serde(rename = "iroriStoreInstallFolders", default)]
    pub store_install_folders: BTreeMap<String, String>,
    /// Optional per-store default account IDs (`runner.id()` -> `account_id`)
    /// used when multiple accounts of a store own the same game. Irori-only.
    #[serde(rename = "iroriStoreDefaultAccounts", default)]
    pub store_default_accounts: BTreeMap<String, String>,
    /// Optional per-game account overrides (`GameId::key()` -> `account_id`)
    /// used when multiple accounts of a store own the same game. Irori-only.
    #[serde(rename = "iroriGameAccounts", default)]
    pub game_accounts: BTreeMap<String, String>,
    /// More folders games install into beside `defaultInstallPath`, each
    /// with a name (another drive, an SD card). Irori-only.
    #[serde(rename = "iroriLibraryFolders")]
    pub library_folders: Vec<LibraryFolder>,
    pub default_steam_path: String,
    pub default_wine_prefix_dir: String,
    pub disable_controller: bool,
    /// How controller input behaves (`iroriController`). Irori-only.
    #[serde(rename = "iroriController")]
    pub controller: crate::controller_prefs::ControllerPrefs,
    /// Big Picture's sounds and idle screen (`iroriBigPicture`). Irori-only.
    #[serde(rename = "iroriBigPicture")]
    pub big_picture: crate::big_picture_prefs::BigPicturePrefs,
    /// Previews and background music preferences (`iroriAmbientMedia`). Local-only.
    #[serde(rename = "iroriAmbientMedia", default)]
    pub ambient_media: AmbientMediaPrefs,
    /// Optional ScreenScraper integration (`iroriScreenScraper`). Local-only.
    #[serde(rename = "iroriScreenScraper", default)]
    pub screenscraper: ScreenScraperPrefs,
    pub disable_playtime_sync: bool,
    pub disable_logs: bool,
    pub disable_animations: bool,
    #[serde(rename = "discordRPC")]
    pub discord_rpc: bool,
    /// A Discord application ID of the user's own for Rich Presence,
    /// replacing [`DISCORD_APPLICATION_ID`]. Empty uses Irori's.
    pub discord_client_id: String,
    #[serde(rename = "disableGOGPresence")]
    pub disable_gog_presence: bool,
    pub download_no_https: bool,
    pub download_proton_to_steam: bool,
    /// Proton-CachyOS and Proton-Wineland builds for x86-64-v3 processors.
    /// Linux only; Irori-only.
    #[serde(rename = "iroriProtonCpuLevel")]
    pub proton_cpu_level: ProtonCpuLevel,
    pub egs_linked_path: String,
    pub exit_to_tray: bool,
    pub gamepad_repeat_delay: u32,
    pub gamepad_initial_repeat_delay: u32,
    pub no_tray_icon: bool,
    pub hide_changelogs_on_startup: bool,
    pub hide_window_on_protocol_launch: bool,
    pub library_top_section: LibraryTopSection,
    pub max_recent_games: u32,
    /// Download workers (0 = store default).
    pub max_workers: u32,
    /// Download bandwidth limit in KiB/s (0 = unlimited).
    pub max_download_speed: u32,
    pub minimize_on_launch: bool,
    pub start_in_console_mode: bool,
    pub start_in_tray: bool,
    /// Start Irori when the user logs in. Irori-only.
    #[serde(rename = "iroriStartWithSystem")]
    pub start_with_system: bool,
    /// When started with the system, start in the tray. Irori-only.
    #[serde(rename = "iroriStartWithSystemMinimized")]
    pub start_with_system_minimized: bool,
    pub allow_installation_broken_anticheat: bool,
    pub show_valve_proton: bool,
    /// Legacy SteamGridDB API key from pre-secrets builds (migrated to
    /// `<config>/steamgriddb.json` on load and cleared). Read the active key
    /// through `Backend::cached_steamgrid_api_key` instead.
    #[serde(
        rename = "steamGridDbApiKey",
        default,
        skip_serializing_if = "String::is_empty"
    )]
    pub legacy_steam_grid_db_api_key: String,
    pub comet_support: bool,
    /// On Windows, hand GOG Galaxy-installed games over to `GalaxyClient.exe`
    /// by default instead of starting their `.exe` directly. Irori-only.
    #[serde(rename = "iroriGogLaunchViaGalaxy")]
    pub gog_launch_via_galaxy: bool,
    pub zoom_platform: bool,
    /// The itch.io store (on by default; can be turned off). Irori-only.
    #[serde(rename = "iroriItchIo", alias = "emberItchIo")]
    pub itch_io: bool,
    /// The Game Jolt store (off until turned on). Irori-only.
    #[serde(rename = "iroriGameJolt")]
    pub game_jolt: bool,
    /// Include followed games in the Game Jolt library (on by default). Irori-only.
    #[serde(rename = "iroriGameJoltIncludeFollowed")]
    pub game_jolt_include_followed: bool,
    /// Include personal playlists in the Game Jolt library (on by default). Irori-only.
    #[serde(rename = "iroriGameJoltIncludePlaylists")]
    pub game_jolt_include_playlists: bool,
    /// Include browser-only / non-downloadable titles in the Game Jolt library (off by default). Irori-only.
    #[serde(rename = "iroriGameJoltShowBrowserOnly")]
    pub game_jolt_show_browser_only: bool,
    /// The Xbox store: Microsoft Store and PC Game Pass games, Linux only
    /// (off until turned on). Irori-only.
    #[serde(rename = "iroriXbox")]
    pub xbox: bool,
    /// PlayStation Network read-only library tracking (off until turned on).
    /// Irori-only.
    #[serde(rename = "iroriPsn", default)]
    pub psn: bool,
    /// Native Battle.net store integration (on by default; can be turned off).
    /// Uses `iroriBattlenetEnabled` rather than the legacy opt-in key
    /// `iroriBattlenet` (which older configs persisted as `false`) so existing
    /// installs see Battle.net in "Connect a store" while explicit Turn off
    /// persists `false`. Irori-only.
    #[serde(rename = "iroriBattlenetEnabled")]
    pub battlenet: bool,
    /// Preferred Battle.net Ribbit region (`us`, `eu`, `kr`, `tw`). Irori-only.
    #[serde(rename = "iroriBattlenetRegion", default = "default_battlenet_region")]
    pub battlenet_region: String,
    /// Opt-in Battle.net login services for on-demand game auto-login tokens
    /// (off by default). Irori-only.
    #[serde(rename = "iroriBattlenetServices", default)]
    pub battlenet_services: bool,
    /// Opt-in Battle.net Friends list and online presence (off by default).
    /// Irori-only.
    #[serde(default, rename = "iroriBattlenetFriends")]
    pub battlenet_friends: bool,
    /// The Microsoft Store market (two-letter region) the Xbox store's
    /// library, catalog and licences use; empty follows the interface
    /// language's region, else `US`. Irori-only.
    #[serde(rename = "iroriXboxMarket")]
    pub xbox_market: String,
    /// Detect locally installed Steam games and watch Steam's library folders
    /// (`iroriSteamLocal`). Defaults to `true` for existing configs and tests;
    /// brand-new desktop installs start with it off until the user connects
    /// Steam in onboarding, Stores, or Accounts. Irori-only.
    #[serde(rename = "iroriSteamLocal")]
    pub steam_local: bool,
    /// Start the Steam client silently in the system tray (`-silent`) when
    /// launching Steam games so the main Steam window does not pop up.
    /// Defaults to `true`. Irori-only.
    #[serde(rename = "iroriSteamSilentLaunch")]
    pub steam_silent_launch: bool,
    /// Launch Steam in Steam China mode (`-steamchina`) for games and Steam
    /// links. Takes effect the next time the Steam client starts. Irori-only.
    #[serde(
        default,
        rename = "iroriSteamChina",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub steam_china: bool,
    /// Extra command-line arguments passed to the Steam client executable.
    /// When set (or when `steam_china` is enabled), direct Steam invocation
    /// is preferred over the OS `steam://` URL handler so flags reach the
    /// client. Irori-only.
    #[serde(
        default,
        rename = "iroriSteamClientArgs",
        skip_serializing_if = "String::is_empty"
    )]
    pub steam_client_args: String,
    /// Keep new Steam favourites and manual collections synced into Irori
    /// automatically when Steam's local data changes (off by default).
    /// Irori-only.
    #[serde(
        default,
        rename = "iroriSteamSyncCollections",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub steam_sync_collections: bool,
    /// Optional external Aurelia backend for Steam installs, updates, cloud
    /// saves, and Steam Workshop (off by default). Irori-only.
    #[serde(rename = "iroriSteamUseAurelia")]
    pub steam_use_aurelia: bool,
    /// Launch non-VAC/non-anti-cheat Steam games through Aurelia when
    /// `iroriSteamUseAurelia` is on (off by default). Irori-only.
    #[serde(rename = "iroriSteamAureliaLaunch")]
    pub steam_aurelia_launch: bool,
    /// Custom path to an `aurelia` binary (`None` searches managed tools and `PATH`).
    #[serde(
        rename = "iroriAureliaPath",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub aurelia_path: Option<PathBuf>,
    /// UI language code ("en", "de", …).
    #[serde(rename = "uiLanguage")]
    pub ui_language: String,
    #[serde(rename = "iroriUi", alias = "emberUi")]
    pub ui: UiPrefs,
    /// Where offline installers and goodies are saved (each game in its own
    /// folder inside).
    #[serde(rename = "iroriExtrasPath", alias = "emberExtrasPath")]
    pub extras_path: String,
    /// macOS: where CrossOver keeps its bottles, when moved from
    /// `~/Library/Application Support/CrossOver/Bottles` ("" = there).
    #[serde(
        rename = "iroriCrossoverBottlesPath",
        alias = "emberCrossoverBottlesPath"
    )]
    pub crossover_bottles_path: String,
    /// Where the Wine manager installs the Wine and Proton builds it
    /// downloads, in `wine` and `proton` folders inside ("" = Irori's tools
    /// folder). Builds already installed stay where they are. Irori-only.
    #[serde(rename = "iroriCompatToolsPath")]
    pub compat_tools_path: String,
    /// The default emulator of each system (`psx` → `duckstation`); systems
    /// not listed use the first installed recommended emulator.
    #[serde(rename = "iroriSystemEngines", alias = "emberSystemEngines")]
    pub system_engines: BTreeMap<String, String>,
    /// Folders scanned for console and retro games.
    #[serde(rename = "iroriRomFolders", alias = "emberRomFolders")]
    pub rom_folders: Vec<String>,
    /// Optional per-folder system overrides (`"/path/to/folder"` -> `"ps2"`),
    /// overriding automatic folder-name resolution for that folder and its
    /// subfolders.
    #[serde(
        rename = "iroriRomFolderSystems",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub rom_folder_systems: BTreeMap<String, String>,
    /// Opt-in RomM self-hosted ROM library source (off until turned on). Irori-only.
    #[serde(rename = "iroriRomm", default)]
    pub romm: bool,
    /// Opt-in native RomM save synchronization via the Device Sync Protocol
    /// (off until turned on). Irori-only.
    #[serde(rename = "iroriRommSaveSync", default)]
    pub romm_save_sync: bool,
    /// Opt-in synchronization of compatible same-emulator/same-core save states
    /// with RomM (off until turned on). Irori-only.
    #[serde(rename = "iroriRommSyncStates", default)]
    pub romm_sync_states: bool,
    /// Default folder where ROMs downloaded from RomM are saved ("" = first
    /// configured ROM folder, else `<defaultInstallPath>/ROMs`). Irori-only.
    #[serde(rename = "iroriRommDownloadFolder", default)]
    pub romm_download_folder: String,
    /// Where the user keeps shared BIOS files ("" = not chosen).
    #[serde(rename = "iroriBiosFolder", alias = "emberBiosFolder")]
    pub bios_folder: String,
    /// Optional per-system BIOS folders (`ps2` -> `/path/to/ps2-bios`).
    /// Files in a system's folder are indexed alongside `bios_folder` and
    /// checked first for that system.
    #[serde(rename = "iroriSystemBiosFolders", default)]
    pub system_bios_folders: BTreeMap<String, String>,
    /// Optional root folder of portable emulators (e.g. `D:\Emulators`),
    /// scanned on demand when the Emulators page opens or on manual rescan
    /// (zero background polling).
    #[serde(rename = "iroriEmulatorsFolder", default)]
    pub emulators_folder: String,
    /// List games of Battle.net, EA app, Ubisoft Connect and Rockstar
    /// (off until turned on). Irori-only.
    #[serde(
        rename = "iroriThirdPartyLaunchers",
        alias = "emberThirdPartyLaunchers"
    )]
    pub third_party_launchers: bool,
    /// Minutes between rescans of the third-party launchers' games, so
    /// games installed in a launcher show up without a refresh; 0 rescans
    /// only on a refresh. Irori-only.
    #[serde(rename = "iroriLaunchersRescan")]
    pub launchers_rescan: u32,
    /// Install new builds of components (DXVK, Wine, emulators) as soon as
    /// the daily check finds them. Irori-only.
    #[serde(rename = "iroriAutoUpdateComponents")]
    pub auto_update_components: bool,
    /// Hour automatic updates may start, `0`..`23`; empty for any. Irori-only.
    #[serde(rename = "iroriAutoUpdateFrom")]
    pub auto_update_from: String,
    /// Hour automatic updates stop starting, `0`..`23`; empty for any.
    /// Earlier than `auto_update_from` means past midnight. Irori-only.
    #[serde(rename = "iroriAutoUpdateUntil")]
    pub auto_update_until: String,
    /// Hold automatic updates on a metered connection. Irori-only.
    #[serde(rename = "iroriAutoUpdateUnmetered")]
    pub auto_update_unmetered: bool,
    /// Look for new versions of Irori once a day. Irori-only; about Irori
    /// itself, where `checkForUpdatesOnStartup` is about games.
    #[serde(rename = "iroriCheckForAppUpdates")]
    pub check_for_app_updates: bool,
    /// Show deals from GOG and other stores on the Stores page; off, they
    /// are neither shown nor asked for. Irori-only.
    #[serde(rename = "iroriDeals")]
    pub deals: bool,
    /// Preferred country code (`""` = Auto from system locale) for regional
    /// store deals (`iroriDealsRegion`). Irori-only.
    #[serde(rename = "iroriDealsRegion")]
    pub deals_region: String,
    /// Grid or compact list layout on the Stores Deals tab
    /// (`iroriDealsLayout`). Irori-only.
    #[serde(rename = "iroriDealsLayout")]
    pub deals_layout: DealsLayout,
    /// Hide base games already owned in the library on the Stores Deals tab
    /// (`iroriDealsHideOwned`). Irori-only.
    #[serde(rename = "iroriDealsHideOwned")]
    pub deals_hide_owned: bool,
    /// Deal stores hidden by the user on the Stores Deals tab
    /// (`iroriDealsHiddenStores`), stored as normalized store keys
    /// (`"steam"`, `"gog"`, `"epic"`, `"gmg"`, `"fanatical"`, `"humble"`,
    /// `"gamesplanet"`, etc.). Irori-only.
    #[serde(
        rename = "iroriDealsHiddenStores",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub deals_hidden_stores: Vec<String>,
    /// Show the Recomp catalog tab on the Stores page; off, it is neither
    /// shown nor requested. Irori-only.
    #[serde(rename = "iroriRecomps")]
    pub recomps: bool,
    /// Extra backup folders searched only by Recomps (never scanned into the
    /// emulation library). Irori-only.
    #[serde(
        rename = "iroriRecompSources",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub recomp_sources: Vec<String>,
    /// Optional override URL for the Recomp JSON catalog (empty uses the
    /// default RecompLauncher PC catalog). Irori-only.
    #[serde(rename = "iroriRecompsCatalogUrl", default)]
    pub recomps_catalog_url: String,
    /// Show the unified PC Mod Store tab on the Stores page. Irori-only.
    #[serde(rename = "iroriModStore")]
    pub mod_store: bool,
    /// Whether Irori probes the connection, takes it as working, or works
    /// offline and never reaches the internet. Irori-only.
    #[serde(rename = "iroriNetworkMode")]
    pub network_mode: irori_core::NetworkMode,
    /// Seconds a network request may take (10–600), for slow or unreliable
    /// connections; 0 keeps Irori's own timeouts. Irori-only.
    #[serde(rename = "iroriNetworkTimeout")]
    pub network_timeout: u32,
    /// Snapshots of a game's saves kept from before cloud syncs that could
    /// replace them (0–50); 0 takes none. Irori-only.
    #[serde(rename = "iroriSaveSnapshots")]
    pub save_snapshots: u32,
    /// Open a game's log when it starts. Irori-only.
    #[serde(rename = "iroriShowLogOnLaunch")]
    pub show_log_on_launch: bool,
    /// Announce the achievements a session unlocked once the game exits.
    /// Irori-only.
    #[serde(rename = "iroriAchievementNotices")]
    pub achievement_notices: bool,
    /// Start desktop notifications with a symbol for what happened (a
    /// download done or failed, an achievement…). Irori-only.
    #[serde(rename = "iroriNotificationEmoji")]
    pub notification_emoji: bool,
    /// How long notifications with buttons (Play, Retry…) stay up.
    /// Irori-only.
    #[serde(rename = "iroriNotificationTime")]
    pub notification_time: NotificationTime,
    /// How unlocks show while the game runs: over the game, and with which
    /// lines. Irori-only.
    #[serde(rename = "iroriAchievementToast")]
    pub achievement_toast: AchievementToastPrefs,
    /// Suppress emulator-native RetroAchievements on-screen display (OSD)
    /// notifications when Irori configures emulators so only Irori's own
    /// achievement toast appears. Off by default. Irori-only.
    #[serde(rename = "iroriSuppressEmulatorRaOsd", default)]
    pub suppress_emulator_ra_osd: bool,
    /// Read the achievements that Steam API emulators (Goldberg, gbe_fork,
    /// CODEX-style) keep in a game's own files, for games Irori starts from
    /// their own executable. Irori-only.
    #[serde(rename = "iroriFileAchievements")]
    pub file_achievements: bool,
    /// Fill gaps from IGDB (requires personal Twitch app in `irori_secrets`). Off by default.
    #[serde(rename = "iroriIgdb")]
    pub igdb: bool,
    /// Fill visual novel gaps from VNDB (public API, no account). Off by default.
    #[serde(rename = "iroriVndb")]
    pub vndb: bool,
    #[serde(rename = "iroriMetadataOrder", default)]
    pub metadata_order: Vec<String>,
    /// Off by default; the art picker's and the palette's download turn it on. Irori-only.
    #[serde(rename = "iroriLaunchBox", default)]
    pub launchbox: bool,
    /// Show transparent cartridge or disc art behind emulated game logos on
    /// Game pages and Big Picture. On by default (emulated games only). Irori-only.
    #[serde(rename = "iroriPhysicalMediaLogos")]
    pub physical_media_logos: bool,
    /// Keyless PC metadata and artwork fallback from LizardByte GameDB (on demand).
    #[serde(rename = "iroriGameDb")]
    pub gamedb: bool,
    /// Keyless metadata and artwork fallback from Lutris (on demand).
    #[serde(rename = "iroriLutris")]
    pub lutris: bool,
    /// Last-resort localized description fallback from Wikipedia (on demand).
    #[serde(rename = "iroriWikipedia")]
    pub wikipedia: bool,
    /// Automatically fill empty artwork slots for newly added games. Irori-only.
    #[serde(rename = "iroriAutoFillArtwork")]
    pub auto_fill_artwork: bool,
    /// Link games of other stores to the Steam app of their exact title
    /// (edition words aside, and a release year apart at most), for
    /// Steam's tags, ProtonDB and screenshots, when no source names their
    /// Steam app. Off by default. Irori-only.
    #[serde(rename = "iroriSteamTitleMatch")]
    pub steam_title_match: bool,
    /// Steam tags each game keeps, strongest first (5–20); tags far fewer
    /// players gave than the strongest are left out too. Irori-only.
    #[serde(rename = "iroriSteamTagLimit")]
    pub steam_tag_limit: u32,
    /// Show the News tab on the Stores page and on linked game pages; off,
    /// news is neither shown nor asked for. Irori-only.
    #[serde(rename = "iroriNews")]
    pub news: bool,
    /// Hide promotional, sale, bundle, and award-voting posts on the Stores
    /// News tab (`iroriNewsHidePromos`). Irori-only.
    #[serde(rename = "iroriNewsHidePromos")]
    pub news_hide_promos: bool,
    /// The user's own launch presets. Irori-only.
    #[serde(rename = "iroriLaunchPresets")]
    pub launch_presets: Vec<crate::launch_extras::LaunchPreset>,
    /// User-saved custom Winetricks prefix profiles (`iroriPrefixProfiles`).
    /// Irori-only.
    #[serde(rename = "iroriPrefixProfiles", default)]
    pub prefix_profiles: Vec<crate::prefix_profiles::CustomPrefixProfile>,
    /// The Ludusavi program to run for save backups; empty finds it on
    /// `PATH`, in the usual install folders or on Flathub. Irori-only.
    #[serde(rename = "iroriLudusaviPath")]
    pub ludusavi_path: String,
    /// Where Ludusavi keeps the backups Irori makes; empty for Ludusavi's
    /// own backup folder. Irori-only.
    #[serde(rename = "iroriLudusaviBackupPath")]
    pub ludusavi_backup_path: String,
    /// Full backups Ludusavi keeps of each game when Irori backs it up
    /// (1–255); 0 keeps Ludusavi's own setting. Irori-only.
    #[serde(rename = "iroriLudusaviFullLimit")]
    pub ludusavi_full_limit: u32,
    /// Differential backups Ludusavi keeps per full one ("0"–"255"); empty
    /// keeps Ludusavi's own setting. Irori-only.
    #[serde(rename = "iroriLudusaviDifferentialLimit")]
    pub ludusavi_differential_limit: String,
    /// Largest size of the art cache on disk in MiB (downloaded art and the
    /// thumbnails cut from it); the least recently used art goes first.
    /// 0 = no cap. Irori-only.
    #[serde(rename = "iroriArtCacheLimit")]
    pub art_cache_limit: u32,
    /// Other launchers whose new games Irori keeps importing. Irori-only.
    #[serde(rename = "iroriLauncherImports")]
    pub launcher_imports: LauncherImports,
    /// User-selected custom folders for external launchers. Irori-only.
    #[serde(rename = "iroriLauncherPaths", default)]
    pub launcher_paths: LauncherPaths,
    /// Shortcuts of a Windows program take the program's own icon before the
    /// store's art (a custom game icon still takes precedence). Irori-only.
    #[serde(rename = "iroriShortcutIconFromExe")]
    pub shortcut_icon_from_exe: bool,
    /// Scheduled backups. Irori-only; stays on this computer (backups and
    /// restores leave it alone).
    #[serde(rename = "iroriBackups")]
    pub backups: BackupPrefs,
    /// Library sync between computers. Irori-only; stays on this computer.
    #[serde(rename = "iroriSync")]
    pub sync: SyncPrefs,
    /// Irori's games in Sunshine, the game-streaming host. Irori-only; stays
    /// on this computer.
    #[serde(rename = "iroriSunshine")]
    pub sunshine: SunshinePrefs,
    /// The in-game overlay on the controller's Guide button. Irori-only;
    /// Linux only for now.
    #[serde(rename = "iroriOverlay")]
    pub overlay: OverlayPrefs,
    /// Global Performance HUD settings (MangoHud on Linux, Metal HUD on macOS).
    /// Irori-only.
    #[serde(rename = "iroriHud", default)]
    pub hud: crate::hud::GlobalHudSettings,
    /// Direct HTTP/HTTPS link and opt-in BitTorrent download manager settings
    /// (`iroriWebDownloads`). Irori-only.
    #[serde(rename = "iroriWebDownloads")]
    pub web_downloads: WebDownloadPrefs,
    /// macOS: configured Windows Steam bottle (CrossOver, Whisky, managed Wine
    /// prefix, or custom prefix) for scanning and launching Windows-only Steam
    /// games (`iroriMacSteamBottle`). Irori-only.
    #[serde(
        rename = "iroriMacSteamBottle",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub mac_steam_bottle: Option<MacSteamBottleConfig>,
    /// Windows sandbox WFP firewall mode (`iroriFirewallMode`). Irori-only.
    #[serde(default, rename = "iroriFirewallMode")]
    pub firewall_mode: FirewallMode,
    /// Per-store default sandbox settings (`iroriStoreSandbox`, keyed by `runner.id()`).
    #[serde(default, rename = "iroriStoreSandbox")]
    pub store_sandbox: BTreeMap<String, SandboxSettings>,
    /// Enabled out-of-process extension IDs (`iroriEnabledExtensions`). Irori-only.
    #[serde(
        default,
        rename = "iroriEnabledExtensions",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub enabled_extensions: Vec<String>,
}

pub const METADATA_SOURCES: [&str; 10] = [
    "Store",
    "Steam",
    "IGDB",
    "GameDB",
    "LaunchBox",
    "Lutris",
    "VNDB",
    "ScreenScraper",
    "Wikipedia",
    "SteamGridDB",
];
impl AppSettings {
    pub fn ordered_sources(&self) -> Vec<&'static str> {
        let mut order = METADATA_SOURCES.to_vec();
        order.sort_by_key(|s| {
            self.metadata_order
                .iter()
                .position(|k| k == s)
                .unwrap_or(usize::MAX)
        });
        order
    }
}
impl Default for AppSettings {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let (games, extras) = types::default_folders_for(
            &home,
            dirs::download_dir(),
            irori_core::paths::portable_root(),
        );
        Self {
            extras_path: extras.to_string_lossy().into_owned(),
            crossover_bottles_path: String::new(),
            compat_tools_path: String::new(),
            system_engines: BTreeMap::new(),
            rom_folders: Vec::new(),
            rom_folder_systems: BTreeMap::new(),
            romm: false,
            romm_save_sync: false,
            romm_sync_states: false,
            romm_download_folder: String::new(),
            bios_folder: String::new(),
            emulators_folder: String::new(),
            system_bios_folders: BTreeMap::new(),
            third_party_launchers: false,
            launchers_rescan: 5,
            auto_update_components: false,
            auto_update_from: String::new(),
            auto_update_until: String::new(),
            auto_update_unmetered: false,
            check_for_app_updates: true,
            deals: true,
            deals_region: String::new(),
            deals_layout: DealsLayout::Grid,
            deals_hide_owned: true,
            deals_hidden_stores: Vec::new(),
            recomps: true,
            recomp_sources: Vec::new(),
            recomps_catalog_url: String::new(),
            mod_store: true,
            network_mode: irori_core::NetworkMode::Auto,
            network_timeout: 0,
            save_snapshots: DEFAULT_SAVE_SNAPSHOTS,
            show_log_on_launch: false,
            achievement_notices: true,
            notification_emoji: true,
            notification_time: NotificationTime::Seconds15,
            achievement_toast: AchievementToastPrefs::default(),
            suppress_emulator_ra_osd: false,
            file_achievements: false,
            igdb: false,
            vndb: false,
            metadata_order: Vec::new(),
            launchbox: false,
            physical_media_logos: true,
            gamedb: true,
            lutris: true,
            wikipedia: true,
            auto_fill_artwork: true,
            steam_title_match: false,
            steam_tag_limit: DEFAULT_STEAM_TAG_LIMIT,
            news: true,
            news_hide_promos: false,
            launch_presets: Vec::new(),
            prefix_profiles: Vec::new(),
            ludusavi_path: String::new(),
            ludusavi_backup_path: String::new(),
            art_cache_limit: DEFAULT_ART_CACHE_LIMIT,
            ludusavi_full_limit: 0,
            ludusavi_differential_limit: String::new(),
            backups: BackupPrefs::default(),
            sync: SyncPrefs::default(),
            sunshine: SunshinePrefs::default(),
            overlay: OverlayPrefs::default(),
            hud: crate::hud::GlobalHudSettings::default(),
            web_downloads: WebDownloadPrefs::default(),
            mac_steam_bottle: None,
            firewall_mode: FirewallMode::default(),
            store_sandbox: BTreeMap::new(),
            enabled_extensions: Vec::new(),
            game: GameSettings::default(),
            add_desktop_shortcuts: false,
            add_start_menu_shortcuts: false,
            add_steam_shortcuts: false,
            launcher_imports: LauncherImports::default(),
            launcher_paths: LauncherPaths::default(),
            shortcut_icon_from_exe: true,
            auto_update_games: false,
            check_for_updates_on_startup: true,
            check_updates_interval: 30,
            custom_wine_paths: Vec::new(),
            dark_tray_icon: false,
            generic_tray_icon: false,
            default_install_path: games.to_string_lossy().into_owned(),
            install_per_store: false,
            store_install_folders: BTreeMap::new(),
            store_default_accounts: BTreeMap::new(),
            game_accounts: BTreeMap::new(),
            library_folders: Vec::new(),
            default_steam_path: irori_core::platform::steam_dir()
                .to_string_lossy()
                .into_owned(),
            default_wine_prefix_dir: games.join("Prefixes").to_string_lossy().into_owned(),
            disable_controller: false,
            controller: Default::default(),
            big_picture: Default::default(),
            ambient_media: Default::default(),
            screenscraper: Default::default(),
            disable_playtime_sync: false,
            disable_logs: false,
            disable_animations: false,
            discord_rpc: false,
            discord_client_id: String::new(),
            disable_gog_presence: false,
            download_no_https: false,
            download_proton_to_steam: false,
            proton_cpu_level: ProtonCpuLevel::Auto,
            egs_linked_path: String::new(),
            exit_to_tray: false,
            gamepad_repeat_delay: 50,
            gamepad_initial_repeat_delay: 300,
            no_tray_icon: false,
            hide_changelogs_on_startup: false,
            hide_window_on_protocol_launch: false,
            library_top_section: LibraryTopSection::RecentlyPlayed,
            max_recent_games: 8,
            max_workers: 0,
            max_download_speed: 0,
            minimize_on_launch: false,
            start_in_console_mode: false,
            start_in_tray: false,
            start_with_system: false,
            start_with_system_minimized: true,
            allow_installation_broken_anticheat: false,
            show_valve_proton: false,
            legacy_steam_grid_db_api_key: String::new(),
            comet_support: true,
            gog_launch_via_galaxy: false,
            zoom_platform: true,
            itch_io: true,
            game_jolt: false,
            game_jolt_include_followed: true,
            game_jolt_include_playlists: true,
            game_jolt_show_browser_only: false,
            xbox: false,
            psn: false,
            battlenet: true,
            battlenet_region: default_battlenet_region(),
            battlenet_services: false,
            battlenet_friends: false,
            xbox_market: String::new(),
            steam_local: true,
            steam_silent_launch: true,
            steam_china: false,
            steam_client_args: String::new(),
            steam_sync_collections: false,
            steam_use_aurelia: false,
            steam_aurelia_launch: false,
            aurelia_path: None,
            ui_language: "en".into(),
            ui: UiPrefs::default(),
        }
    }
}

/// Irori's Discord application (client) ID, which Rich Presence shows as
/// "Irori". It is public, not a secret: the project owner created the
/// Discord application "Irori" at discord.com/developers/applications and
/// copied its Application ID from General Information. Rich Presence sends
/// Irori's hosted PNG mark (`https://irori.app/brand/irori-discord.png`,
/// generated from `assets/brand/irori-discord.svg`) so both Irori's default
/// application and custom `discordClientId` apps display the current logo.
/// Left empty, Rich Presence stays off unless the user enters an application
/// ID of their own (`discordClientId`).
pub const DISCORD_APPLICATION_ID: &str = "1568789394926870640";

impl AppSettings {
    /// Root folder holding each game's own Wine prefix (`<root>/<name>`):
    /// `default_wine_prefix_dir` when set, else `Prefixes` inside
    /// `default_install_path`, with a leading `~` expanded.
    pub fn wine_prefixes_root(&self) -> PathBuf {
        let dir = self.default_wine_prefix_dir.trim();
        if dir.is_empty() {
            irori_core::paths::expand_home(&self.default_install_path).join("Prefixes")
        } else {
            irori_core::paths::expand_home(dir)
        }
    }

    /// Active system tray icon mode derived from `no_tray_icon`,
    /// `dark_tray_icon`, and `generic_tray_icon` for the current host platform.
    pub fn tray_icon_mode(&self) -> TrayIconMode {
        TrayIconMode::from_flags(
            self.no_tray_icon,
            self.dark_tray_icon,
            self.generic_tray_icon,
            irori_core::HostPlatform::current(),
        )
    }

    /// Set the system tray icon mode, updating `no_tray_icon`,
    /// `dark_tray_icon`, and `generic_tray_icon` atomically.
    pub fn set_tray_icon_mode(&mut self, mode: TrayIconMode) {
        let (no_tray, dark, generic) = mode.to_flags();
        self.no_tray_icon = no_tray;
        self.dark_tray_icon = dark;
        self.generic_tray_icon = generic;
    }

    /// The Discord application Rich Presence speaks for: the user's own, else
    /// Irori's. `None` while Rich Presence is off or there is no ID at all.
    pub fn discord_application(&self) -> Option<String> {
        if !self.discord_rpc {
            return None;
        }
        let own = self.discord_client_id.trim();
        let id = if own.is_empty() {
            DISCORD_APPLICATION_ID
        } else {
            own
        };
        (!id.is_empty()).then(|| id.to_string())
    }
}

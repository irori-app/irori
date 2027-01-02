use super::options::{
    AURELIA_STEAM_MODE, GOG_LAUNCH_MODE, LUDUSAVI_INTERVAL, SESSION_TRACK_MODE, STEAM_RUNTIME,
};
use super::types::{
    CustomKind,
    FieldKind::{self, Choice, Custom, Panel, Text, Toggle},
    FieldSection::{Artwork, CloudSaves, Launch},
    FieldSpec,
    Label::{Key, Verbatim},
    PanelKind, TextKind, game, game_only,
};

const G_CMD: &str = "settings.group.command";
const G_INT: &str = "settings.group.integrations";
const G_WRAP: &str = "settings.group.wrappers_and_environment";
const G_SCR: &str = "settings.group.scripts";
const G_ONL: &str = "settings.group.online";
const G_SBX: &str = "settings.group.sandbox";
const G_LOC: &str = "settings.group.locations";
const G_LUDU: &str = "settings.group.ludusavi";

const fn lnch(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    game(p, l, Launch, g, k)
}

const fn lnch_only(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    game_only(p, l, Launch, g, k)
}

const fn cloud(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    game(p, l, CloudSaves, g, k)
}

const fn cloud_only(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    game_only(p, l, CloudSaves, g, k)
}

pub(super) const FIELDS: &[FieldSpec] = &[
    // ---- Launch ----
    lnch(
        "panel.launchPresets",
        "settings.field.panel_launch_presets.label",
        "settings.group.presets",
        Panel(PanelKind::LaunchPresets),
    )
    .tooltip("settings.field.panel_launch_presets.tip")
    .keywords(&[
        "preset",
        "profile",
        "template",
        "steam deck",
        "nvidia",
        "latency",
        "32-bit",
        "apply",
    ]),
    lnch(
        "launcherArgs",
        "settings.field.launcher_args.label",
        G_CMD,
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.launcher_args.tip")
    .placeholder(Verbatim("-nolauncher"))
    .keywords(&["arguments", "args", "parameters", "command line"]),
    lnch_only(
        "panel.howItStarts",
        "settings.field.panel_how_it_starts.label",
        G_CMD,
        Panel(PanelKind::HowItStarts),
    )
    .tooltip("settings.field.panel_how_it_starts.help")
    .keywords(&[
        "how it starts",
        "command",
        "preview",
        "variables",
        "environment",
        "wrappers",
        "copy",
    ]),
    lnch_only(
        "panel.steamLaunchOptions",
        "settings.field.panel_steam_launch.label",
        G_CMD,
        Panel(PanelKind::SteamLaunchOptions),
    )
    .tooltip("settings.field.panel_steam_launch.tip")
    .keywords(&[
        "steam",
        "launch options",
        "%command%",
        "arguments",
        "variables",
        "properties",
    ]),
    lnch_only(
        "iroriAureliaSteamMode",
        "settings.field.aurelia_steam_mode.label",
        G_CMD,
        Choice(AURELIA_STEAM_MODE),
    )
    .help("settings.field.aurelia_steam_mode.help")
    .tooltip("settings.field.aurelia_steam_mode.tip")
    .keywords(&[
        "aurelia",
        "steam",
        "host",
        "standalone",
        "wine",
        "bridge",
        "launch target",
        "steamclient",
    ]),
    lnch_only(
        "iroriGogLaunchMode",
        "settings.field.gog_launch_mode.label",
        G_CMD,
        Choice(GOG_LAUNCH_MODE),
    )
    .help("settings.field.gog_launch_mode.help")
    .tooltip("settings.field.gog_launch_mode.tip")
    .keywords(&[
        "gog",
        "galaxy",
        "galaxyclient",
        "direct",
        "launcher",
        "handoff",
    ]),
    lnch_only(
        "targetExe",
        "settings.field.target_exe.label",
        G_CMD,
        Text(TextKind::File),
    )
    .tooltip("settings.field.target_exe.tip")
    .placeholder(Key("settings.field.target_exe.placeholder"))
    .keywords(&[
        "exe",
        "executable",
        "override",
        "alternative",
        "mod",
        "editor",
        "map editor",
        "creation kit",
        "construction set",
        "script extender",
    ]),
    lnch_only(
        "iroriBypassLauncher",
        "settings.field.bypass_launcher.label",
        G_CMD,
        Toggle,
    )
    .tooltip("settings.field.bypass_launcher.tip")
    .keywords(&[
        "bypass",
        "launcher",
        "secondary",
        "skip",
        "morrowind",
        "skyrim",
        "fallout",
        "oblivion",
        "direct",
        "prelauncher",
    ]),
    lnch_only(
        "iroriWorkingDir",
        "settings.field.working_dir.label",
        G_CMD,
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.working_dir.tip")
    .placeholder(Key("settings.field.working_dir.placeholder"))
    .keywords(&["working directory", "cwd", "flatpak", "folder", "start in"]),
    lnch_only(
        "iroriSessionTrackMode",
        "settings.field.session_track_mode.label",
        G_CMD,
        Choice(SESSION_TRACK_MODE),
    )
    .tooltip("settings.field.session_track_mode.tip")
    .keywords(&[
        "track", "session", "playtime", "process", "folder", "launcher", "flatpak",
    ]),
    lnch_only(
        "iroriSessionTrackProcess",
        "settings.field.session_track_process.label",
        G_CMD,
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.session_track_process.tip")
    .placeholder(Key("settings.field.session_track_process.placeholder"))
    .keywords(&["track", "process", "playtime", "launcher", "flatpak"]),
    lnch_only(
        "iroriSessionTrackFolder",
        "settings.field.session_track_folder.label",
        G_CMD,
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.session_track_folder.tip")
    .placeholder(Key("settings.field.session_track_folder.placeholder"))
    .keywords(&["track", "folder", "playtime", "launcher", "flatpak"]),
    lnch(
        "language",
        "settings.field.language.label",
        G_CMD,
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.language.tip")
    .placeholder(Key("settings.field.language.placeholder"))
    .keywords(&["language", "locale", "translation"]),
    lnch_only(
        "iroriControllerProfile",
        "settings.field.controller_profile.label",
        G_CMD,
        Custom(CustomKind::ControllerProfile),
    )
    .tooltip("settings.field.controller_profile.help")
    .keywords(&[
        "controller",
        "gamepad",
        "remap",
        "profile",
        "buttons",
        "sdl",
        "controle",
    ]),
    lnch_only(
        "iroriScControllerProfile",
        "settings.field.sc_controller_profile.label",
        G_CMD,
        Custom(CustomKind::ScControllerProfile),
    )
    .needs(&[super::types::Need::Linux])
    .tooltip("settings.field.sc_controller_profile.help")
    .keywords(&[
        "sc-controller",
        "scc",
        "controller",
        "gamepad",
        "gyro",
        "profile",
    ]),
    lnch_only(
        "iroriVirtualXboxPad",
        "settings.field.virtual_xbox_pad.label",
        G_CMD,
        Custom(CustomKind::VirtualXboxPad),
    )
    .needs(&[super::types::Need::Linux])
    .tooltip("settings.field.virtual_xbox_pad.help")
    .keywords(&[
        "uinput",
        "virtual",
        "xbox",
        "360",
        "xinput",
        "controller",
        "gamepad",
        "remap",
    ]),
    lnch_only(
        "iroriSteamAppId",
        "settings.field.steam_app_id.label",
        "settings.group.achievements",
        // An app id, or `none` for a game Steam doesn't sell.
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.steam_app_id.tip")
    .placeholder(Key("settings.field.steam_app_id.placeholder"))
    .keywords(&[
        "achievements",
        "steam",
        "app id",
        "appid",
        "goldberg",
        "gbe",
        "link",
        "tags",
        "protondb",
    ]),
    lnch_only(
        "iroriInSunshine",
        "settings.field.in_sunshine.label",
        "settings.group.streaming",
        Toggle,
    )
    .tooltip("settings.field.in_sunshine.tip")
    .keywords(&[
        "sunshine",
        "apollo",
        "moonlight",
        "stream",
        "hide",
        "exclude",
    ]),
    lnch_only(
        "iroriDiscordPresence",
        "settings.field.discord_presence.label",
        G_INT,
        Toggle,
    )
    .tooltip("settings.field.discord_presence.tip")
    .keywords(&["discord", "presence", "rpc", "rich presence", "hide"]),
    lnch_only(
        "iroriSteamOverlay",
        "settings.field.steam_overlay.label",
        G_INT,
        Toggle,
    )
    .help("settings.field.steam_overlay.help")
    .keywords(&["steam", "overlay", "shortcut", "non-steam", "game mode"]),
    lnch(
        "steamRuntime",
        "settings.field.steam_runtime.label",
        "settings.group.native_linux",
        Choice(STEAM_RUNTIME),
    )
    .tooltip("settings.field.steam_runtime.tip")
    .keywords(&[
        "runtime",
        "scout",
        "soldier",
        "sniper",
        "native",
        "container",
        "steam",
    ])
    .native_only(),
    lnch_only(
        "iroriRosetta",
        "settings.field.rosetta.label",
        "settings.group.native_mac",
        Toggle,
    )
    .tag(Verbatim("macOS"))
    .tooltip("settings.field.rosetta.help")
    .keywords(&["rosetta", "intel", "x86", "apple silicon", "arch", "mac"])
    .native_only(),
    lnch(
        "wrapperOptions",
        "settings.field.wrapper_options.label",
        G_WRAP,
        Custom(CustomKind::Wrappers),
    )
    .tooltip("settings.field.wrapper_options.tip")
    .keywords(&["wrapper", "prefix command", "strace", "obs-gamecapture"]),
    lnch(
        "enviromentOptions",
        "settings.field.environment_options.label",
        G_WRAP,
        Custom(CustomKind::EnvVars),
    )
    .tooltip("settings.field.environment_options.tip")
    .keywords(&["environment", "env", "variables", "dll overrides"]),
    lnch(
        "beforeLaunchScriptPath",
        "settings.field.before_launch_script_path.label",
        G_SCR,
        Text(TextKind::File),
    )
    .tooltip("settings.field.before_launch_script_path.tip")
    .keywords(&["script", "before", "pre-launch"]),
    lnch(
        "iroriBeforeLaunchScriptAlongside",
        "settings.field.before_launch_script_alongside.label",
        G_SCR,
        Toggle,
    )
    .tooltip("settings.field.before_launch_script_alongside.tip")
    .keywords(&[
        "script",
        "before",
        "pre-launch",
        "alongside",
        "background",
        "wait",
        "server",
    ]),
    lnch(
        "afterLaunchScriptPath",
        "settings.field.after_launch_script_path.label",
        G_SCR,
        Text(TextKind::File),
    )
    .tooltip("settings.field.after_launch_script_path.tip")
    .keywords(&["script", "after", "post-exit"]),
    lnch_only(
        "panel.actions",
        "settings.field.panel_actions.label",
        "settings.group.actions",
        Panel(PanelKind::UserActions),
    )
    .tooltip("settings.field.panel_actions.help")
    .keywords(&[
        "action",
        "actions",
        "mod manager",
        "tool",
        "editor",
        "link",
        "wiki",
        "beside play",
    ]),
    lnch(
        "panel.launchPrograms",
        "settings.field.panel_launch_programs.label",
        "settings.group.programs",
        Panel(PanelKind::LaunchPrograms),
    )
    .tooltip("settings.field.panel_launch_programs.tip")
    .keywords(&[
        "program",
        "alongside",
        "trainer",
        "overlay",
        "voice chat",
        "discord",
        "mod loader",
        "companion",
        "start with",
    ]),
    lnch_only(
        "offlineMode",
        "settings.field.offline_mode.label",
        G_ONL,
        Toggle,
    )
    .tag(Verbatim("Epic"))
    .tooltip("settings.field.offline_mode.tip")
    .keywords(&["offline", "network", "internet"]),
    lnch_only(
        "ignoreGameUpdates",
        "settings.field.ignore_game_updates.label",
        G_ONL,
        Toggle,
    )
    .tooltip("settings.field.ignore_game_updates.tip")
    .keywords(&["update", "ignore", "pin", "version"]),
    lnch(
        "panel.windows-sandbox",
        "settings.field.windows_sandbox.label",
        G_SBX,
        Panel(PanelKind::WindowsSandbox),
    )
    .tooltip("settings.field.windows_sandbox.tip")
    .keywords(&[
        "sandbox",
        "windows",
        "account",
        "irori-sandbox",
        "isolate",
        "uac",
        "setup",
        "firewall",
        "wfp",
        "persistent",
        "temporary",
    ]),
    lnch(
        "iroriSandbox.noNetwork",
        "settings.field.sandbox_no_network.label",
        G_SBX,
        Toggle,
    )
    .tooltip("settings.field.sandbox_no_network.tip")
    .keywords(&[
        "sandbox",
        "bubblewrap",
        "bwrap",
        "windows",
        "firewall",
        "network",
        "internet",
        "untrusted",
        "isolate",
    ]),
    lnch(
        "iroriSandbox.noHome",
        "settings.field.sandbox_no_home.label",
        G_SBX,
        Toggle,
    )
    .tooltip("settings.field.sandbox_no_home.tip")
    .keywords(&[
        "sandbox",
        "bubblewrap",
        "bwrap",
        "windows",
        "account",
        "home",
        "files",
        "privacy",
        "untrusted",
        "isolate",
    ]),
    lnch(
        "panel.store-sandbox",
        "settings.field.store_sandbox.label",
        G_SBX,
        Panel(PanelKind::StoreSandbox),
    )
    .tooltip("settings.field.store_sandbox.tip")
    .keywords(&[
        "sandbox",
        "store",
        "gog",
        "epic",
        "amazon",
        "zoom",
        "itch",
        "sideload",
        "default",
        "per-store",
    ]),
    lnch(
        "verboseLogs",
        "settings.field.verbose_logs.label",
        "settings.group.logging",
        Toggle,
    )
    .tooltip("settings.field.verbose_logs.tip")
    .keywords(&["log", "verbose", "debug"]),
    // ---- Cloud saves ----
    cloud(
        "autoSyncSaves",
        "settings.field.auto_sync_saves.label",
        "settings.group.save_sync",
        Toggle,
    )
    .tooltip("settings.field.auto_sync_saves.tip")
    .keywords(&["cloud", "save", "sync"]),
    cloud_only(
        "savesPath",
        "settings.field.saves_path.label",
        G_LOC,
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.saves_path.tip")
    .tag(Verbatim("Epic"))
    .placeholder(Key("settings.field.saves_path.placeholder"))
    .keywords(&["save", "cloud", "path"]),
    cloud_only(
        "gogSaves",
        "settings.field.gog_saves.label",
        G_LOC,
        Custom(CustomKind::GogSaves),
    )
    .tooltip("settings.field.gog_saves.tip")
    .tag(Verbatim("GOG"))
    .keywords(&["save", "cloud", "path", "gog"]),
    cloud_only(
        "panel.sync-saves",
        "settings.field.panel_sync_saves.label",
        "settings.group.sync_now",
        Panel(PanelKind::SaveSync),
    )
    .tooltip("settings.field.panel_sync_saves.tip")
    .keywords(&["cloud", "save", "sync", "upload", "download", "force"]),
    cloud(
        "iroriLudusaviAutoBackup",
        "settings.field.ludusavi_auto_backup.label",
        G_LUDU,
        Toggle,
    )
    .tag(Verbatim("Ludusavi"))
    .tooltip("settings.field.ludusavi_auto_backup.tip")
    .keywords(&["ludusavi", "backup", "save", "session", "exit"]),
    cloud(
        "iroriLudusaviInterval",
        "settings.field.ludusavi_interval.label",
        G_LUDU,
        Choice(LUDUSAVI_INTERVAL),
    )
    .tag(Verbatim("Ludusavi"))
    .tooltip("settings.field.ludusavi_interval.tip")
    .keywords(&[
        "ludusavi", "backup", "save", "periodic", "interval", "minutes",
    ]),
    cloud_only(
        "panel.save-backups",
        "settings.field.panel_save_backups.label",
        G_LUDU,
        Panel(PanelKind::SaveBackups),
    )
    .tooltip("settings.field.panel_save_backups.tip")
    .keywords(&["ludusavi", "backup", "restore", "save", "prefix"]),
    // ---- Artwork ----
    game_only(
        "panel.artwork",
        "settings.field.panel_artwork.label",
        Artwork,
        "settings.group.custom_art",
        Panel(PanelKind::Artwork),
    )
    .tooltip("settings.field.panel_artwork.tip")
    .keywords(&[
        "art",
        "artwork",
        "cover",
        "background",
        "hero",
        "logo",
        "image",
        "steamgriddb",
        "screenshot",
        "metadata",
        "refresh",
    ]),
];

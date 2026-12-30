//! Launch panel placement and ordering for all runners.
use crate::FieldSpec;

pub const SESSION: &str = "launch-session";
pub const INTEGRATIONS: &str = "launch-integrations";
pub const SANDBOX: &str = "launch-sandbox";
pub const COMMAND: &str = "launch-command";
pub const ENVIRONMENT: &str = "launch-environment";
pub const PROGRAMS: &str = "launch-programs";

pub fn area(spec: &FieldSpec) -> &'static str {
    match spec.path {
        "panel.launchPresets" | "panel.howItStarts" => spec.path,
        "iroriSessionTrackMode"
        | "iroriSessionTrackProcess"
        | "iroriSessionTrackFolder"
        | "iroriControllerProfile"
        | "iroriScControllerProfile"
        | "iroriVirtualXboxPad" => SESSION,
        "wrapperOptions" | "enviromentOptions" | "steamRuntime" | "iroriRosetta" => ENVIRONMENT,
        "panel.launchPrograms" | "panel.actions" => PROGRAMS,
        "iroriDiscordPresence"
        | "iroriInSunshine"
        | "iroriSteamOverlay"
        | "iroriSteamAppId"
        | "offlineMode"
        | "ignoreGameUpdates"
        | "verboseLogs" => INTEGRATIONS,
        _ if spec.group == "settings.group.sandbox" => SANDBOX,
        _ if spec.group == "settings.group.scripts" => PROGRAMS,
        _ => COMMAND,
    }
}

pub fn order(path: &str) -> u8 {
    match path {
        "panel.steamLaunchOptions" | "panel.launchPrograms" | "wrapperOptions" => 0,
        "launcherArgs" | "enviromentOptions" => 1,
        "language" => 2,
        "panel.actions" => 4,
        _ => 3,
    }
}

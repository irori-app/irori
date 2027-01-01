//! Platform selection and installer eligibility shared by the installation views.
use irori_core::{GameInfo, InstallInfo, InstallPlatform, Runner};

/// Whether the store's answer leaves nothing to download (a GOG goodie
/// pack, say). A game another launcher installs (EA app, Ubisoft Connect)
/// has no sizes either, yet Irori installs it by starting that launcher, so
/// it never counts (#167).
pub fn nothing_to_install(info: &InstallInfo, game: &GameInfo) -> bool {
    if game.runner() == Runner::Emulation && game.app_name.starts_with("romm:") {
        return false;
    }
    let launcher = info
        .third_party_managed_app
        .as_ref()
        .or(game.third_party_managed_app.as_ref());
    launcher.is_none()
        && info.download_size == 0
        && info.disk_size == 0
        && info.language_sizes.is_empty()
}

/// Platforms the user can install on `host`, native platform first (so macOS
/// users can pick native macOS or Windows builds when a game ships both).
pub fn installable_platforms_for(
    game: &GameInfo,
    host: irori_core::HostPlatform,
) -> Vec<InstallPlatform> {
    let native = host.native();
    if game.runner() == Runner::Emulation {
        return vec![native];
    }
    let mut out = Vec::new();
    if native != InstallPlatform::Windows
        && (game.platforms.contains(&native)
            || (native == InstallPlatform::Linux && game.is_linux_native)
            || (native == InstallPlatform::Mac && game.is_mac_native))
    {
        out.push(native);
    }
    if game.platforms.is_empty() || game.platforms.contains(&InstallPlatform::Windows) {
        out.push(InstallPlatform::Windows);
    }
    if game.platforms.contains(&InstallPlatform::Browser) {
        out.push(InstallPlatform::Browser);
    }
    if out.is_empty() {
        out.push(InstallPlatform::Windows);
    }
    out
}

/// Whether the install sheet shows a compatibility-tool selector for this
/// runner/platform combination. Steam only uses Irori's Wine/Proton choice
/// when launching through Aurelia (`iroriSteamAureliaLaunch`); native Steam
/// launches read Steam's own `CompatToolMapping` in Game Settings.
pub fn sheet_uses_wine(
    runner: &Runner,
    platform: InstallPlatform,
    steam_aurelia_launch: bool,
) -> bool {
    if !platform.needs_wine() {
        return false;
    }
    match runner {
        Runner::Emulation => false,
        Runner::Steam => steam_aurelia_launch,
        _ => true,
    }
}

/// Whether the install sheet should display and persist an Irori Wine prefix
/// folder. Steam and Aurelia always manage `steamapps/compatdata/<appid>`.
pub fn sheet_shows_wine_prefix(runner: &Runner) -> bool {
    *runner != Runner::Steam
}

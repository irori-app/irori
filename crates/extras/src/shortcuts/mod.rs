//! Launcher shortcuts for games: freedesktop entries on the desktop and in
//! the application menu, Steam non-Steam-game shortcuts, and the icons they
//! use. Every shortcut starts the game with `irori --launch <runner>/<app>`
//! (Steam's with `--wait`, so Steam follows the whole session); the
//! `irori://launch/<runner>/<app>` URL scheme is registered alongside.
//!
//! A third-party launcher (Battle.net, the EA app…) gets desktop and menu
//! shortcuts too ([`launcher_client`]): they open it through Irori with
//! `irori --open-launcher <id>`, with the icon of the launcher's program.
//!
//! [`ShortcutTargets`], [`add`] and [`remove`] are the contract used by
//! `irori-services`.

#[cfg(target_os = "linux")]
pub mod desktop;
#[cfg(any(target_os = "macos", windows))]
#[path = "desktop_native.rs"]
pub mod desktop;
pub mod icon;
pub mod pe_icon;
pub mod steam;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, bail};
use irori_core::{GameId, GameInfo, InstalledInfo, Runner};
use irori_settings_schema::AppSettings;

/// Which shortcut targets to create.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShortcutTargets {
    pub desktop: bool,
    pub app_menu: bool,
    pub steam: bool,
}

impl ShortcutTargets {
    pub fn from_settings(app: &AppSettings) -> Self {
        Self {
            desktop: app.add_desktop_shortcuts,
            app_menu: app.add_start_menu_shortcuts,
            steam: app.add_steam_shortcuts,
        }
    }
}

/// How shortcuts start Irori: the program plus fixed leading arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherCommand {
    pub program: String,
    /// Arguments before Irori's own (`run <app-id>` under Flatpak).
    pub prefix_args: Vec<String>,
    /// Working directory for Steam's `StartDir`.
    pub working_dir: PathBuf,
}

impl From<irori_core_io::host::ExternalCommand> for LauncherCommand {
    fn from(cmd: irori_core_io::host::ExternalCommand) -> Self {
        Self {
            program: cmd.program,
            prefix_args: cmd.args,
            working_dir: cmd
                .working_dir
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| PathBuf::from("/")),
        }
    }
}

impl LauncherCommand {
    /// Detect how this process should be launched externally: Flatpak
    /// (`flatpak run $FLATPAK_ID`), AppImage (`$APPIMAGE`), `IRORI_LAUNCHER`,
    /// `irori` on NixOS or when matching `PATH`, else the current executable.
    pub fn detect() -> Self {
        irori_core_io::host::ExternalCommand::detect_or_default().into()
    }

    /// Full argument list (program first) that launches `id`, or opens the
    /// launcher of a [`launcher_client`] shortcut.
    pub fn launch_args(&self, id: &GameId) -> Vec<String> {
        let mut v = Vec::with_capacity(self.prefix_args.len() + 3);
        v.push(self.program.clone());
        v.extend(self.prefix_args.iter().cloned());
        match client_of(id) {
            Some(launcher) => {
                v.push("--open-launcher".into());
                v.push(launcher.to_string());
            }
            None => {
                v.push("--launch".into());
                v.push(launch_target(id));
            }
        }
        v
    }
}

/// App name prefix of a third-party launcher's own shortcut
/// (`client:battlenet`, under [`Runner::Launchers`]). No game is called
/// that: the launchers' games are `<launcher>:<id>`.
pub const CLIENT_PREFIX: &str = "client:";

/// What a shortcut that opens a third-party launcher is made from: the
/// launcher's id (`battlenet`), its name and its program, whose icon the
/// shortcut takes.
pub fn launcher_client(id: &str, name: &str, program: Option<&Path>) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Launchers),
        app_name: format!("{CLIENT_PREFIX}{id}"),
        title: name.to_string(),
        is_installed: true,
        install: program.map(|p| InstalledInfo {
            install_path: p
                .parent()
                .map(|d| d.display().to_string())
                .unwrap_or_default(),
            executable: p.display().to_string(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The launcher a [`launcher_client`] shortcut opens.
pub fn client_of(id: &GameId) -> Option<&str> {
    if id.runner != Runner::Launchers {
        return None;
    }
    id.app_name.strip_prefix(CLIENT_PREFIX)
}

/// `<runner>/<app_name>`, the argument of `--launch`.
pub fn launch_target(id: &GameId) -> String {
    format!("{}/{}", id.runner.id(), id.app_name)
}

/// What [`add_with_report`] did.
#[derive(Debug, Clone, Default)]
pub struct ShortcutReport {
    pub desktop: Option<PathBuf>,
    pub app_menu: Option<PathBuf>,
    pub icon: Option<PathBuf>,
    /// Present when a Steam shortcut was requested.
    pub steam: Option<steam::SteamReport>,
    /// Steam was running and the change couldn't be queued either.
    pub steam_running: bool,
    /// Steam was running, so the Steam shortcut waits for it to close
    /// ([`steam::queue`]).
    pub steam_queued: bool,
    /// Non-fatal problems, already logged.
    pub errors: Vec<String>,
}

/// Create launcher shortcuts that start the game through Irori. A Steam
/// shortcut asked for while Steam runs waits for it to close
/// ([`ShortcutReport::steam_queued`]).
///
/// Fails when any requested target could not be created; the targets that
/// worked are kept.
pub async fn add(
    game: &GameInfo,
    app: &AppSettings,
    targets: ShortcutTargets,
) -> Result<ShortcutReport> {
    let report = add_with_report(game, app, targets).await?;
    if report.steam_running {
        bail!(
            "Steam is running. Close Steam and try again to add {} to Steam.",
            game.title
        );
    }
    if !report.errors.is_empty() {
        bail!("{}", report.errors.join("; "));
    }
    Ok(report)
}

/// Queue a Steam shortcut change that Steam's running kept from being made.
/// Returns whether it was queued.
async fn queue_change(f: impl FnOnce(&mut steam::queue::Queue)) -> bool {
    match steam::queue::change(f).await {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("queueing a Steam shortcut change: {e:#}");
            false
        }
    }
}

/// Like [`add`], returning what was created. DLCs are skipped.
pub async fn add_with_report(
    game: &GameInfo,
    app: &AppSettings,
    targets: ShortcutTargets,
) -> Result<ShortcutReport> {
    let mut report = ShortcutReport::default();
    if is_dlc(game) {
        return Ok(report);
    }
    let launcher = LauncherCommand::detect();
    // A portable Irori leaves the system as it found it: only the shortcut the
    // user put on the desktop points at it.
    let portable = irori_core::paths::is_portable();
    let targets = ShortcutTargets {
        app_menu: targets.app_menu && !portable,
        ..targets
    };

    if targets.desktop || targets.app_menu {
        if !portable && let Err(e) = desktop::register_url_scheme(&launcher).await {
            report
                .errors
                .push(format!("registering irori:// links: {e:#}"));
        }
        match icon::ensure_icon(game, app.shortcut_icon_from_exe).await {
            Ok(p) => report.icon = p,
            Err(e) => report
                .errors
                .push(format!("icon for {}: {e:#}", game.title)),
        }
        match desktop::create(
            game,
            &launcher,
            report.icon.as_deref(),
            targets.desktop,
            targets.app_menu,
        )
        .await
        {
            Ok(created) => {
                report.desktop = created.desktop;
                report.app_menu = created.menu;
            }
            Err(e) => report
                .errors
                .push(format!("shortcuts for {}: {e:#}", game.title)),
        }
    }

    if targets.steam {
        let steam_id = crate::wiki::steam_app_id(game).await;
        match steam::add(game, app, steam_id.as_deref()).await {
            Ok(r) => {
                if r.steam_running && !r.already_present {
                    let id = game.id();
                    report.steam_queued = queue_change(|q| q.add([&id])).await;
                    report.steam_running = !report.steam_queued;
                }
                report.errors.extend(r.errors.iter().cloned());
                report.steam = Some(r);
            }
            Err(e) => report.errors.push(format!("{e:#}")),
        }
    }

    for e in &report.errors {
        tracing::warn!("{e}");
    }
    Ok(report)
}

/// The Steam app IDs (from wiki data) of `games`, which pick official
/// Steam artwork; DLCs are left out.
async fn with_steam_ids(games: &[Arc<GameInfo>]) -> Vec<(&GameInfo, Option<String>)> {
    let mut out = Vec::with_capacity(games.len());
    for game in games.iter().map(|g| &**g).filter(|g| !is_dlc(g)) {
        out.push((game, crate::wiki::steam_app_id(game).await));
    }
    out
}

fn steam_games<'a>(list: &'a [(&'a GameInfo, Option<String>)]) -> Vec<steam::SteamGame<'a>> {
    list.iter()
        .map(|(game, id)| steam::SteamGame {
            game,
            steam_app_id: id.as_deref(),
        })
        .collect()
}

/// Add games to Steam in one pass, installed or not; DLCs are skipped.
/// Says how many shortcuts were added, or, while Steam runs, how many wait
/// for it to close ([`steam::SyncReport::queued`]). Fails when no Steam user
/// could be changed.
pub async fn add_to_steam(games: &[Arc<GameInfo>], app: &AppSettings) -> Result<steam::SyncReport> {
    let ids = with_steam_ids(games).await;
    let list = steam_games(&ids);
    let report = steam::add_many(&list, app).await?;
    if report.steam_running {
        let ids: Vec<GameId> = list.iter().map(|g| g.game.id()).collect();
        if queue_change(|q| q.add(&ids)).await {
            return Ok(steam::SyncReport {
                queued: ids.len(),
                ..Default::default()
            });
        }
        bail!("Steam is running. Close Steam and try again to add games to Steam.");
    }
    if report.users_changed == 0 && !report.already_present {
        bail!("Adding games to Steam failed: {}", report.errors.join("; "));
    }
    for e in &report.errors {
        tracing::warn!("{e}");
    }
    Ok(steam::SyncReport {
        added: report.added,
        users_changed: report.users_changed,
        errors: report.errors,
        ..Default::default()
    })
}

/// Bring Irori's Steam shortcuts in step with `games` (DLCs skipped): add
/// the missing ones, update Irori's own fields of the others and fill in
/// their missing art. Irori's shortcuts of games `gone` picks are removed.
/// Fails when Steam is running.
pub async fn sync_steam(
    games: &[Arc<GameInfo>],
    gone: Option<&steam::Gone<'_>>,
    app: &AppSettings,
) -> Result<steam::SyncReport> {
    let ids = with_steam_ids(games).await;
    let list = steam_games(&ids);
    let report = steam::sync(&list, gone, app).await?;
    if report.steam_running {
        bail!("Steam is running. Close Steam and try again to change its shortcuts.");
    }
    Ok(report)
}

/// Remove Irori's Steam shortcuts of `ids`, or every one of Irori's with
/// `None`, with their art. Other programs' shortcuts stay. While Steam runs
/// the removal waits for it to close ([`steam::SyncReport::queued`]).
pub async fn remove_from_steam(
    ids: Option<&HashSet<GameId>>,
    app: &AppSettings,
) -> Result<steam::SyncReport> {
    let report = steam::remove_games(ids, app).await?;
    if report.steam_running {
        if queue_change(|q| q.remove(ids)).await {
            return Ok(steam::SyncReport {
                queued: ids.map_or(1, HashSet::len),
                ..Default::default()
            });
        }
        bail!("Steam is running. Close Steam and try again to remove games from Steam.");
    }
    Ok(report)
}

/// Remove every shortcut Irori created for the game. Its Steam shortcut's
/// removal waits for Steam to close when Steam runs.
pub async fn remove(game: &GameInfo, app: &AppSettings) -> Result<()> {
    let report = remove_with_report(game, app).await?;
    if report.steam_running {
        bail!(
            "Steam is running. Close Steam and try again to remove {} from Steam.",
            game.title
        );
    }
    if !report.errors.is_empty() {
        bail!("{}", report.errors.join("; "));
    }
    Ok(())
}

/// What [`remove_with_report`] did.
#[derive(Debug, Clone, Default)]
pub struct RemoveReport {
    pub removed_files: Vec<PathBuf>,
    pub steam: steam::SteamReport,
    /// The game has a Steam shortcut that could not be removed because Steam
    /// is running, nor its removal queued.
    pub steam_running: bool,
    /// The removal of the game's Steam shortcut waits for Steam to close.
    pub steam_queued: bool,
    pub errors: Vec<String>,
}

/// Like [`remove`], returning what was removed. DLCs are skipped.
pub async fn remove_with_report(game: &GameInfo, app: &AppSettings) -> Result<RemoveReport> {
    let mut report = RemoveReport::default();
    if is_dlc(game) {
        return Ok(report);
    }
    match desktop::remove(game).await {
        Ok(files) => report.removed_files = files,
        Err(e) => report.errors.push(format!("{e:#}")),
    }
    match steam::remove(game, app).await {
        Ok(r) => {
            if r.steam_running {
                let ids = HashSet::from([game.id()]);
                report.steam_queued = queue_change(|q| q.remove(Some(&ids))).await;
                report.steam_running = !report.steam_queued;
            }
            report.errors.extend(r.errors.iter().cloned());
            report.steam = r;
        }
        Err(e) => report.errors.push(format!("{e:#}")),
    }
    icon::remove_icon(game).await;
    Ok(report)
}

/// Whether a desktop or application-menu shortcut exists for the game.
pub async fn exists(game: &GameInfo) -> bool {
    desktop::exists(game).await
}

/// Refresh any existing desktop or application-menu shortcuts for `game` so
/// icon or title changes take effect immediately. Does nothing when the game
/// has no existing shortcuts.
pub async fn refresh_existing(game: &GameInfo, app: &AppSettings) -> Result<usize> {
    if is_dlc(game) || !desktop::exists(game).await {
        return Ok(0);
    }
    let launcher = LauncherCommand::detect();
    let icon = icon::ensure_icon(game, app.shortcut_icon_from_exe).await?;
    desktop::refresh_existing(game, &launcher, icon.as_deref()).await
}

fn is_dlc(game: &GameInfo) -> bool {
    game.is_dlc || game.install.as_ref().is_some_and(|i| i.is_dlc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::Runner;

    #[test]
    fn launcher_shortcuts_open_the_launcher() {
        let l = LauncherCommand {
            program: "/usr/bin/irori".into(),
            prefix_args: vec![],
            working_dir: "/".into(),
        };
        let client = launcher_client(
            "battlenet",
            "Battle.net",
            Some(Path::new("/p/drive_c/Battle.net/Battle.net Launcher.exe")),
        );
        assert_eq!(client_of(&client.id()), Some("battlenet"));
        assert_eq!(
            l.launch_args(&client.id()),
            ["/usr/bin/irori", "--open-launcher", "battlenet"]
        );
        assert_eq!(
            icon::windows_program(&client).as_deref(),
            Some(Path::new("/p/drive_c/Battle.net/Battle.net Launcher.exe"))
        );
        // A launcher's game is a game.
        assert_eq!(
            client_of(&GameId::new(Runner::Launchers, "battlenet:wow")),
            None
        );
        assert_eq!(client_of(&GameId::new(Runner::Gog, "client:x")), None);
    }

    #[test]
    fn launch_args() {
        let l = LauncherCommand {
            program: "flatpak".into(),
            prefix_args: vec!["run".into(), "x.Irori".into()],
            working_dir: "/".into(),
        };
        assert_eq!(
            l.launch_args(&GameId::new(Runner::Zoom, "42")),
            ["flatpak", "run", "x.Irori", "--launch", "zoom/42"]
        );
    }

    #[test]
    fn nixos_launcher_command_never_uses_nix_store_path() {
        let resolved = irori_core_io::host::resolve_external_command(
            None,
            None,
            None,
            Some(Path::new(
                "/nix/store/abcdef-irori-unwrapped-1.5.0/bin/.irori-wrapped",
            )),
            None,
            Some(Path::new("/home/u")),
            true,
        )
        .unwrap();
        let launcher = LauncherCommand::from(resolved);
        assert_eq!(launcher.program, "irori");
        assert!(launcher.prefix_args.is_empty());
        assert_eq!(launcher.working_dir, PathBuf::from("/home/u"));
        assert_eq!(
            launcher.launch_args(&GameId::new(Runner::Gog, "42")),
            ["irori", "--launch", "gog/42"]
        );
    }
}

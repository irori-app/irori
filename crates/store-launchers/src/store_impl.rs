//! `Store` trait implementation and Xbox process watcher for `LaunchersStore`.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::process::{self, CommandSpec};
use irori_core::{
    Achievement, ClientAction, Event, ExtraInfo, GameInfo, GameWatch, InstallPlatform,
    InstallRequest, LaunchRequest, LoginFlow, OpContext, Outcome, RemoveArgs, Runner, Store,
    StoreAccount, UpdateRequest, UserInfo,
};
use irori_launchers_data::{LaunchSpec, Launcher};

use irori_core::{InstallInfo, InstallInfoQuery, LaunchPlan, Paths, json_store};
use irori_launchers_data::ubisoft;

use crate::Setup;
use crate::setup::{launcher_program, windows_root};
use crate::{
    LaunchersStore, MANAGED_BY_LAUNCHER, StateFile, is_battlenet_game, is_xbox_game, xbox_account,
};

/// The command that hands `target` (a link, or a `shell:` address) to the
/// Windows shell, as the Start menu and Run box do. `ShellExec_RunDLL`
/// returns at once and with success, so the session follows the game, not
/// this command.
pub(crate) fn shell_open(target: &str) -> CommandSpec {
    CommandSpec::new("rundll32.exe")
        .arg("shell32.dll,ShellExec_RunDLL")
        .arg(target)
}

/// Follows an Xbox game by the processes running from its package folder
/// (with an optional executable-basename fallback for virtualized AppX paths):
/// the shell starts it and hands it to Windows.
struct XboxWatch {
    folder: String,
    exe_name: Option<String>,
    sys: parking_lot::Mutex<Option<sysinfo::System>>,
}

impl XboxWatch {
    fn new(folder: String, executable: Option<&str>) -> Self {
        let exe_name = executable
            .and_then(|raw| raw.rsplit(['\\', '/']).next())
            .map(|name| name.trim().to_ascii_lowercase())
            .filter(|name| !name.is_empty() && name != "gamelaunchhelper.exe");
        Self {
            folder,
            exe_name,
            sys: parking_lot::Mutex::new(None),
        }
    }

    fn with_processes<R>(&self, f: impl FnOnce(&sysinfo::System) -> R) -> Option<R> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let mut guard = self.sys.lock();
        let sys = match guard.as_mut() {
            Some(sys) => sys,
            None => match System::new() {
                Ok(sys) => guard.insert(sys),
                Err(e) => {
                    tracing::warn!("listing launcher processes: {e}");
                    return None;
                }
            },
        };
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cmd(UpdateKind::OnlyIfNotSet)
                .with_exe(UpdateKind::OnlyIfNotSet),
        );
        Some(f(sys))
    }

    fn runs_here(&self, p: &sysinfo::Process) -> bool {
        let cmd: Vec<String> = p
            .cmd()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let exe = process::resolve_process_exe(p.pid().as_u32(), p.exe());
        if irori_core::exe_detect::auxiliary_process(exe.as_deref(), &cmd) {
            return false;
        }
        if process::runs_from(&self.folder, exe.as_deref(), &cmd) {
            return true;
        }
        let Some(want) = &self.exe_name else {
            return false;
        };
        p.name()
            .to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(want))
            || exe
                .as_deref()
                .and_then(|path| path.file_name())
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(want))
    }
}

impl GameWatch for XboxWatch {
    fn running(&self) -> bool {
        self.with_processes(|sys| sys.processes().values().any(|p| self.runs_here(p)))
            .unwrap_or(false)
    }

    fn live_pids(&self) -> Vec<u32> {
        self.with_processes(|sys| {
            sys.processes()
                .values()
                .filter(|p| self.runs_here(p))
                .map(|p| p.pid().as_u32())
                .collect()
        })
        .unwrap_or_default()
    }

    fn stop(&self, force: bool) {
        self.with_processes(|sys| {
            for p in sys.processes().values() {
                if self.runs_here(p) {
                    if force {
                        p.kill();
                    } else if p.kill_with(sysinfo::Signal::Term).is_none() {
                        // Not supported on Windows; the forced stop that follows
                        // ends the game there.
                        tracing::debug!(
                            "SIGTERM unsupported for Xbox watched process {}",
                            p.pid().as_u32()
                        );
                    }
                }
            }
        });
    }
}

#[async_trait]
impl Store for LaunchersStore {
    fn runner(&self) -> Runner {
        Runner::Launchers
    }

    async fn init(&self) -> Result<()> {
        *self.runtime.lock() = tokio::runtime::Handle::try_current().ok();
        let path = self.state_file.clone();
        let file: StateFile =
            irori_core::task::spawn_blocking(move || json_store::read_or_default(&path))
                .await
                .context("loading the launchers stopped")?;
        self.state.write().setups = file.setups;
        self.xbox_account.load().await;
        self.state.write().account = self.xbox_account.titles();
        self.rescan().await;
        Ok(())
    }

    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo {
            account_id: "local".into(),
            display_name: "Local".into(),
        })
    }

    /// The Xbox account's sign-in (Microsoft's page); none without a
    /// Microsoft app to sign in with.
    fn login_flow(&self) -> LoginFlow {
        self.xbox_account.login_flow()
    }

    /// Sign in to Xbox with what the sign-in page gave, then read the
    /// account's titles.
    async fn login(&self, input: &str) -> Result<UserInfo> {
        let user = self.xbox_account.login(input).await?;
        self.expiry_told
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.bus.emit(Event::AccountChanged(Runner::Launchers));
        if let Err(e) = self.refresh_xbox(true).await {
            tracing::warn!("Xbox titles: {e:#}");
        }
        self.show_account_titles();
        Ok(user)
    }

    /// Sign out of Xbox; the account's games leave the library.
    async fn logout(&self) -> Result<()> {
        self.xbox_account.logout().await?;
        self.bus.emit(Event::AccountChanged(Runner::Launchers));
        self.show_account_titles();
        Ok(())
    }

    /// The Xbox account, when signed in.
    fn accounts(&self) -> Vec<StoreAccount> {
        let expired = self.xbox_account.expired();
        self.xbox_account
            .user()
            .map(|u| StoreAccount {
                slot: xbox_account::SLOT.into(),
                account_id: u.account_id,
                display_name: u.display_name,
                signed_in: true,
                games: self.xbox_account.titles().len(),
                expired,
                ..Default::default()
            })
            .into_iter()
            .collect()
    }

    /// Read the launchers' data again, then the Xbox account's titles. The
    /// local games show even when the Xbox network can't be reached; a
    /// refused Xbox sign-in is announced by the store itself.
    async fn refresh(&self, full: bool) -> Result<()> {
        self.rescan().await;
        if irori_core::net::working_offline() {
            return Ok(());
        }
        if let Err(e) = self.refresh_xbox(full).await {
            tracing::warn!("Xbox titles: {e:#}");
        }
        Ok(())
    }

    async fn achievements(&self, app_name: &str, language: &str) -> Result<Vec<Achievement>> {
        if !is_xbox_game(app_name) {
            return Ok(Vec::new());
        }
        self.xbox_account.achievements(app_name, language).await
    }

    async fn forget_achievements(&self, app_name: &str) {
        self.xbox_account.forget_achievements(app_name).await
    }

    /// Minutes played on the Xbox account, by app name.
    async fn remote_playtime(&self) -> Result<HashMap<String, u64>> {
        Ok(self.xbox_account.playtime())
    }

    /// When the Xbox account last played each game.
    async fn remote_last_played(&self) -> Result<HashMap<String, String>> {
        Ok(self.xbox_account.last_played())
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        if !self.enabled() {
            return Vec::new();
        }
        let hide_battlenet = (self.settings)().battlenet;
        let games: Vec<Arc<GameInfo>> = self
            .state
            .read()
            .games
            .iter()
            .filter(|g| !(hide_battlenet && is_battlenet_game(&g.app_name)))
            .cloned()
            .collect();
        debug_assert!(
            {
                let mut names: Vec<&str> = games.iter().map(|g| g.app_name.as_str()).collect();
                names.sort_unstable();
                names.windows(2).all(|w| w[0] != w[1])
            },
            "every game is listed once"
        );
        games
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games().into_iter().find(|g| g.app_name == app_name)
    }

    async fn extra_info(&self, _app_name: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }

    async fn install_info(
        &self,
        _app_name: &str,
        _platform: InstallPlatform,
        _query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!(MANAGED_BY_LAUNCHER)
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        Ok(Outcome::Error(MANAGED_BY_LAUNCHER.into()))
    }

    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        Ok(Outcome::Error(MANAGED_BY_LAUNCHER.into()))
    }

    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        Ok(Outcome::Error(MANAGED_BY_LAUNCHER.into()))
    }

    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!(MANAGED_BY_LAUNCHER)
    }

    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!(MANAGED_BY_LAUNCHER)
    }

    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!(MANAGED_BY_LAUNCHER)
    }

    async fn is_available(&self, app_name: &str) -> bool {
        self.game(app_name).is_some_and(|g| g.is_installed)
    }

    /// Xbox games: show the game's page in the Microsoft Store, where the
    /// Xbox app's install, update and remove commands are too.
    ///
    /// Ubisoft Connect games: open Ubisoft Connect's install (`uplay://install`)
    /// or uninstall (`uplay://uninstall`) prompt for that title.
    ///
    /// A game the Xbox account played that isn't installed: its Microsoft
    /// Store page installs it, so Install shows that too (Windows only).
    async fn client_action(&self, app_name: &str, action: ClientAction) -> Result<()> {
        if let Some(id_str) = app_name.strip_prefix("ubisoft:") {
            let install_id: u32 = id_str
                .parse()
                .with_context(|| format!("Unknown Ubisoft game id: {id_str}"))?;
            let owned = self
                .state
                .read()
                .owned
                .iter()
                .find(|o| o.app_name() == app_name)
                .cloned();
            let spec = match action {
                ClientAction::Install => owned
                    .and_then(|o| o.install)
                    .unwrap_or_else(|| ubisoft::install_spec(install_id)),
                ClientAction::Uninstall => owned
                    .and_then(|o| o.uninstall)
                    .unwrap_or_else(|| ubisoft::uninstall_spec(install_id)),
                _ => bail!("Ubisoft Connect handles installs and removals only"),
            };
            let child = if cfg!(windows) {
                let uri = spec
                    .launcher_args()
                    .into_iter()
                    .next()
                    .context("Missing Ubisoft Connect URI")?;
                process::spawn(&shell_open(&uri), None)?
            } else {
                let setup = self.state.read().setups.get(&Launcher::Ubisoft).cloned();
                let program = launcher_program(Launcher::Ubisoft, setup.as_ref())
                    .filter(|p| p.exists())
                    .context(
                        "Ubisoft Connect isn't installed; set it up again on the Stores page",
                    )?;
                if let Some(ref s) = setup {
                    self.ensure_launcher_umu(s).await;
                    self.apply_launcher_wine_dpi(Launcher::Ubisoft, s, &OpContext::detached())
                        .await?;
                }
                let cmd = self.command(
                    Launcher::Ubisoft,
                    setup.as_ref(),
                    &program,
                    spec.launcher_args(),
                )?;
                process::spawn(&cmd, None)?
            };
            self.watch_launchers();
            self.watch_process_exit(child);
            return Ok(());
        }
        if let Some(game) = self.xbox_game(app_name) {
            anyhow::ensure!(
                action == ClientAction::Show,
                "Install, update and remove Xbox games in the Xbox app"
            );
            process::spawn(&shell_open(&game.store_link()), None)?;
            return Ok(());
        }
        let link = self
            .xbox_account
            .store_link(app_name)
            .filter(|_| is_xbox_game(app_name))
            .context("This game's launcher has no page to show")?;
        anyhow::ensure!(
            matches!(action, ClientAction::Show | ClientAction::Install),
            "Install, update and remove Xbox games in the Xbox app"
        );
        anyhow::ensure!(
            cfg!(windows),
            "Xbox app games install and play only on Windows; the game's store page is in its menu"
        );
        process::spawn(&shell_open(&link), None)?;
        Ok(())
    }

    /// Start the game through its launcher. The session follows the game's
    /// own processes (see the services layer), not the launcher's.
    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        ctx: OpContext,
    ) -> Result<LaunchPlan> {
        if let Some(game) = self.xbox_game(app_name) {
            // Packaged games take no arguments from the shell.
            return Ok(LaunchPlan {
                command: shell_open(&game.launch_uri()),
                track_wineserver: false,
                watch: Some(Arc::new(XboxWatch::new(
                    game.install_dir.display().to_string(),
                    game.executable.as_deref(),
                ))),
            });
        }
        let game = self
            .state
            .read()
            .found
            .iter()
            .find(|g| g.app_name() == app_name)
            .cloned()
            .with_context(|| {
                if is_xbox_game(app_name) {
                    "Install this game in the Xbox app first"
                } else {
                    "This game is no longer listed by its launcher"
                }
            })?;
        let setup = self.state.read().setups.get(&game.launcher).cloned();
        let program = launcher_program(game.launcher, setup.as_ref())
            .filter(|p| p.exists())
            .with_context(|| {
                format!(
                    "{} isn't installed; set it up again on the Stores page",
                    game.launcher.display_name()
                )
            })?;
        if let Some(ref s) = setup {
            self.ensure_launcher_umu(s).await;
            self.apply_launcher_wine_dpi(game.launcher, s, &ctx).await?;
        }
        let (target_program, mut args) = match &game.launch {
            LaunchSpec::GameExe { executable, args } => (
                resolve_game_exe(setup.as_ref(), &game.install_dir, executable)?,
                args.clone(),
            ),
            other => (program, other.launcher_args()),
        };
        args.extend(request.extra_args.iter().cloned());
        let mut command = self.command(game.launcher, setup.as_ref(), &target_program, args)?;
        self.apply_hud_with_paths(
            &mut command,
            Paths::get(),
            Some((app_name, &request.settings)),
        )
        .await?;
        Ok(LaunchPlan {
            command,
            track_wineserver: false,
            watch: None,
        })
    }
}

/// Resolves a relative game executable inside `install_dir` (within the
/// launcher's Wine prefix on Unix, or directly on Windows), blocking `..`
/// traversal and absolute-path escapes.
pub(crate) fn resolve_game_exe(
    setup: Option<&Setup>,
    install_dir: &Path,
    executable: &str,
) -> Result<PathBuf> {
    let prefix = (!cfg!(windows)).then(|| setup.map(windows_root)).flatten();
    let drive = match &prefix {
        Some(root) => irori_launchers_data::drive_c(root),
        None => PathBuf::from(r"C:\"),
    };
    let dir_str = install_dir.to_string_lossy();
    let base = irori_launchers_data::resolve_windows_path(prefix.as_deref(), &drive, &dir_str)
        .with_context(|| format!("Could not resolve game folder {dir_str}"))?;
    let trimmed = executable.trim();
    anyhow::ensure!(
        !trimmed.is_empty() && !trimmed.starts_with(['/', '\\']),
        "Invalid game executable path"
    );
    let mut path = base;
    for part in trimmed.split(['/', '\\']).filter(|p| !p.is_empty()) {
        anyhow::ensure!(part != "..", "Game executable path cannot traverse parents");
        if part == "." {
            continue;
        }
        anyhow::ensure!(
            matches!(
                Path::new(part).components().next(),
                Some(Component::Normal(_))
            ),
            "Invalid game executable path component"
        );
        let exact = path.join(part);
        if exact.exists() {
            path = exact;
        } else {
            let matched = std::fs::read_dir(&path).ok().and_then(|entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name())
                    .find(|n| n.to_string_lossy().eq_ignore_ascii_case(part))
            });
            path = match matched {
                Some(name) => path.join(name),
                None => exact,
            };
        }
    }
    anyhow::ensure!(
        path.is_file(),
        "Game executable not found at {}",
        path.display()
    );
    Ok(path)
}

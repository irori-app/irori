//! Game operations that span stores and runtime: launching and tracking
//! sessions, uninstall, move, repair, import, cloud saves and Wine tools.

use irori_settings_schema::{
    AppSettings, DynStore, GameSettings, SandboxSettings, WineInstallation, controller_prefs,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use irori_core::{CancellationToken, GameId, GameInfo, InstallPlatform, LaunchOption, Paths};

use crate::Backend;

mod executables;
mod ext_launch_hook;
pub(crate) use ext_launch_hook::ExtensionLaunchHook;
pub(crate) mod launch;
mod launch_hooks;
mod lifecycle;
mod log;
mod move_install;
mod prefix_tools;
mod prepare;
mod sandbox_spawn;
mod saves;
mod stream;
#[cfg(test)]
mod tests;
mod watch_start;
#[cfg(any(windows, test))]
pub(crate) use irori_platform::windows_elevate;

pub use executables::{ExeStartDirInput, GameExecutableCandidate, resolve_game_exe_path};
use lifecycle::titles_in_prefix;
pub use log::append_log;
pub(crate) use log::write_log_header;
pub use move_install::free_space;
pub use prefix_tools::{ComponentPlan, PrefixComponents, SnapshotFailure, TrackedToolHost};
pub use prepare::FirstLaunchOffer;
pub use stream::StreamClient;

/// A Wine prefix a game could play in ([`Backend::prefix_choices`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixChoice {
    pub path: PathBuf,
    /// Optional managed display name from `prefixes.json`.
    pub name: Option<String>,
    /// Titles of the installed games playing in it, sorted.
    pub games: Vec<String>,
}

/// One-off launch choices.
#[derive(Debug, Clone, Default)]
pub struct LaunchParams {
    pub option: Option<LaunchOption>,
    pub extra_args: Vec<String>,
    /// Start an outdated install without updating first.
    pub skip_version_check: bool,
    /// Verbose Wine/Proton logging for this session only.
    pub verbose: bool,
    /// The streaming client the session is for (Sunshine's Moonlight).
    pub stream: Option<StreamClient>,
    /// What Steam set when it started the game through its non-Steam
    /// shortcut, for its overlay (`iroriSteamOverlay`).
    pub steam: Option<crate::steam_overlay::SteamLaunch>,
    /// Play without the cloud-save download first: the user chose to play
    /// on this device's saves after it failed ([`irori_core::SaveDownloadFailed`]).
    pub skip_save_download: bool,
    /// One-off sandbox override for this session (used by "Run in sandbox").
    pub sandbox: Option<SandboxSettings>,
}

/// How long the cloud-save sync before a launch, or after a session, may
/// take. A store that hangs (a stalled connection) would otherwise keep the
/// game from starting, or the session from ending, for good; three minutes
/// is far longer than syncing a game's saves takes on a working connection.
pub const SAVE_SYNC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

/// What moving several games into a library folder did
/// ([`Backend::move_installs`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MoveReport {
    /// Games now in the folder.
    pub moved: usize,
    /// Games that weren't moved: their title and why.
    pub failed: Vec<(String, String)>,
}

/// A game process Irori started and is tracking.
#[derive(Debug, Clone)]
pub struct RunningGame {
    pub pid: u32,
    pub started: Instant,
    /// The user asked to stop it, so a quick non-zero exit is not a crash.
    pub stopping: bool,
    /// Follows a game another program started (Steam); stopping goes through it.
    pub watch: Option<Arc<dyn irori_core::GameWatch>>,
    /// What the game's sandbox keeps from it; `None` when it runs without one.
    pub sandbox: Option<SandboxSettings>,
    /// Win32 Job Object owning a Windows sandboxed process tree, so Stop
    /// terminates every child process cleanly.
    pub(crate) sandbox_job: Option<crate::windows_sandbox::SandboxJob>,
    /// Win32 Job Object owning an unsandboxed game process tree (without
    /// `KILL_ON_JOB_CLOSE`, so games outlive Irori restarts), allowing Stop to
    /// enumerate and terminate the full launcher + game + child tree.
    pub(crate) process_job: Option<irori_core_io::process::ProcessJob>,
    /// Cancellation tokens for session-scoped companion processes
    /// (`launch_programs` with `stop_with_game` and `before_launch_script_alongside`),
    /// cancelled immediately on Stop.
    pub(crate) stop_tokens: Vec<CancellationToken>,
    /// Install folder watched for third-party launcher sessions without an
    /// explicit [`irori_core::GameWatch`], used on Stop to close game processes
    /// without killing the third-party launcher client.
    pub(crate) watch_folder: Option<String>,
    /// Started via Windows UAC elevation (`ShellExecuteExW("runas")`), so Stop
    /// requires an elevated `taskkill.exe` instead of a standard-user kill.
    pub(crate) elevated: bool,
    /// What the started program leaves running when it hands over to the
    /// game and exits; stopping ends that too.
    pub(crate) handoff: Option<Arc<crate::follow::Handoff>>,
    /// The Wine build and prefix this process started in when run directly in a
    /// prefix, so Stop finds `wineserver` even for auto-detected Wine builds.
    pub(crate) wine_prefix: Option<(WineInstallation, PathBuf)>,
    /// Safe background minimization state (audio mute, temporary FPS cap,
    /// paused playtime accounting).
    pub(crate) background: crate::background_game::BackgroundState,
    /// Rollback token when launching automatically promoted an unstarted game
    /// to [`crate::PlayStatus::Playing`], reverted on startup crash.
    pub(crate) auto_play_revert: Option<crate::userdata::AutoPlayRevert>,
}

impl RunningGame {
    /// Active playtime elapsed so far, excluding durations paused while
    /// minimized to Big Picture.
    pub(crate) fn active_elapsed(&self) -> std::time::Duration {
        let now = Instant::now();
        let total = now.saturating_duration_since(self.started);
        total.saturating_sub(self.background.total_paused(now))
    }
}

/// What [`Backend::finish_session`] needs of a session that ended.
pub(crate) struct SessionEnd {
    pub id: GameId,
    /// `None` when the game left the library while it ran.
    pub game: Option<Arc<GameInfo>>,
    /// Store instance retained from launch so `after_exit` and post-session
    /// cloud saves keep working even if the store is later reloaded.
    pub store: Option<DynStore>,
    pub settings: GameSettings,
    pub started: Instant,
    /// When it started, as the session history records it.
    pub started_at: String,
    /// How the started program exited; `None` for a session followed again
    /// after a restart, whose exit nobody saw.
    pub exit: Option<Option<std::process::ExitStatus>>,
    /// Mods were applied for it and are taken out after.
    pub mods: bool,
    /// Whether the game actually started (false when a deferred launcher watch
    /// was cancelled or timed out before any game process appeared).
    pub record_session: bool,
    /// The launch was handed off to an external store client (such as GOG
    /// Galaxy), which owns cloud save sync for the session.
    pub delegated_launch: bool,
    pub log_file: PathBuf,
}

/// Whether a session counts as a failed start: the game exited with an error
/// within seconds of starting and nobody asked it to stop. A clean exit is
/// never one, since launchers (EA app, Ubisoft Connect) hand off and exit 0.
pub(crate) fn failed_start(
    status: Option<std::process::ExitStatus>,
    seconds: u64,
    stopped: bool,
) -> bool {
    if stopped {
        return false;
    }
    status.is_none_or(|s| !s.success() && seconds < FAILED_START_SECONDS)
}

/// The sandbox a launch runs in. Precedence for eligible games
/// (`applies_to(runner)` and not `InstallPlatform::Browser`):
/// `one_off_sandbox` > persisted per-game `iroriSandbox` override >
/// per-store `iroriStoreSandbox[runner.id()]` > global `game.iroriSandbox`.
/// Ineligible games (ROMs, Steam, third-party launchers, browser apps) run
/// unsandboxed unless explicitly overridden per game.
pub(crate) fn launch_sandbox(
    runner: &irori_core::Runner,
    platform: InstallPlatform,
    sandbox_overridden: bool,
    game_sandbox: SandboxSettings,
    store_sandbox: Option<SandboxSettings>,
    global_sandbox: SandboxSettings,
    one_off_sandbox: Option<SandboxSettings>,
) -> SandboxSettings {
    if sandbox_overridden {
        return one_off_sandbox.unwrap_or(game_sandbox);
    }
    if irori_runtime::sandbox::applies_to(runner) && platform != InstallPlatform::Browser {
        one_off_sandbox.or(store_sandbox).unwrap_or(global_sandbox)
    } else {
        SandboxSettings::default()
    }
}

impl Backend {
    pub(super) fn effective_launch_sandbox(
        &self,
        id: &GameId,
        game: &irori_core::GameInfo,
        settings: &GameSettings,
        app: &AppSettings,
        sandbox_override: Option<SandboxSettings>,
    ) -> SandboxSettings {
        if game.flatpak_app_id.is_some() || game.ms_store_aumid.is_some() {
            return SandboxSettings::default();
        }
        launch_sandbox(
            &id.runner,
            Self::target_platform(game),
            self.settings.overrides(id).is_overridden("iroriSandbox"),
            settings.sandbox,
            app.store_sandbox.get(id.runner.id()).copied(),
            app.game.sandbox,
            sandbox_override,
        )
    }
}

/// The Steam Linux Runtime a launch uses. A game's own choice stands; the
/// game defaults' reaches every native build except the ROM library's, whose
/// emulators are this computer's programs (often Flatpaks or AppImages) and
/// would not find their own libraries inside the runtime's container.
pub(crate) fn launch_steam_runtime(
    runner: &irori_core::Runner,
    own_choice: bool,
    runtime: Option<String>,
) -> Option<String> {
    if own_choice || *runner != irori_core::Runner::Emulation {
        runtime
    } else {
        None
    }
}

/// Terminate an elevated Windows game process and any tracked handoff or
/// job-object descendants in a single UAC-elevated `taskkill.exe` invocation.
pub(super) async fn stop_elevated_game(
    pid: Option<u32>,
    handoff: Option<Arc<crate::follow::Handoff>>,
    process_job: Option<irori_core_io::process::ProcessJob>,
) {
    #[cfg(windows)]
    {
        let mut pids = Vec::new();
        if let Some(pid) = pid.filter(|&p| p != 0) {
            pids.push(pid);
        }
        if let Some(job) = process_job {
            pids.extend(job.pids());
        }
        if let Some(handoff) = handoff {
            let extra = irori_core::task::spawn_blocking(move || handoff.pids())
                .await
                .unwrap_or_default();
            pids.extend(extra);
        }
        windows_elevate::kill_elevated_pids(pids, true);
    }
    #[cfg(not(windows))]
    let _ = (pid, handoff, process_job);
}

/// Propagate environment variable removals from a prepared launch environment
/// onto a store's [`CommandSpec`], preserving order and avoiding duplicates.
pub(crate) fn propagate_env_remove(command: &mut irori_core::CommandSpec, env_remove: &[String]) {
    for key in env_remove {
        if !command.env_remove.iter().any(|existing| existing == key) {
            command.env_remove.push(key.clone());
        }
    }
}

/// Sessions shorter than this that end in an error count as failed starts.
const FAILED_START_SECONDS: u64 = 10;

pub use irori_platform::LaunchCancelled;

/// How long a launch step that misses the cancel (a request with no
/// timeout, a store that never checks the token) may go on before it is
/// dropped. Processes it started end with the token on their own.
pub(super) const LAUNCH_CANCEL_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// Refuse to go on with a cancelled launch.
pub(super) fn check_launch(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(LaunchCancelled.into());
    }
    Ok(())
}

/// Run one step of a launch's preparation. A cancelled launch starts no
/// step, and a step that was under way when the launch was cancelled ends
/// it, whatever the step itself answered.
pub(super) async fn launch_step<T>(
    cancel: &CancellationToken,
    step: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    check_launch(cancel)?;
    match crate::downloads::stop_within(step, cancel, LAUNCH_CANCEL_GRACE).await {
        Some(result) if !cancel.is_cancelled() => result,
        _ => Err(LaunchCancelled.into()),
    }
}

impl Backend {
    /// Cancel the launch of `id` while it is being prepared (saves syncing,
    /// Wine or Proton being set up, the before-launch script). What the
    /// launch started stops with it; nothing else on the system is touched.
    /// Whether a launch was being prepared.
    pub fn cancel_launch(&self, id: &GameId) -> bool {
        self.statuses.cancel_launch(id)
    }

    /// End a launch cancelled after its store began: undo what it set up
    /// for the session. The error to return.
    pub(super) async fn abandon_launch(
        &self,
        id: &GameId,
        store: &DynStore,
        title: &str,
        log_file: &Path,
        mods: bool,
    ) -> anyhow::Error {
        if mods {
            for hook in self.extensions.launch_hooks() {
                hook.restore_after_launch(self, id, title).await;
            }
        }
        if let Err(e) = store.after_exit(&id.app_name, 0).await {
            tracing::warn!("after a cancelled launch of {id}: {e:#}");
        }
        append_log(log_file, "\nThe launch was cancelled.\n");
        LaunchCancelled.into()
    }

    pub fn is_running(&self, id: &GameId) -> bool {
        self.running.lock().contains_key(id)
    }

    /// The sandbox a running game was started in, if it runs sandboxed.
    pub fn running_sandbox(&self, id: &GameId) -> Option<SandboxSettings> {
        self.running.lock().get(id).and_then(|r| r.sandbox)
    }

    pub fn running_games(&self) -> Vec<GameId> {
        self.running.lock().keys().cloned().collect()
    }

    /// How long a running game has been running (excluding paused background
    /// minimization time).
    pub fn playing_for(&self, id: &GameId) -> Option<std::time::Duration> {
        self.running.lock().get(id).map(RunningGame::active_elapsed)
    }

    /// The process (and process group) Irori started for a running game.
    /// For a game another program owns, the command that handed it over.
    pub fn running_pid(&self, id: &GameId) -> Option<u32> {
        self.running.lock().get(id).map(|r| r.pid)
    }

    /// Every recorded play session, oldest first. Reads the history file;
    /// call off the UI thread.
    pub fn sessions(&self) -> Vec<crate::sessions::Session> {
        crate::sessions::read_all()
    }

    /// The sessions still going on, as they would be recorded if they ended
    /// now, so what is taken during them can be matched to them.
    fn running_sessions(&self) -> Vec<crate::sessions::Session> {
        let now = chrono::Local::now();
        self.running
            .lock()
            .iter()
            .map(|(id, r)| {
                let elapsed = r.started.elapsed();
                let started = now - chrono::Duration::from_std(elapsed).unwrap_or_default();
                crate::sessions::Session {
                    game: id.key(),
                    started: started.to_rfc3339(),
                    seconds: elapsed.as_secs(),
                    ..Default::default()
                }
            })
            .collect()
    }

    /// Screenshots the user took and clips the replay buffer saved while
    /// playing, newest first. Reads the session history and lists the
    /// folders; call off the UI thread.
    pub fn screenshots(&self) -> crate::screenshots::ScreenshotIndex {
        // A clip folder is named after its game's title; an installed copy
        // wins over another store's copy of the same game.
        let library = self.library();
        let mut titles = std::collections::HashMap::new();
        for g in library.all_games().filter(|g| !g.is_dlc) {
            let name = irori_core::paths::sanitize(g.title.trim());
            if g.is_installed || !titles.contains_key(&name) {
                titles.insert(name, g.id().key());
            }
        }
        let folders =
            crate::screenshots::folders(&self.settings.app(), |name| titles.get(name).cloned());
        // A session is recorded when it ends; what is taken during the
        // running ones belongs to them already.
        let mut sessions = self.sessions();
        sessions.extend(self.running_sessions());
        crate::screenshots::build(&folders, &sessions, &Paths::get().screenshot_index_file())
    }

    /// Make `id`'s playtime `seconds`, or with `None` what Irori counted
    /// again ("Edit time played"). Sessions played later add to it, and
    /// sync carries the edit to the other computers without counting time
    /// twice. Writes the library file; call off the UI thread.
    pub fn set_playtime(&self, id: &GameId, seconds: Option<u64>) {
        // Sync sees the edit whole, as it sees a session.
        let _playtime = self.lock_playtime_guards();
        self.userdata.set_playtime(id, seconds);
    }

    /// Give `to` everything the user kept about `from`, its session history
    /// included, for one game that now has another library entry (a ROM
    /// played as a PC game, an added game merged into another). Without
    /// the sessions, Activity and Stats would still count the old entry's
    /// play under `from`, apart from the playtime that moved to `to`.
    /// Writes the library and session files; call off the UI thread.
    pub fn carry_over_game(&self, from: &GameId, to: &GameId) -> Result<()> {
        // Sync sees the sessions and the playtime move together.
        let _playtime = self.lock_playtime_guards();
        crate::sessions::move_game(&from.key(), &to.key())?;
        self.userdata.carry_over(from, to);
        Ok(())
    }

    /// The folder holding most of the screenshots and clips of `id`'s
    /// entry (any of its copies); `None` before any was taken. Lists the
    /// folders; call off the UI thread.
    pub fn captures_folder(&self, id: &GameId) -> Option<std::path::PathBuf> {
        let library = self.library();
        let mut keys: Vec<String> = library.copies_of(id).iter().map(GameId::key).collect();
        if keys.is_empty() {
            keys.push(id.key());
        }
        self.screenshots().folder_of(&keys)
    }

    /// Whether `runner` currently installs, updates, repairs, and removes games
    /// itself. Queries the registered [`irori_core::Store<irori_settings_schema::GameSettings>::descriptor`] dynamically,
    /// falling back to [`irori_core::Runner::manages_installs`].
    pub fn store_manages_installs(&self, runner: &irori_core::Runner) -> bool {
        self.store_capabilities(runner).manages_installs
    }

    /// Refuse to touch the files of a game another launcher manages (Steam
    /// without Aurelia) or a read-only source (PlayStation Network), before
    /// anything moves or is deleted.
    pub(super) fn ensure_managed(&self, id: &GameId) -> Result<()> {
        let caps = self.store_capabilities(&id.runner);
        let name = self.store_display_name(&id.runner);
        if caps.read_only {
            bail!(
                "{name} is a read-only library source; its games cannot be installed or modified here."
            );
        }
        anyhow::ensure!(
            caps.manages_installs,
            "{name} installs, updates and removes its own games. Use {name} for that."
        );
        Ok(())
    }

    /// Ask the client of a store that installs its own games (Steam, third-party
    /// launchers) to install, remove, verify or show `id`. Irori's files are untouched.
    pub async fn client_action(&self, id: &GameId, action: irori_core::ClientAction) -> Result<()> {
        let caps = self.store_capabilities(&id.runner);
        let name = self.store_display_name(&id.runner);
        if caps.read_only {
            bail!("{name} is a read-only library source and has no desktop client.");
        }
        anyhow::ensure!(!caps.manages_installs, "Irori installs {name} games itself");
        let store = self
            .store(&id.runner)
            .with_context(|| format!("{name} is not available"))?;
        store.client_action(&id.app_name, action).await?;
        if matches!(
            action,
            irori_core::ClientAction::Install
                | irori_core::ClientAction::Uninstall
                | irori_core::ClientAction::Verify
        ) {
            self.note_client_action(id.runner.clone(), irori_core::util::unix_now());
        }
        Ok(())
    }

    /// Ask the store's Windows bottle client (such as a configured macOS
    /// Windows Steam bottle) to install `id` inside the bottle.
    pub async fn install_in_bottle(&self, id: &GameId) -> Result<()> {
        let caps = self.store_capabilities(&id.runner);
        let name = self.store_display_name(&id.runner);
        anyhow::ensure!(
            caps.has_client || !caps.manages_installs,
            "Irori installs {name} games itself"
        );
        let store = self
            .store(&id.runner)
            .with_context(|| format!("{name} is not available"))?;
        store.install_in_bottle(&id.app_name).await
    }

    pub fn installed_game(&self, id: &GameId) -> Result<Arc<GameInfo>> {
        let game = self
            .game(id)
            .with_context(|| format!("{} is not in the library", id.app_name))?;
        if !game.is_installed {
            bail!("{} is not installed", game.title);
        }
        Ok(game)
    }

    pub(super) fn target_platform(game: &GameInfo) -> InstallPlatform {
        game.installed_platform()
            .unwrap_or(InstallPlatform::Windows)
    }

    /// The sandbox `id` starts in, as its settings stand now.
    pub fn sandbox_of(&self, id: &GameId) -> SandboxSettings {
        let app = self.settings.app();
        let platform = self
            .game(id)
            .map_or(InstallPlatform::Windows, |g| Self::target_platform(&g));
        launch_sandbox(
            &id.runner,
            platform,
            self.settings.overrides(id).is_overridden("iroriSandbox"),
            self.settings.game(id).sandbox,
            app.store_sandbox.get(id.runner.id()).copied(),
            app.game.sandbox,
            None,
        )
    }

    /// The Wine prefixes `id` could use instead of its own: those in the
    /// prefixes folder, and those other installed games play in, each with
    /// the titles of the games using it. Only prefixes that exist are
    /// listed. Reads folders; call off the UI thread.
    pub fn prefix_choices(&self, id: &GameId) -> Vec<PrefixChoice> {
        self.prefix_choices_excluding(Some(id))
    }

    /// All existing Wine prefixes on disk (in the prefixes folder or used by
    /// installed games), for Game defaults and Add game pickers where no
    /// specific `GameId` is being excluded. Reads folders; call off the UI thread.
    pub fn all_prefix_choices(&self) -> Vec<PrefixChoice> {
        self.prefix_choices_excluding(None)
    }

    fn prefix_choices_excluding(&self, exclude: Option<&GameId>) -> Vec<PrefixChoice> {
        let app = self.settings.app();
        let hooks = self.extension::<crate::extensions::PrefixHooks>();
        let lookup = |p: &Path| hooks.as_ref().and_then(|h| (h.choice_name)(p));
        let mut choices: Vec<PrefixChoice> =
            irori_runtime::prefixes_in(&irori_runtime::prefixes_root(&app))
                .into_iter()
                .map(|path| PrefixChoice {
                    name: lookup(&path),
                    path,
                    games: Vec::new(),
                })
                .collect();
        let library = self.library();
        for game in library.all_games() {
            if game.is_dlc
                || !game.is_installed
                || exclude.is_some_and(|ex| game.id() == *ex)
                || !self.store_manages_installs_directly(game.runner_ref())
                || !Self::target_platform(game).needs_wine()
            {
                continue;
            }
            let prefix = irori_runtime::prefix_path(&app, &self.settings.game(&game.id()), game);
            match choices.iter_mut().find(|c| c.path == prefix) {
                Some(choice) => choice.games.push(game.title.clone()),
                None if irori_runtime::is_prefix(&prefix) => choices.push(PrefixChoice {
                    name: lookup(&prefix),
                    path: prefix,
                    games: vec![game.title.clone()],
                }),
                None => {}
            }
        }
        for choice in &mut choices {
            choice.games.sort_by_key(|t| t.to_lowercase());
            choice.games.dedup();
        }
        choices.sort_by_key(|c| c.path.to_string_lossy().to_lowercase());
        choices
    }

    /// The titles of the other installed games whose prefix is `prefix`,
    /// whose own files deleting it would take. Reads their settings; call
    /// off the UI thread.
    pub fn games_sharing_prefix(&self, id: &GameId, prefix: &Path) -> Vec<String> {
        let app = self.settings.app();
        let library = self.library();
        let others = library
            .all_games()
            .filter(|g| {
                !g.is_dlc
                    && g.is_installed
                    && g.id() != *id
                    && self.store_manages_installs_directly(g.runner_ref())
                    && Self::target_platform(g).needs_wine()
            })
            .map(|g| {
                let settings = self.settings.game(&g.id());
                (
                    g.title.clone(),
                    crate::prefixes::resolve(&irori_runtime::prefix_path(&app, &settings, g)),
                )
            });
        titles_in_prefix(others, &crate::prefixes::resolve(prefix))
    }

    /// The umu database id `id` runs with when umu starts it, and where it
    /// came from; `None` when it has none (umu then runs it as `umu-0`).
    pub async fn umu_id(&self, id: &GameId) -> Option<irori_runtime::umu::UmuMatch> {
        let game = self.game(id)?;
        let settings = self.settings.game(id);
        irori_runtime::umu::resolve(id, &game.title, &settings).await
    }

    /// Titles of the umu database matching `query`, one per id.
    pub async fn umu_suggestions(
        &self,
        query: &str,
        limit: usize,
    ) -> Vec<irori_runtime::umu::UmuEntry> {
        match irori_runtime::umu::database().await {
            Some(entries) => irori_runtime::umu::suggestions(&entries, query, limit),
            None => Vec::new(),
        }
    }

    /// Plan the game's programs alongside, if it has any. Steam games reach
    /// Steam's Proton prefix through `protontricks-launch`.
    fn plan_programs(
        &self,
        id: &GameId,
        game: &GameInfo,
        settings: &GameSettings,
        environment: &irori_core::LaunchEnvironment,
    ) -> Option<crate::programs::Plan> {
        let programs = &settings.launch_programs;
        if !programs.iter().any(|p| p.enabled) {
            return None;
        }
        let steam_launch = (cfg!(target_os = "linux")
            && id.runner == irori_core::Runner::Steam
            && programs.iter().any(|p| p.enabled && p.in_prefix))
        .then(|| {
            let install = game.install_path()?;
            let prefix = irori_runtime::protontricks::prefix_of(&install, &id.app_name)?;
            if !prefix.is_dir() {
                return None;
            }
            let mut argv = irori_runtime::protontricks::launch_command()?;
            argv.extend(["--appid".to_string(), id.app_name.to_string()]);
            Some(argv)
        })
        .flatten();
        let plan = crate::programs::plan(&crate::programs::PlanInput {
            programs,
            environment,
            host: irori_core::HostPlatform::current(),
            identity: crate::programs::identity_env(game),
            steam_launch,
        });
        Some(plan)
    }
}

pub(super) fn start_virtual_xbox_pad(
    isolated: bool,
    controller: &controller_prefs::ControllerPrefs,
    settings: &GameSettings,
) -> Option<irori_gamepad::VirtualXboxPadSession> {
    if isolated || !controller.effective_virtual_xbox_pad(settings.virtual_xbox_pad) {
        return None;
    }
    let remaps = controller.remaps_for_game_override(Some(settings.controller_profile.as_str()));
    irori_gamepad::VirtualXboxPadSession::start_from_global_router(&remaps)
}

pub(super) async fn restore_controllers(
    sc_controller: Option<crate::sc_controller::ScControllerSession>,
    virtual_xbox_pad: Option<irori_gamepad::VirtualXboxPadSession>,
) {
    drop(virtual_xbox_pad);
    crate::sc_controller::ScControllerSession::restore_opt(sc_controller).await;
}

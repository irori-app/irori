//! Game operations that span stores and runtime: launching and tracking
//! sessions, uninstall, move, repair, import, cloud saves and Wine tools.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use irori_core::log_cap;
use irori_core::process::{self, CancellationToken, ExecResult, RunOptions};
use irori_core::{
    Event, GameId, GameInfo, InstallPlatform, InstallProgress, LaunchOption, LaunchRequest, Notice,
    NoticeLevel, Outcome, Paths, RemoveArgs, Runner, SaveConflict, SaveDownloadFailed, StatusKind,
    SyncDirection, util,
};
use irori_runtime::Target;
use serde_json::Value;

use crate::Backend;
use crate::inhibit::Inhibitor;

/// A Wine prefix a game could play in ([`Backend::prefix_choices`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixChoice {
    pub path: PathBuf,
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
    pub stream: Option<crate::sunshine::StreamClient>,
    /// What Steam set when it started the game through its non-Steam
    /// shortcut, for its overlay (`iroriSteamOverlay`).
    pub steam: Option<crate::steam_overlay::SteamLaunch>,
    /// Play without the cloud-save download first: the user chose to play
    /// on this device's saves after it failed ([`SaveDownloadFailed`]).
    pub skip_save_download: bool,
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
    pub sandbox: Option<irori_core::SandboxSettings>,
    /// What the started program leaves running when it hands over to the
    /// game and exits; stopping ends that too.
    pub(crate) handoff: Option<Arc<crate::follow::Handoff>>,
}

/// What [`Backend::finish_session`] needs of a session that ended.
pub(crate) struct SessionEnd {
    pub id: GameId,
    /// `None` when the game left the library while it ran.
    pub game: Option<Arc<GameInfo>>,
    pub settings: irori_core::GameSettings,
    pub started: Instant,
    /// When it started, as the session history records it.
    pub started_at: String,
    /// How the started program exited; `None` for a session followed again
    /// after a restart, whose exit nobody saw.
    pub exit: Option<Option<std::process::ExitStatus>>,
    /// Mods were applied for it and are taken out after.
    pub mods: bool,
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

/// The sandbox a launch runs in. A game's own choice stands; the game
/// defaults' applies only where a sandbox can hold the game (Linux, a store
/// or added game Irori starts itself, not a ROM or a web app), so turning it
/// on for every game never stops the others from starting.
pub(crate) fn launch_sandbox(
    runner: irori_core::Runner,
    platform: InstallPlatform,
    own_choice: bool,
    sandbox: irori_core::SandboxSettings,
) -> irori_core::SandboxSettings {
    if own_choice
        || (irori_runtime::sandbox::applies_to(runner) && platform != InstallPlatform::Browser)
    {
        sandbox
    } else {
        irori_core::SandboxSettings::default()
    }
}

/// The Steam Linux Runtime a launch uses. A game's own choice stands; the
/// game defaults' reaches every native build except the ROM library's, whose
/// emulators are this computer's programs (often Flatpaks or AppImages) and
/// would not find their own libraries inside the runtime's container.
pub(crate) fn launch_steam_runtime(
    runner: irori_core::Runner,
    own_choice: bool,
    runtime: Option<String>,
) -> Option<String> {
    if own_choice || runner != irori_core::Runner::Emulation {
        runtime
    } else {
        None
    }
}

/// End what a launcher left running. On Unix it is in the launcher's process
/// group, which stopping already signals; Windows has to find each process.
async fn stop_handoff(handoff: Option<Arc<crate::follow::Handoff>>, force: bool) {
    #[cfg(windows)]
    if let Some(handoff) = handoff {
        let pids = tokio::task::spawn_blocking(move || handoff.pids())
            .await
            .unwrap_or_default();
        for pid in pids {
            process::kill_group(pid, force);
        }
    }
    #[cfg(not(windows))]
    let _ = (handoff, force);
}

/// Propagate environment variable removals from a prepared launch environment
/// onto a store's [`CommandSpec`], preserving order and avoiding duplicates.
pub(crate) fn propagate_env_remove(
    command: &mut irori_core::process::CommandSpec,
    env_remove: &[String],
) {
    for key in env_remove {
        if !command.env_remove.iter().any(|existing| existing == key) {
            command.env_remove.push(key.clone());
        }
    }
}

/// Sessions shorter than this that end in an error count as failed starts.
const FAILED_START_SECONDS: u64 = 10;

/// The user cancelled a launch while it was being prepared
/// ([`Backend::cancel_launch`]). Found anywhere in an `anyhow` chain; it is
/// the user's own doing, so screens show no error for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchCancelled;

impl LaunchCancelled {
    /// Whether `error` is a cancelled launch.
    pub fn of(error: &anyhow::Error) -> bool {
        error.chain().any(|e| e.is::<LaunchCancelled>())
    }
}

impl std::fmt::Display for LaunchCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The launch was cancelled")
    }
}

impl std::error::Error for LaunchCancelled {}

/// How long a launch step that misses the cancel (a request with no
/// timeout, a store that never checks the token) may go on before it is
/// dropped. Processes it started end with the token on their own.
const LAUNCH_CANCEL_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// Refuse to go on with a cancelled launch.
fn check_launch(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(LaunchCancelled.into());
    }
    Ok(())
}

/// Run one step of a launch's preparation. A cancelled launch starts no
/// step, and a step that was under way when the launch was cancelled ends
/// it, whatever the step itself answered.
async fn launch_step<T>(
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
    async fn abandon_launch(
        &self,
        id: &GameId,
        store: &irori_core::DynStore,
        title: &str,
        log_file: &Path,
        mods: bool,
    ) -> anyhow::Error {
        if mods {
            self.restore_mods(id, title).await;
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
    pub fn running_sandbox(&self, id: &GameId) -> Option<irori_core::SandboxSettings> {
        self.running.lock().get(id).and_then(|r| r.sandbox)
    }

    pub fn running_games(&self) -> Vec<GameId> {
        self.running.lock().keys().cloned().collect()
    }

    /// How long a running game has been running.
    pub fn playing_for(&self, id: &GameId) -> Option<std::time::Duration> {
        self.running.lock().get(id).map(|r| r.started.elapsed())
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
                    crashed: false,
                    exit_code: None,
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
        let _playtime = self.sync.playtime_guard();
        self.userdata.set_playtime(id, seconds);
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

    /// Refuse to touch the files of a game another launcher manages (Steam),
    /// before anything moves or is deleted.
    fn ensure_managed(id: &GameId) -> Result<()> {
        anyhow::ensure!(
            id.runner.manages_installs(),
            "{} installs, updates and removes its own games. Use {} for that.",
            id.runner.store_name(),
            id.runner.store_name()
        );
        Ok(())
    }

    /// Ask the client of a store that installs its own games (Steam) to
    /// install, remove, verify or show `id`. Irori's files are untouched.
    pub async fn client_action(&self, id: &GameId, action: irori_core::ClientAction) -> Result<()> {
        anyhow::ensure!(
            !id.runner.manages_installs(),
            "Irori installs {} games itself",
            id.runner.store_name()
        );
        let store = self
            .store(id.runner)
            .with_context(|| format!("{} is not available", id.runner.store_name()))?;
        store.client_action(&id.app_name, action).await
    }

    pub(crate) fn installed_game(&self, id: &GameId) -> Result<Arc<GameInfo>> {
        let game = self
            .game(id)
            .with_context(|| format!("{} is not in the library", id.app_name))?;
        if !game.is_installed {
            bail!("{} is not installed", game.title);
        }
        Ok(game)
    }

    fn target_platform(game: &GameInfo) -> InstallPlatform {
        game.installed_platform()
            .unwrap_or(InstallPlatform::Windows)
    }

    /// The sandbox `id` starts in, as its settings stand now.
    pub fn sandbox_of(&self, id: &GameId) -> irori_core::SandboxSettings {
        let platform = self
            .game(id)
            .map_or(InstallPlatform::Windows, |g| Self::target_platform(&g));
        launch_sandbox(
            id.runner,
            platform,
            self.settings.overrides(id).is_overridden("iroriSandbox"),
            self.settings.game(id).sandbox,
        )
    }

    /// The Wine prefixes `id` could use instead of its own: those in the
    /// prefixes folder, and those other installed games play in, each with
    /// the titles of the games using it. Only prefixes that exist are
    /// listed. Reads folders; call off the UI thread.
    pub fn prefix_choices(&self, id: &GameId) -> Vec<PrefixChoice> {
        let app = self.settings.app();
        let mut choices: Vec<PrefixChoice> =
            irori_runtime::prefixes_in(&irori_runtime::prefixes_root(&app))
                .into_iter()
                .map(|path| PrefixChoice {
                    path,
                    games: Vec::new(),
                })
                .collect();
        let library = self.library();
        for game in library.all_games() {
            if game.is_dlc
                || !game.is_installed
                || game.id() == *id
                || !Self::target_platform(game).needs_wine()
            {
                continue;
            }
            let prefix = irori_runtime::prefix_path(&app, &self.settings.game(&game.id()), game);
            match choices.iter_mut().find(|c| c.path == prefix) {
                Some(choice) => choice.games.push(game.title.clone()),
                None if irori_runtime::is_prefix(&prefix) => choices.push(PrefixChoice {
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
                    && Self::target_platform(g).needs_wine()
            })
            .map(|g| {
                let settings = self.settings.game(&g.id());
                (
                    g.title.clone(),
                    irori_runtime::prefix_path(&app, &settings, g),
                )
            });
        titles_in_prefix(others, prefix)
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

    /// Launch a game and track it until it exits.
    pub async fn launch(
        &self,
        id: &GameId,
        option: Option<LaunchOption>,
        extra_args: Vec<String>,
    ) -> Result<()> {
        Box::pin(self.launch_with(
            id,
            LaunchParams {
                option,
                extra_args,
                ..Default::default()
            },
        ))
        .await
    }

    /// Launch with one-off choices (skip the store's version check, verbose
    /// logs for this session).
    pub async fn launch_with(&self, id: &GameId, params: LaunchParams) -> Result<()> {
        let LaunchParams {
            option,
            extra_args,
            skip_version_check,
            verbose,
            stream,
            steam,
            skip_save_download,
        } = params;
        if self.is_running(id) {
            bail!("already running");
        }
        if self.statuses.is_busy(id) {
            bail!("another operation is in progress");
        }
        let game = self.installed_game(id)?;
        let store = self
            .store(id.runner)
            .with_context(|| format!("{} is not available", id.runner))?;
        // Cancelling fires `cancel`: the steps below pass it on to what they
        // start, and none starts once it fired.
        let (guard, cancel) = self.statuses.launch_guard(id);

        if game.browser_url.is_none()
            && !launch_step(&cancel, async {
                Ok(store.is_available(&id.app_name).await)
            })
            .await?
        {
            return Err(irori_core::GameFilesMissing {
                title: game.title.clone(),
                path: game.install_path(),
            }
            .into());
        }

        let app = self.settings.app();
        if let Some(o) = &option {
            self.settings.set_game_value(
                id,
                "lastUsedLaunchOption",
                Some(serde_json::to_value(o).unwrap_or(Value::Null)),
            );
        }
        let mut settings = self.settings.game(id);
        settings.sandbox = launch_sandbox(
            id.runner,
            Self::target_platform(&game),
            self.settings.overrides(id).is_overridden("iroriSandbox"),
            settings.sandbox,
        );
        settings.steam_runtime = launch_steam_runtime(
            id.runner,
            self.settings.overrides(id).is_overridden("steamRuntime"),
            settings.steam_runtime.take(),
        );
        if verbose {
            settings.verbose_logs = true;
        }
        if let Some(client) = &stream {
            client.apply(&mut settings, app.sunshine.match_client);
        }
        // After the stream, which may turn gamescope on.
        if let Some(steam) = &steam
            && let Err(skipped) = steam.apply(id.runner, &mut settings)
            && skipped != crate::steam_overlay::Skipped::Off
        {
            tracing::info!("{id} starts without Steam's overlay: {skipped:?}");
        }
        let ctx = self.op_context(id, cancel.clone());
        let target = Target {
            id,
            game: &game,
            platform: Self::target_platform(&game),
        };

        if settings.auto_sync_saves
            && store.supports_cloud_saves()
            && game.cloud_save_enabled
            && !skip_save_download
            && self.is_online()
        {
            ctx.step.as_ref()("Syncing saves");
            match launch_step(&cancel, async { Ok(self.save_locations(id).await) }).await? {
                // A save folder Irori can't work out is the game's setup,
                // not the cloud's; the game page's cloud saves say so.
                Err(e) => tracing::warn!("pre-launch save sync of {id}: {e:#}"),
                Ok(saves) => {
                    self.snapshot_saves(id, &saves, SyncDirection::Download)
                        .await;
                    let synced = launch_step(&cancel, async {
                        Ok(self
                            .sync_saves_limited(
                                id,
                                &store,
                                SyncDirection::Download,
                                &saves,
                                &cancel,
                            )
                            .await)
                    })
                    .await?;
                    if let Err(e) = synced {
                        // Playing on would build on saves the next upload
                        // overwrites, or that overwrite the cloud's; the
                        // caller asks the user.
                        if SaveConflict::of(&e).is_some() {
                            return Err(e);
                        }
                        tracing::warn!("pre-launch save sync of {id}: {e:#}");
                        return Err(SaveDownloadFailed {
                            reason: format!("{e:#}"),
                        }
                        .into());
                    }
                }
            }
        }

        ctx.step.as_ref()("Preparing");
        // Another launcher starts its games with its own settings; Irori's
        // Wine, wrappers and variables would only apply to the opener.
        let mut environment = if id.runner.manages_installs() {
            Box::pin(launch_step(
                &cancel,
                irori_runtime::prepare_launch(&app, &settings, target, &ctx),
            ))
            .await?
        } else {
            Default::default()
        };
        // A store's update may have deleted ReShade from the game folder.
        self.restore_graphics_mods(id).await;
        // Sync active Ultrawide fix to current display resolution if enabled.
        self.sync_ultrawide_for_launch(id).await;
        // Wine loads its own DLL unless told to prefer the game folder's.
        if environment.wine.is_some() {
            self.reshade_launch_env(id, &mut environment.env).await;
            self.mods_launch_env(id, &game, &mut environment.env).await;
            self.optiscaler_launch_env(id, &mut environment.env).await;
            self.ultrawide_launch_env(id, &mut environment.env).await;
        }
        check_launch(&cancel)?;
        // prepare_launch refuses rather than leaving the sandbox out, so a
        // game set to run sandboxed that got this far is in one.
        let sandbox = (settings.sandbox.is_enabled()
            && irori_runtime::sandbox::applies_to(id.runner)
            && target.platform != InstallPlatform::Browser)
            .then_some(settings.sandbox);

        // "Turn off logs" sends everything to /dev/null; stores and scripts
        // still get a path to write to.
        let log_file = if app.disable_logs {
            PathBuf::from(irori_core::platform::null_device())
        } else {
            Paths::get().game_log_file(id)
        };
        write_log_header(&log_file, &game, &settings, sandbox)?;

        // A script run alongside stops with the session, or as soon as this
        // launch fails (dropped below without `end`).
        let mut alongside = None;
        if !settings.before_launch_script_path.is_empty() {
            ctx.step.as_ref()("Running script");
            if settings.before_launch_script_alongside {
                alongside = Some(crate::programs::Programs::start(
                    crate::programs::script_alongside(&settings.before_launch_script_path, &game),
                    &log_file,
                ));
            } else {
                launch_step(
                    &cancel,
                    run_script(
                        &settings.before_launch_script_path,
                        &game,
                        &log_file,
                        Some(&cancel),
                    ),
                )
                .await?;
            }
        }

        // Programs alongside run with the Wine layer the store gets.
        let request_env = environment.clone();
        let mut programs = self
            .plan_programs(id, &game, &settings, &request_env)
            .map(|plan| crate::programs::Programs::prepare(plan, &log_file));
        // Under umu, a game whose programs join its container offers it.
        if crate::programs::shares_container(
            &settings.launch_programs,
            &environment,
            irori_core::HostPlatform::current(),
        ) {
            environment
                .env
                .entry(crate::programs::UMU_NSENTER.into())
                .or_insert_with(|| "1".into());
        }
        let request = LaunchRequest {
            option,
            extra_args,
            offline: settings.offline_mode || !self.is_online(),
            skip_version_check,
            log_file: log_file.clone(),
            environment,
            settings: settings.clone(),
        };
        check_launch(&cancel)?;
        // What the store set up for this session (GOG's Galaxy service, an
        // Xbox launch view) ends with `after_exit`, also when the launch is
        // cancelled once the store began.
        // Mods go in before the store builds the launch: a program a mod
        // brings (a script extender's loader as the game's program) must be
        // there when the store checks it.
        let mods = self.apply_mods(id, &game, &log_file).await?;
        let mut plan = match crate::downloads::stop_within(
            store.launch(&id.app_name, &request, ctx),
            &cancel,
            LAUNCH_CANCEL_GRACE,
        )
        .await
        {
            Some(Ok(plan)) if !cancel.is_cancelled() => plan,
            Some(Err(e)) if !cancel.is_cancelled() => {
                if mods {
                    self.restore_mods(id, &game.title).await;
                }
                return Err(e);
            }
            _ => {
                return Err(self
                    .abandon_launch(id, &store, &game.title, &log_file, mods)
                    .await);
            }
        };
        // An Intel Mac build started from Irori's arm64 process would hang:
        // it goes through Rosetta, which the UI offers to install if needed.
        if target.platform == InstallPlatform::Mac && plan.watch.is_none() {
            let folder = game.install_path();
            let command = std::mem::replace(&mut plan.command, process::CommandSpec::new(""));
            match irori_runtime::rosetta::for_launch(command, folder, settings.rosetta, &game.title)
                .await
            {
                Ok(command) => plan.command = command,
                Err(e) => {
                    if mods {
                        self.restore_mods(id, &game.title).await;
                    }
                    if let Err(e) = store.after_exit(&id.app_name, 0).await {
                        tracing::warn!("after a refused launch of {id}: {e:#}");
                    }
                    return Err(e);
                }
            }
        }
        propagate_env_remove(&mut plan.command, &request.environment.env_remove);
        append_log(&log_file, &format!("Launch command: {}\n\n", plan.command));
        // Windows' own graphics preference, for a program Irori starts.
        if id.runner.manages_installs()
            && plan.watch.is_none()
            && target.platform != InstallPlatform::Browser
            && let Some(note) = self
                .apply_gpu_preference(
                    id,
                    game.install
                        .as_ref()
                        .map_or("", |i| i.install_path.as_str()),
                    &settings,
                    &plan.command,
                )
                .await
        {
            append_log(&log_file, &note);
        }
        // A graphics card hidden from the game (Windows): enabled again when
        // the session ends, or as soon as this launch fails or is cancelled,
        // since every early return drops it.
        let mut hidden_gpu = None;
        if !settings.hide_gpu.trim().is_empty()
            && plan.watch.is_none()
            && target.platform != InstallPlatform::Browser
            && let Some(hidden) = self.hide_gpu_for_launch(id, &settings.hide_gpu).await
        {
            if let Some(note) = &hidden.note {
                append_log(&log_file, note);
            }
            hidden_gpu = hidden.held;
        }

        // Programs started before the game; the game waits for each. A
        // launch that fails from here drops them, which stops them.
        if let Some(programs) = &mut programs {
            programs.start_before(&cancel).await;
        }
        // The game writes its own output; past the cap, cut the log back to
        // the details above (Wine warnings in a loop can add 100 MiB/s).
        let header = std::fs::metadata(&log_file).map(|m| m.len()).unwrap_or(0);
        // The last moment a cancel counts: from here on the game runs, and
        // stopping it is Stop.
        if cancel.is_cancelled() {
            return Err(self
                .abandon_launch(id, &store, &game.title, &log_file, mods)
                .await);
        }
        let spawned = process::spawn(&plan.command, Some(&log_file))
            .and_then(|child| Ok((child.id().context("game exited immediately")?, child)));
        let (pid, mut child) = match spawned {
            Ok(started) => started,
            Err(e) => {
                if mods {
                    self.restore_mods(id, &game.title).await;
                }
                return Err(e);
            }
        };
        let bound = (!app.disable_logs).then(|| {
            self.spawn(log_cap::bound_log(
                log_file.clone(),
                header,
                log_cap::GAME_LOG_CAP,
            ))
        });
        if let Some(programs) = &mut programs {
            programs.start_with_game();
        }
        let awake = self.spawn(Inhibitor::acquire_owned(format!("Playing {}", game.title)));
        // A game another program owns is followed through it below. A browser
        // opened through `xdg-open` may start the user's whole browser, which
        // is no game's to keep.
        let handoff = (plan.watch.is_none()
            && id.runner != irori_core::Runner::Launchers
            && target.platform != InstallPlatform::Browser)
            .then(|| crate::follow::Handoff::new(pid));
        let started = Instant::now();
        let started_at = util::now_rfc3339();
        // Open until everything after the session is done, below.
        let open = crate::power::OpenSession::new(self);
        self.running.lock().insert(
            id.clone(),
            RunningGame {
                pid,
                started,
                stopping: false,
                watch: plan.watch.clone(),
                sandbox,
                handoff: handoff.clone(),
            },
        );
        // The game runs: no launch is left to cancel.
        drop(guard);
        // Kept on disk, so an Irori that closes or crashes before the game
        // ends follows it again when it starts. A game another program owns
        // is that program's to follow, and a browser is no game's.
        if plan.watch.is_none() && target.platform != InstallPlatform::Browser {
            let process_start = self
                .spawn_blocking(move || crate::running::process_start(pid))
                .await
                .ok()
                .flatten();
            let folder = (id.runner == irori_core::Runner::Launchers)
                .then(|| game.install.as_ref().map(|i| i.install_path.clone()))
                .flatten()
                .filter(|p| !p.is_empty());
            crate::running::remember(crate::running::Record {
                game: id.key(),
                pid,
                started_at: started_at.clone(),
                process_start,
                folder,
                mods,
            });
        }
        // Recording starts before the status says "playing", so whatever
        // follows that status sees the replay buffer.
        // The game's own program names its sound for "game" audio.
        let sound_app = game
            .install
            .as_ref()
            .and_then(|i| crate::gpu_preference::game_program(&plan.command, &i.install_path))
            .and_then(|p| {
                p.rsplit(['/', '\\'])
                    .next()
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned)
            });
        self.start_replay(id, &game.title, &settings.replay, sound_app);
        let backups = (settings.ludusavi_interval > 0).then(|| {
            let stop = CancellationToken::new();
            let (b, id, title) = (self.clone(), id.clone(), game.title.clone());
            let every = crate::ludusavi::backup_interval(settings.ludusavi_interval);
            let until = stop.clone();
            let task =
                self.spawn(async move { b.back_up_while_playing(id, title, every, until).await });
            (stop, task)
        });
        // New achievements are announced as they unlock, not only after.
        let live_achievements = app.achievement_notices.then(|| {
            let stop = CancellationToken::new();
            let (b, id, title) = (self.clone(), id.clone(), game.title.clone());
            let until = stop.clone();
            self.spawn(async move { b.watch_achievements_while_playing(id, title, until).await });
            stop
        });
        self.statuses.set(id, StatusKind::Playing);
        self.userdata
            .record_launch(id, app.max_recent_games as usize);

        // A hidden game behind the PIN isn't announced to friends either.
        let discord = app
            .discord_application()
            .filter(|_| settings.discord_presence && !self.concealed(id));
        if let Some(application) = discord.clone() {
            let presence = self.presence.clone();
            let started_ms = (util::unix_now() as i64).saturating_mul(1000);
            let shown = crate::discord::Shown::new(application, id, &game, started_ms);
            let id = id.clone();
            self.spawn(async move { presence.playing(id, shown) });
        }

        // A third-party launcher's games are followed by their own processes;
        // a store whose client starts the game says how to follow it.
        let (probe, wait): (Option<crate::follow::Probe>, Option<crate::follow::WaitFn>) =
            match &plan.watch {
                Some(watch) => {
                    let w1 = watch.clone();
                    let w2 = watch.clone();
                    (
                        Some(Arc::new(move || w1.running())),
                        Some(Arc::new(move |timeout| w2.wait_for_exit(timeout))),
                    )
                }
                None => (
                    (id.runner == irori_core::Runner::Launchers)
                        .then(|| game.install.as_ref().map(|i| i.install_path.clone()))
                        .flatten()
                        .filter(|p| !p.is_empty())
                        .map(crate::follow::folder_probe),
                    None,
                ),
            };
        let b = self.clone();
        let id = id.clone();
        self.spawn(async move {
            let _open = open;
            let status = match probe {
                Some(probe) => crate::follow::follow(&mut child, probe, wait).await,
                None => {
                    let status = child.wait().await.ok();
                    // A launcher that handed over: the game it started is
                    // the session.
                    if let Some(handoff) = handoff {
                        let h = handoff.clone();
                        let left = tokio::task::spawn_blocking(move || h.running())
                            .await
                            .unwrap_or(false);
                        if left {
                            append_log(
                                &log_file,
                                "\nThe started program exited and left the game running; following it.\n",
                            );
                            crate::follow::wait_while(handoff.probe()).await;
                        }
                    }
                    status
                }
            };
            if let Some(hidden) = hidden_gpu {
                let ended = tokio::task::spawn_blocking(move || hidden.end()).await;
                if let Ok(Err(e)) = ended {
                    tracing::warn!("hidden graphics card: {e:#}");
                    append_log(&log_file, &format!("\n{e:#}; Irori tries again at its next start.\n"));
                }
            }
            if let Some(bound) = bound {
                bound.abort();
                let _ = log_cap::cut_back(&log_file, header, log_cap::GAME_LOG_CAP);
            }
            if let Ok(Some(awake)) = awake.await {
                awake.release().await;
            }
            if discord.is_some() {
                b.presence.ended(&id);
            }
            let install_path = game
                .install_path()
                .map(|p| p.to_string_lossy().into_owned());
            // A sandbox ends with everything in it, its wineserver too.
            match crate::programs::prefix_wait(
                plan.track_wineserver && sandbox.is_none(),
                Self::target_platform(&game).needs_wine(),
                programs.as_ref().is_some_and(|p| p.running_in_prefix()),
                install_path.as_deref(),
            ) {
                crate::programs::PrefixWait::None => {}
                crate::programs::PrefixWait::Wineserver => {
                    let _ = irori_runtime::wait_prefix(&settings).await;
                }
                crate::programs::PrefixWait::Folder(folder) => {
                    crate::follow::wait_while(crate::follow::folder_probe(folder)).await;
                }
            }
            if let Some(programs) = programs {
                programs.end().await;
            }
            if let Some(script) = alongside {
                script.end().await;
            }
            b.stop_replay(&id).await;
            if let Some(stop) = live_achievements {
                stop.cancel();
            }
            // A backup under way finishes before the saves sync below.
            if let Some((stop, task)) = backups {
                stop.cancel();
                let _ = task.await;
            }
            b.finish_session(SessionEnd {
                id,
                game: Some(game),
                settings,
                started,
                started_at,
                exit: Some(status),
                mods,
                log_file,
            })
            .await;
        });
        Ok(())
    }

    /// Everything after a session ended: record it and its playtime, the
    /// store's after-exit hook, the after-launch script, the saves' upload
    /// and backup, taking the mods out, then [`Event::GameExited`].
    pub(crate) async fn finish_session(&self, end: SessionEnd) {
        let SessionEnd {
            id,
            game,
            settings,
            started,
            started_at,
            exit,
            mods,
            log_file,
        } = end;
        crate::running::forget(&id);
        // MangoHud's file for the session; the next launch writes another.
        irori_runtime::mangohud::remove_session(&id);
        let seconds = started.elapsed().as_secs();
        let stopped = self.running.lock().remove(&id).is_some_and(|r| r.stopping);
        // A session followed again after a restart has no exit status to
        // judge, and has run for longer than a failed start anyway.
        let status = exit.flatten();
        let crashed = exit.is_some() && failed_start(status, seconds, stopped);
        let exit_code = status.and_then(|s| s.code());
        self.troubleshoot
            .record_exit(&id, exit_code.filter(|_| crashed));
        self.statuses.clear(&id);
        {
            // Sync sees both or neither.
            let _playtime = self.sync.playtime_guard();
            let session = crate::sessions::Session {
                game: id.key(),
                started: started_at,
                seconds,
                crashed,
                exit_code: exit_code.filter(|_| crashed),
            };
            if let Err(e) = crate::sessions::append(&session) {
                tracing::warn!("recording the session of {id}: {e:#}");
            }
            // After the history, so screens redrawn for the new playtime
            // also count the new session.
            self.userdata.record_session(&id, seconds);
        }
        if let Some(store) = self.store(id.runner)
            && let Err(e) = store.after_exit(&id.app_name, seconds).await
        {
            tracing::warn!("after-exit hook of {id}: {e:#}");
        }
        let title = game
            .as_ref()
            .map_or_else(|| id.app_name.to_string(), |g| g.title.clone());
        if let Some(game) = &game {
            if !settings.after_launch_script_path.is_empty() {
                let _ = run_script(&settings.after_launch_script_path, game, &log_file, None).await;
            }
            if settings.auto_sync_saves && self.is_online() {
                self.upload_after_session(&id, game).await;
            }
        }
        // After the cloud upload, so Ludusavi copies the saves the
        // cloud now holds too.
        if settings.ludusavi_auto_backup {
            self.back_up_after_session(&id, &title).await;
        }
        // After the saves synced, which may live among the mods' files.
        if mods {
            self.restore_mods(&id, &title).await;
        }
        if self.is_online() {
            let (b, id, title) = (self.clone(), id.clone(), title.clone());
            tokio::spawn(async move { b.after_session_achievements(&id, &title).await });
        }
        self.bus.emit(Event::GameExited {
            id,
            seconds,
            crashed,
            exit_code,
        });
    }

    /// Plan the game's programs alongside, if it has any. Steam games reach
    /// Steam's Proton prefix through `protontricks-launch`.
    fn plan_programs(
        &self,
        id: &GameId,
        game: &GameInfo,
        settings: &irori_core::GameSettings,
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

    /// Queue an install of `id` with default options into the default install
    /// folder, as Big Picture and bulk installs do (no install sheet).
    pub async fn install_with_defaults(&self, id: &GameId) -> Result<()> {
        let game = self
            .game(id)
            .with_context(|| format!("{} is not in the library", id.app_name))?;
        if !id.runner.manages_installs() {
            return self
                .client_action(id, irori_core::ClientAction::Install)
                .await;
        }
        if let Some(launcher) = &game.third_party_managed_app {
            bail!("{} is installed through {launcher}", game.title);
        }
        let store = self
            .store(id.runner)
            .with_context(|| format!("{} is not available", id.runner.store_name()))?;
        let platform = game.default_platform();
        let info = store
            .install_info(
                &id.app_name,
                platform,
                &irori_core::InstallInfoQuery::default(),
            )
            .await
            .with_context(|| format!("Could not read the install options of {}", game.title))?;
        if let Some(launcher) = &info.third_party_managed_app {
            bail!("{} is installed through {launcher}", game.title);
        }
        let dir = irori_core::paths::expand_home(&self.settings.app().install_folder(id.runner));
        let request = irori_core::InstallRequest::with_defaults(&info, &dir, platform);
        self.enqueue_install(id.clone(), game.title.clone(), request, info.download_size);
        Ok(())
    }

    /// Stop a running game and everything in its prefix.
    pub async fn stop(&self, id: &GameId) -> Result<()> {
        let (pid, watch, handoff) = self
            .running
            .lock()
            .get_mut(id)
            .map(|r| {
                r.stopping = true;
                (Some(r.pid), r.watch.clone(), r.handoff.clone())
            })
            .unwrap_or_default();
        if let Some(pid) = pid {
            process::kill_group(pid, false);
        }
        stop_handoff(handoff.clone(), false).await;
        if let Some(watch) = &watch {
            let w = watch.clone();
            let _ = tokio::task::spawn_blocking(move || w.stop(false)).await;
        }
        if let Some(game) = self.game(id)
            && Self::target_platform(&game).needs_wine()
        {
            let app = self.settings.app();
            let _ = irori_runtime::kill_game_prefix(&app, &self.settings.game(id), &game).await;
        }
        if let Some(pid) = pid {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            if self.is_running(id) {
                process::kill_group(pid, true);
                stop_handoff(handoff, true).await;
            }
        }
        if let Some(watch) = watch {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            if self.is_running(id) {
                let _ = tokio::task::spawn_blocking(move || watch.stop(true)).await;
            }
        }
        Ok(())
    }

    pub(crate) async fn after_install(&self, id: &GameId) {
        let Some(game) = self.game(id) else { return };
        // Native Linux GOG builds expect the Steam "scout" runtime (via umu).
        if id.runner == irori_core::Runner::Gog
            && game.installed_platform() == Some(InstallPlatform::Linux)
            && self.settings.game(id).steam_runtime.is_none()
        {
            self.settings.set_game_value(
                id,
                "steamRuntime",
                Some(Value::String("umu-scout".into())),
            );
        }
        let app = self.settings.app();
        let targets = irori_extras::shortcuts::ShortcutTargets::from_settings(&app);
        if (targets.desktop || targets.app_menu || targets.steam)
            && let Err(e) = irori_extras::shortcuts::add(&game, &app, targets).await
        {
            tracing::warn!("adding shortcuts for {id}: {e:#}");
        }
    }

    pub async fn uninstall(&self, id: &GameId, args: RemoveArgs) -> Result<()> {
        Self::ensure_managed(id)?;
        // An added game whose program is gone is not installed, yet removing
        // it from the library must still work.
        let game = match id.runner {
            Runner::Sideload => self
                .game(id)
                .with_context(|| format!("{} is not in the library", id.app_name))?,
            _ => self.installed_game(id)?,
        };
        let store = self.store(id.runner).context("store not available")?;
        let _guard = self.statuses.guard(id, StatusKind::Uninstalling);
        let app = self.settings.app();
        let settings = self.settings.game(id);
        if args.remove_prefix && Self::target_platform(&game).needs_wine() {
            let prefix = irori_runtime::prefix_path(&app, &settings, &game);
            anyhow::ensure!(
                !prefix.join("cxbottle.conf").is_file(),
                "This CrossOver bottle may be shared by other games. Keep the prefix when uninstalling, and manage bottles in CrossOver."
            );
            anyhow::ensure!(
                !irori_runtime::prefix_is_shared(&app, &game, &prefix),
                "{} is shared by other games. Keep the prefix when uninstalling.",
                prefix.display()
            );
            let sharing = self.games_sharing_prefix(id, &prefix);
            anyhow::ensure!(
                sharing.is_empty(),
                "{} is also the prefix of {}. Keep the prefix when uninstalling.",
                prefix.display(),
                sharing.join(", ")
            );
        }
        store.uninstall(&id.app_name, args).await?;
        // The game is gone from its store now. Each clean-up step runs on its
        // own: a prefix that can't be deleted must not leave the shortcuts,
        // settings and library data of a game that no longer exists.
        let mut problems = Vec::new();
        if args.remove_prefix && Self::target_platform(&game).needs_wine() {
            let prefix = irori_runtime::prefix_path(&app, &settings, &game);
            match remove_prefix_dir(&prefix, &app).await {
                Ok(()) => self.settings.forget_prefix(id),
                Err(e) => problems.push(format!("{e:#}")),
            }
        }
        if let Err(e) = irori_extras::shortcuts::remove(&game, &app).await {
            problems.push(format!("{e:#}"));
        }
        if args.remove_settings {
            self.settings.remove_game(id);
        }
        self.userdata.forget(id);
        self.bus.emit(Event::LibraryChanged(id.runner));
        self.bus.notice(uninstalled_notice(&game.title, &problems));
        Ok(())
    }

    /// Move an installed game to another directory (`new_base/<folder>`).
    pub async fn move_install(&self, id: &GameId, new_base: PathBuf) -> Result<()> {
        if self.move_install_quietly(id, &new_base).await? {
            let title = self.game(id).map(|g| g.title.clone()).unwrap_or_default();
            let dest = new_base.display().to_string();
            self.bus.notice(
                Notice::new(NoticeLevel::Success, format!("{title} moved to {dest}")).keys(
                    "shell.notice.moved",
                    None,
                    &[("title", &title), ("path", &dest)],
                ),
            );
        }
        Ok(())
    }

    /// Move each of `ids` into the library folder `folder` (into its store's
    /// own folder there with `iroriInstallPerStore`), one game at a time, as
    /// [`Self::move_install`] does but without a notice per game: the caller
    /// says how it went. Games running or busy stay where they are; games
    /// there already count as neither moved nor failed.
    pub async fn move_installs(
        &self,
        ids: &[GameId],
        folder: &irori_core::settings::LibraryFolder,
    ) -> MoveReport {
        let mut report = MoveReport::default();
        for id in ids {
            let title = self
                .game(id)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| id.app_name.to_string());
            let base = irori_core::paths::expand_home(
                &self
                    .settings
                    .app()
                    .install_folder_in(&folder.path, id.runner),
            );
            let moved = if self.is_running(id) || self.statuses.is_busy(id) {
                Err(anyhow::anyhow!("{title} is running or busy"))
            } else {
                self.move_install_quietly(id, &base).await
            };
            match moved {
                Ok(true) => report.moved += 1,
                Ok(false) => {}
                Err(e) => report.failed.push((title, format!("{e:#}"))),
            }
        }
        report
    }

    /// Move one game; `false` when it was there already. Announces nothing
    /// but leftovers.
    async fn move_install_quietly(&self, id: &GameId, new_base: &Path) -> Result<bool> {
        Self::ensure_managed(id)?;
        let game = self.installed_game(id)?;
        let store = self.store(id.runner).context("store not available")?;
        let src = game.install_path().context("unknown install location")?;
        let folder = src.file_name().context("invalid install path")?.to_owned();
        let dst = new_base.join(folder);
        if dst == src {
            return Ok(false);
        }
        if dst.exists() {
            bail!("{} already exists", dst.display());
        }
        let _guard = self.statuses.guard(id, StatusKind::Moving);
        let statuses = self.statuses.clone();
        let pid = id.clone();
        let (s, d) = (src.clone(), dst.clone());
        let moved = self
            .spawn_blocking(move || move_dir(&s, &d, &|p| statuses.progress(&pid, p)))
            .await??;
        // Point the install at the complete copy before the original goes,
        // so no failure from here on leaves the game pointing at a half
        // deleted folder.
        store.set_install_path(&id.app_name, &dst).await?;
        if moved == Moved::Copied {
            let app = self.settings.app();
            let old = src.clone();
            let removed = self
                .spawn_blocking(move || {
                    irori_core::fs_guard::ensure_deletable(&old, &app)?;
                    std::fs::remove_dir_all(&old)
                        .with_context(|| format!("Could not delete {}", old.display()))
                })
                .await?;
            if let Err(e) = removed {
                tracing::warn!("removing the old copy of {id}: {e:#}");
                let old = src.display().to_string();
                self.bus.notice(
                    Notice::new(
                        NoticeLevel::Warning,
                        format!("The old copy of {} is still at {old}", game.title),
                    )
                    .message(format!("{e:#}"))
                    .keys(
                        "shell.notice.move_leftover",
                        None,
                        &[("title", &game.title), ("path", &old)],
                    ),
                );
            }
        }
        self.bus.emit(Event::LibraryChanged(id.runner));
        Ok(true)
    }

    pub async fn repair(&self, id: &GameId) -> Result<()> {
        Self::ensure_managed(id)?;
        let game = self.installed_game(id)?;
        let store = self.store(id.runner).context("store not available")?;
        let _guard = self.statuses.guard(id, StatusKind::Repairing);
        let ctx = self.op_context(id, CancellationToken::new());
        match store.repair(&id.app_name, ctx).await? {
            Outcome::Done => {
                self.bus.emit(Event::LibraryChanged(id.runner));
                self.bus.notice(
                    Notice::new(
                        NoticeLevel::Success,
                        format!("{} verified and repaired", game.title),
                    )
                    .keys(
                        "shell.notice.repaired",
                        None,
                        &[("title", &game.title)],
                    ),
                );
                Ok(())
            }
            Outcome::Abort => Ok(()),
            Outcome::Error(e) => bail!(e),
        }
    }

    pub async fn import(&self, id: &GameId, path: &Path, platform: InstallPlatform) -> Result<()> {
        Self::ensure_managed(id)?;
        let store = self.store(id.runner).context("store not available")?;
        let _guard = self.statuses.guard(id, StatusKind::Importing);
        store.import(&id.app_name, path, platform).await?;
        self.bus.emit(Event::LibraryChanged(id.runner));
        Ok(())
    }

    /// Resolve the save folder (settings, else the store default) and sync.
    pub async fn sync_saves(&self, id: &GameId, direction: SyncDirection) -> Result<String> {
        let _guard = self.statuses.guard(id, StatusKind::SyncingSaves);
        let saves = self.save_locations(id).await?;
        let store = self.store(id.runner).context("store not available")?;
        self.snapshot_saves(id, &saves, direction).await;
        let ctx = self.op_context(id, CancellationToken::new());
        store.sync_saves(&id.app_name, direction, &saves, ctx).await
    }

    /// Snapshot the saves before a sync that could replace them: every
    /// direction but a plain upload, which leaves this computer's saves as
    /// they are. A snapshot that can't be taken never stops the sync.
    async fn snapshot_saves(&self, id: &GameId, saves: &str, direction: SyncDirection) {
        let reason = match direction {
            SyncDirection::Upload => return,
            SyncDirection::Download => "download",
            SyncDirection::Auto => "auto",
            SyncDirection::ForceDownload => "force-download",
            SyncDirection::ForceUpload => "force-upload",
        };
        let keep = self.settings.app().save_snapshots;
        let (id, saves) = (id.clone(), saves.to_string());
        let taken = self
            .spawn_blocking(move || {
                crate::save_snapshots::take(&id, &saves, reason, keep)
                    .with_context(|| format!("snapshot of {id}'s saves"))
            })
            .await;
        match taken {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::warn!("{e:#}"),
            Err(e) => tracing::warn!("snapshot of saves: {e}"),
        }
    }

    /// The snapshots of a game's saves, newest first. Reads the disk.
    pub async fn save_snapshots(&self, id: &GameId) -> Vec<crate::save_snapshots::SaveSnapshot> {
        let id = id.clone();
        self.spawn_blocking(move || crate::save_snapshots::list(&id))
            .await
            .unwrap_or_default()
    }

    /// Put a snapshot of a game's saves back (see `save_snapshots`). Not
    /// while the game runs, which would write over them again.
    pub async fn restore_save_snapshot(&self, id: &GameId, snapshot: &str) -> Result<u64> {
        if self.running_games().contains(id) {
            bail!("Close the game before restoring its saves");
        }
        let keep = self.settings.app().save_snapshots;
        let (id, snapshot) = (id.clone(), snapshot.to_string());
        self.spawn_blocking(move || crate::save_snapshots::restore(&id, &snapshot, keep))
            .await?
    }

    /// Whether a forced upload of `id`'s saves would delete cloud saves: a
    /// save folder holds no files, and Epic and GOG then take the cloud
    /// copy away instead of replacing it. For the confirmation, which must
    /// say so. Resolves the default save folder like a sync.
    pub async fn forced_upload_deletes_cloud_saves(&self, id: &GameId) -> Result<bool> {
        self.save_locations(id).await?;
        let settings = self.settings.game(id);
        let dirs: Vec<PathBuf> = if settings.gog_saves.is_empty() {
            vec![irori_core::paths::expand_home(settings.saves_path.trim())]
        } else {
            settings
                .gog_saves
                .iter()
                .map(|l| irori_core::paths::expand_home(l.location.trim()))
                .collect()
        };
        Ok(tokio::task::spawn_blocking(move || dirs.iter().any(|d| !holds_files(d))).await?)
    }

    /// Sync like [`Self::sync_saves`], given up after [`SAVE_SYNC_TIMEOUT`].
    /// `stop` (a cancelled launch) stops it too.
    async fn sync_saves_limited(
        &self,
        id: &GameId,
        store: &irori_core::DynStore,
        direction: SyncDirection,
        saves: &str,
        stop: &CancellationToken,
    ) -> Result<String> {
        // A child, so giving up here never cancels the launch that waits.
        let cancel = stop.child_token();
        let ctx = self.op_context(id, cancel.clone());
        let sync = store.sync_saves(&id.app_name, direction, saves, ctx);
        match tokio::time::timeout(SAVE_SYNC_TIMEOUT, sync).await {
            Ok(result) => result,
            Err(_) => {
                cancel.cancel();
                bail!(
                    "The cloud didn't answer within {} minutes",
                    SAVE_SYNC_TIMEOUT.as_secs() / 60
                )
            }
        }
    }

    /// Upload the saves after a session, within [`SAVE_SYNC_TIMEOUT`]; a
    /// conflict or a failed upload is told with a notice, as the saves only
    /// reach the cloud when the user acts.
    async fn upload_after_session(&self, id: &GameId, game: &GameInfo) {
        let Some(store) = self.store(id.runner) else {
            return;
        };
        if !store.supports_cloud_saves() || !game.cloud_save_enabled {
            return;
        }
        let _guard = self.statuses.guard(id, StatusKind::SyncingSaves);
        let saves = match self.save_locations(id).await {
            Ok(saves) => saves,
            Err(e) => {
                tracing::warn!("post-exit save sync of {id}: {e:#}");
                return;
            }
        };
        let Err(e) = self
            .sync_saves_limited(
                id,
                &store,
                SyncDirection::Upload,
                &saves,
                &CancellationToken::new(),
            )
            .await
        else {
            return;
        };
        tracing::warn!("post-exit save sync of {id}: {e:#}");
        let message = if SaveConflict::of(&e).is_some() {
            "shell.notice.saves_conflict_message"
        } else {
            "shell.notice.saves_upload_failed_message"
        };
        self.bus.notice(
            Notice::new(
                NoticeLevel::Warning,
                format!("Saves of {} weren't uploaded", game.title),
            )
            .message(format!("{e:#}"))
            .keys(
                "shell.notice.saves_conflict",
                Some(message),
                &[("title", &game.title)],
            )
            .game(id.clone()),
        );
    }

    /// The game's save locations as its store takes them: the save folder
    /// (the settings', else the store's default, which is then kept), or
    /// GOG's named locations as `name=path` lines.
    async fn save_locations(&self, id: &GameId) -> Result<String> {
        let game = self.installed_game(id)?;
        let store = self.store(id.runner).context("store not available")?;
        if !store.supports_cloud_saves() || !game.cloud_save_enabled {
            bail!("{} has no cloud saves", game.title);
        }
        self.forget_stale_save_path(id);
        let mut settings = self.settings.game(id);
        if settings.saves_path.is_empty() && settings.gog_saves.is_empty() {
            let app = self.settings.app();
            let prefix = irori_runtime::prefix_path(&app, &settings, &game);
            let path = store.default_save_path(&id.app_name, Some(&prefix)).await?;
            self.settings
                .set_game_value(id, "savesPath", Some(Value::String(path.clone())));
            self.note_save_path_found(id);
            settings.saves_path = path;
        }
        Ok(if settings.gog_saves.is_empty() {
            settings.saves_path.clone()
        } else {
            settings
                .gog_saves
                .iter()
                .map(|l| format!("{}={}", l.name, l.location))
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// The prefix the game's saves would be in now, and whether Proton lays
    /// it out. Only works out paths; touches no files.
    fn save_prefix(&self, id: &GameId) -> Option<(String, bool)> {
        let game = self.game(id)?;
        let settings = self.settings.game(id);
        let app = self.settings.app();
        let prefix = irori_runtime::prefix_path(&app, &settings, &game);
        let wine = if settings.wine_version.is_set() {
            &settings.wine_version
        } else {
            &app.game.wine_version
        };
        Some((
            prefix.to_string_lossy().into_owned(),
            wine.kind == irori_core::WineKind::Proton,
        ))
    }

    /// Record that the game's `savesPath` is the store's default Irori just
    /// worked out for its current prefix, so a later change of prefix or
    /// Wine build works it out again instead of syncing the old prefix's
    /// folder. Settings only; call after writing `savesPath`.
    pub fn note_save_path_found(&self, id: &GameId) {
        let Some((prefix, proton)) = self.save_prefix(id) else {
            return;
        };
        let settings = self.settings.game(id);
        let found = irori_core::SavesPathFound {
            prefix,
            proton,
            path: settings.saves_path,
            gog_saves: settings.gog_saves,
        };
        self.settings
            .set_game_value(id, "iroriSavesPathFound", serde_json::to_value(found).ok());
    }

    /// Forget a `savesPath` Irori worked out for a prefix the game no longer
    /// uses (the user picked another prefix, or switched between Wine and
    /// Proton), so the next sync or the cloud-saves sheet finds the folder
    /// in the current one. A folder the user chose or typed is kept.
    /// Returns whether one was forgotten. Settings only.
    pub fn forget_stale_save_path(&self, id: &GameId) -> bool {
        let settings = self.settings.game(id);
        let Some(found) = settings.saves_path_found.as_ref() else {
            return false;
        };
        let Some((prefix, proton)) = self.save_prefix(id) else {
            return false;
        };
        if !found.is_stale(&settings.saves_path, &settings.gog_saves, &prefix, proton) {
            if !found.is_current(&settings.saves_path, &settings.gog_saves) {
                // Typed over since: the folders are the user's now.
                self.settings
                    .set_game_value(id, "iroriSavesPathFound", None);
            }
            return false;
        }
        tracing::info!("{id}: the prefix changed, so its save folder is found again");
        self.settings.set_game_value(id, "savesPath", None);
        self.settings.set_game_value(id, "gogSaves", None);
        self.settings
            .set_game_value(id, "iroriSavesPathFound", None);
        true
    }

    /// Run a Windows program (or `winecfg`, `regedit`…) in the game's prefix.
    pub async fn run_in_prefix(&self, id: &GameId, argv: Vec<String>) -> Result<ExecResult> {
        let game = self.game(id).context("unknown game")?;
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let target = Target {
            id,
            game: &game,
            platform: InstallPlatform::Windows,
        };
        let ctx = self.op_context(id, CancellationToken::new());
        irori_runtime::run_in_prefix(&app, &settings, target, argv, false, ctx).await
    }

    /// Install Rosetta 2 ([`irori_core::RosettaMissing`], from a launch) with
    /// Apple's `softwareupdate`, which accepts Apple's licence for it. Only
    /// after the user agreed in the dialog that says so.
    pub async fn install_rosetta(&self) -> Result<()> {
        irori_runtime::rosetta::install().await
    }

    /// Run a Windows installer and wait for it to finish: natively on Windows
    /// (falling back to UAC elevation via `ShellExecuteExW("runas")` when
    /// `ERROR_ELEVATION_REQUIRED = 740` is returned), or in the game's Wine
    /// prefix elsewhere.
    pub async fn run_installer_in_prefix(
        &self,
        id: &GameId,
        installer: &Path,
        cancel: CancellationToken,
    ) -> Result<ExecResult> {
        #[cfg(windows)]
        {
            let _game = self.game(id).context("unknown game")?;
            run_windows_installer(installer, cancel).await
        }
        #[cfg(not(windows))]
        {
            let game = self.game(id).context("unknown game")?;
            let app = self.settings.app();
            let settings = self.settings.game(id);
            let target = Target {
                id,
                game: &game,
                platform: InstallPlatform::Windows,
            };
            let argv = irori_runtime::windows_file::installer_command(installer);
            let ctx = self.op_context(id, cancel);
            irori_runtime::run_in_prefix(&app, &settings, target, argv, true, ctx).await
        }
    }

    /// Install the launcher a game starts through ([`irori_core::LauncherMissing`],
    /// from its launch) in the game's Wine prefix: download the vendor's
    /// installer, then run it there and wait while the user follows it.
    pub async fn install_launcher_for(
        &self,
        id: &GameId,
        missing: &irori_core::LauncherMissing,
        cancel: CancellationToken,
    ) -> Result<()> {
        let game = self.installed_game(id)?;
        if self.statuses.is_busy(id) {
            bail!("another operation is in progress");
        }
        let _guard = self.statuses.guard(id, StatusKind::Redist);
        let ctx = self.op_context(id, cancel);
        let file = missing
            .installer_url
            .rsplit('/')
            .next()
            .map(irori_core::paths::sanitize)
            .filter(|f| f.to_ascii_lowercase().ends_with(".exe"))
            .unwrap_or_else(|| "launcher-setup.exe".to_string());
        let installer = Paths::get()
            .store_cache_dir(irori_core::Runner::Launchers)
            .join("installers")
            .join(file);
        ctx.step.as_ref()("Downloading");
        irori_runtime::download::download(
            &missing.installer_url,
            &installer,
            &ctx.progress,
            &ctx.cancel,
        )
        .await
        .with_context(|| format!("Could not download the {} installer", missing.launcher))?;
        ctx.step.as_ref()("Installing");
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let target = Target {
            id,
            game: &game,
            platform: InstallPlatform::Windows,
        };
        let argv = vec![installer.to_string_lossy().into_owned()];
        let result = irori_runtime::run_in_prefix(&app, &settings, target, argv, true, ctx).await;
        let _ = tokio::fs::remove_file(&installer).await;
        result.with_context(|| format!("The {} installer failed", missing.launcher))?;
        anyhow::ensure!(
            tokio::fs::try_exists(&missing.program)
                .await
                .unwrap_or(false),
            "The installer closed before {} was installed",
            missing.launcher
        );
        Ok(())
    }

    pub async fn winetricks(&self, id: &GameId, verbs: Vec<String>) -> Result<ExecResult> {
        let game = self.game(id).context("unknown game")?;
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let _guard = self.statuses.guard(id, StatusKind::Winetricks);
        let target = Target {
            id,
            game: &game,
            platform: InstallPlatform::Windows,
        };
        let ctx = self.op_context(id, CancellationToken::new());
        irori_runtime::winetricks(&app, &settings, target, verbs, ctx)
            .await?
            .check()
    }

    /// Run protontricks on the Proton prefix Steam made for one of its games
    /// (Linux): its window when `verbs` is empty, else the verbs unattended.
    pub async fn protontricks(&self, id: &GameId, verbs: Vec<String>) -> Result<ExecResult> {
        anyhow::ensure!(cfg!(target_os = "linux"), "Protontricks runs on Linux only");
        let game = self.installed_game(id)?;
        anyhow::ensure!(
            id.runner == irori_core::Runner::Steam,
            "Protontricks works with Steam games. Use Winetricks for {}.",
            game.title
        );
        let install = game.install_path().context("unknown install location")?;
        let prefix = irori_runtime::protontricks::prefix_of(&install, &id.app_name)
            .context("unknown install location")?;
        if !tokio::fs::try_exists(&prefix).await.unwrap_or(false) {
            bail!(
                "Steam hasn't made a Proton prefix for {} yet. Play it once with Proton in Steam first.",
                game.title
            );
        }
        let steam_dir = irori_runtime::locations::steam_path(&self.settings.app());
        let _guard = self.statuses.guard(id, StatusKind::Winetricks);
        let ctx = self.op_context(id, CancellationToken::new());
        irori_runtime::protontricks::run(&steam_dir, &id.app_name, &verbs, &ctx)
            .await?
            .check()
    }

    /// Record that a game's files now live at `path` (files already moved).
    pub async fn set_install_path(&self, id: &GameId, path: &Path) -> Result<()> {
        Self::ensure_managed(id)?;
        let store = self.store(id.runner).context("store not available")?;
        store.set_install_path(&id.app_name, path).await?;
        self.bus.emit(Event::LibraryChanged(id.runner));
        Ok(())
    }

    /// Whether a game whose files are missing can be forgotten as installed
    /// ([`Backend::forget_install`]): store games Irori installs. An added
    /// game or a ROM has no install apart from its files; it is located again
    /// or removed from the library instead.
    pub fn can_forget_install(id: &GameId) -> bool {
        id.runner.manages_installs() && !matches!(id.runner, Runner::Sideload | Runner::Emulation)
    }

    /// Forget that a game is installed without touching any file, for an
    /// install whose files are gone. Its settings, prefix and library data
    /// stay, so installing it again picks them up.
    pub async fn forget_install(&self, id: &GameId) -> Result<()> {
        anyhow::ensure!(
            Self::can_forget_install(id),
            "Irori can only forget the installs of store games"
        );
        let game = self.installed_game(id)?;
        if self.is_running(id) {
            bail!("{} is running", game.title);
        }
        let store = self.store(id.runner).context("store not available")?;
        let _guard = self.statuses.guard(id, StatusKind::Uninstalling);
        store.forget_install(&id.app_name).await?;
        self.bus.emit(Event::LibraryChanged(id.runner));
        Ok(())
    }

    /// Path of the last session log of a game.
    pub fn game_log(&self, id: &GameId) -> PathBuf {
        Paths::get().game_log_file(id)
    }
}

fn write_log_header(
    path: &Path,
    game: &GameInfo,
    settings: &irori_core::GameSettings,
    sandbox: Option<irori_core::SandboxSettings>,
) -> Result<()> {
    if path == Path::new(irori_core::platform::null_device()) {
        return Ok(());
    }
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut header = format!(
        "Irori {} — {} ({})\nStarted: {}\n",
        env!("CARGO_PKG_VERSION"),
        game.title,
        game.id(),
        util::now_rfc3339()
    );
    if let Some(p) = game.install_path() {
        header.push_str(&format!("Install path: {}\n", p.display()));
    }
    if settings.wine_version.is_set() {
        header.push_str(&format!(
            "Wine: {} ({})\nPrefix: {}\n",
            settings.wine_version.name, settings.wine_version.bin, settings.wine_prefix
        ));
    }
    if let Some(sandbox) = sandbox {
        let mut blocked = Vec::new();
        if sandbox.no_network {
            blocked.push("the network");
        }
        if sandbox.no_home {
            blocked.push("the home folder and other drives");
        }
        header.push_str(&format!(
            "Sandbox: bubblewrap, without {}\n",
            blocked.join(" or ")
        ));
    }
    header.push_str(&format!("Settings: {}\n\n", loggable_settings(settings)));
    std::fs::write(path, header)?;
    Ok(())
}

/// The settings for a game log, which the user may share: variables that
/// look like secrets lose their value.
fn loggable_settings<T: serde::Serialize>(settings: &T) -> String {
    let mut value = serde_json::to_value(settings).unwrap_or_default();
    if let Some(vars) = value
        .get_mut("enviromentOptions")
        .and_then(|v| v.as_array_mut())
    {
        for var in vars {
            let secret = var
                .get("key")
                .and_then(|k| k.as_str())
                .is_some_and(process::is_secret_var);
            if secret {
                var["value"] = "***".into();
            }
        }
    }
    value.to_string()
}

pub(crate) fn append_log(path: &Path, text: &str) {
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = f.write_all(text.as_bytes());
    }
}

/// Run a before- or after-launch script and wait for it; `cancel` ends it
/// (with everything in its process group).
async fn run_script(
    script: &str,
    game: &GameInfo,
    log_file: &Path,
    cancel: Option<&CancellationToken>,
) -> Result<()> {
    let spec =
        process::program_command(Path::new(script)).envs(crate::programs::identity_env(game));
    let mut options = RunOptions::default().log_file(log_file);
    if let Some(cancel) = cancel {
        options = options.cancel(cancel.clone());
    }
    let res = process::run(&spec, options).await?;
    if !res.success() {
        tracing::warn!("script {script} exited with {:?}", res.code);
    }
    Ok(())
}

/// The notice after an uninstall: success, or a warning listing every
/// clean-up step that failed after the store removed the game.
fn uninstalled_notice(title: &str, problems: &[String]) -> Notice {
    if problems.is_empty() {
        return Notice::new(NoticeLevel::Success, format!("{title} uninstalled")).keys(
            "shell.notice.uninstalled",
            None,
            &[("title", title)],
        );
    }
    for problem in problems {
        tracing::warn!("cleaning up after uninstalling {title}: {problem}");
    }
    Notice::new(
        NoticeLevel::Warning,
        format!("{title} uninstalled, but not everything was cleaned up"),
    )
    .message(problems.join("\n"))
    .keys(
        "shell.notice.uninstalled_with_problems",
        None,
        &[("title", title)],
    )
}

/// The titles among `others` (title and prefix of each other installed
/// game) whose prefix is `prefix`, sorted and each once.
fn titles_in_prefix(others: impl Iterator<Item = (String, PathBuf)>, prefix: &Path) -> Vec<String> {
    let mut titles: Vec<String> = others
        .filter(|(_, theirs)| theirs == prefix)
        .map(|(title, _)| title)
        .collect();
    titles.sort_by_key(|t| t.to_lowercase());
    titles.dedup();
    titles
}

/// Delete a prefix after sanity checks: never the shared prefix root, a
/// protected folder, or a directory that is not actually a Wine prefix.
async fn remove_prefix_dir(prefix: &Path, app: &irori_core::AppSettings) -> Result<()> {
    anyhow::ensure!(
        !prefix.join("cxbottle.conf").is_file(),
        "Manage shared CrossOver bottles in CrossOver"
    );
    if !irori_runtime::is_prefix(prefix) {
        tracing::warn!("not deleting {}: not a Wine prefix", prefix.display());
        return Ok(());
    }
    irori_core::fs_guard::ensure_deletable(prefix, app)?;
    tokio::fs::remove_dir_all(prefix)
        .await
        .with_context(|| format!("Could not delete {}", prefix.display()))
}

/// How [`move_dir`] moved a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moved {
    /// Renamed in place: same filesystem, nothing left behind.
    Renamed,
    /// Copied to another filesystem; the source is still there for the
    /// caller to delete once the copy is in use.
    Copied,
}

/// Move a directory: rename it on the same filesystem, else copy it with
/// progress. A failed copy removes what it wrote and leaves the source as
/// it was. Any rename error other than crossing filesystems (files in use,
/// permissions) is reported rather than worked around with a copy.
fn move_dir(src: &Path, dst: &Path, progress: &dyn Fn(InstallProgress)) -> Result<Moved> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Could not create {}", parent.display()))?;
    }
    match std::fs::rename(src, dst) {
        Ok(()) => return Ok(Moved::Renamed),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {}
        Err(e) => {
            return Err(e)
                .with_context(|| format!("Could not move {} to {}", src.display(), dst.display()));
        }
    }
    copy_dir(src, dst, progress)?;
    Ok(Moved::Copied)
}

/// Copy `src` to `dst`, which must not exist yet, with progress. On failure
/// remove what was written; `src` is never touched.
fn copy_dir(src: &Path, dst: &Path, progress: &dyn Fn(InstallProgress)) -> Result<()> {
    let total = dir_size(src);
    if let Some(free) = free_space(dst)
        && free < total
    {
        bail!(
            "Not enough space: moving needs {} but only {} is free",
            util::format_bytes(total),
            util::format_bytes(free)
        );
    }
    let mut done = 0u64;
    let started = Instant::now();
    let copied = copy_tree(src, dst, &mut |n| {
        done += n;
        let secs = started.elapsed().as_secs_f64().max(0.001);
        let speed = (done as f64 / secs) as u64;
        progress(InstallProgress {
            percent: (total > 0).then(|| done as f32 * 100.0 / total as f32),
            bytes_done: Some(done),
            bytes_total: Some(total),
            eta_secs: (speed > 0).then(|| total.saturating_sub(done) / speed),
            disk_speed: Some(speed),
            ..Default::default()
        });
    });
    if let Err(e) = copied {
        // `dst` did not exist before the copy, so everything in it is ours.
        if let Err(cleanup) = std::fs::remove_dir_all(dst) {
            tracing::warn!("removing the partial copy {}: {cleanup}", dst.display());
        }
        return Err(e);
    }
    Ok(())
}

/// Free bytes on the filesystem that will hold `path`.
pub(crate) fn free_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|p| p.exists())?;
    fs4::available_space(existing).ok()
}

fn dir_size(path: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(path) else {
        return 0;
    };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

fn copy_tree(src: &Path, dst: &Path, on_bytes: &mut dyn FnMut(u64)) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_tree(&entry.path(), &to, on_bytes)?;
        } else if ty.is_symlink() {
            let target = std::fs::read_link(entry.path())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, &to)?;
            #[cfg(windows)]
            if entry.path().is_dir() {
                std::os::windows::fs::symlink_dir(target, &to)?;
            } else {
                std::os::windows::fs::symlink_file(target, &to)?;
            }
        } else {
            let n = std::fs::copy(entry.path(), &to)
                .with_context(|| format!("copying {}", entry.path().display()))?;
            on_bytes(n);
        }
    }
    Ok(())
}

/// Whether `dir` (a save folder) holds a file anywhere below it. A missing
/// folder holds none. Blocking.
fn holds_files(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| match e.file_type() {
        Ok(t) if t.is_dir() => holds_files(&e.path()),
        Ok(_) => true,
        Err(_) => false,
    })
}

#[cfg(test)]
mod platform_tests {
    use super::*;

    #[test]
    fn knows_save_folders_without_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!holds_files(&dir.path().join("missing")));
        std::fs::create_dir_all(dir.path().join("slot/empty")).unwrap();
        assert!(!holds_files(dir.path()), "folders alone are no saves");
        std::fs::write(dir.path().join("slot/1.sav"), "x").unwrap();
        assert!(holds_files(dir.path()));
    }

    #[test]
    fn moves_by_renaming_on_the_same_filesystem() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("Game"), dir.path().join("to/Game"));
        std::fs::create_dir_all(src.join("data")).unwrap();
        std::fs::write(src.join("data/save.dat"), "x").unwrap();
        assert_eq!(move_dir(&src, &dst, &|_| {}).unwrap(), Moved::Renamed);
        assert!(!src.exists());
        assert_eq!(std::fs::read(dst.join("data/save.dat")).unwrap(), b"x");
    }

    #[test]
    fn a_failed_move_leaves_the_source_whole() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("Game");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.bin"), "a").unwrap();
        // The destination's parent is a file, so the move cannot even start.
        let file = dir.path().join("a-file");
        std::fs::write(&file, "").unwrap();
        assert!(move_dir(&src, &file.join("Game"), &|_| {}).is_err());
        assert!(src.join("a.bin").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_copy_removes_what_it_wrote() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("Game"), dir.path().join("to/Game"));
        std::fs::create_dir_all(src.join("data")).unwrap();
        std::fs::write(src.join("data/a.bin"), "a").unwrap();
        let locked = src.join("data/z.bin");
        std::fs::write(&locked, "z").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&locked).is_ok() {
            return; // running as root: nothing is unreadable
        }
        assert!(copy_dir(&src, &dst, &|_| {}).is_err());
        assert!(!dst.exists(), "the partial copy is gone");
        assert!(src.join("data/a.bin").is_file(), "the source is untouched");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn a_prefix_other_games_play_in_names_them() {
        let others = vec![
            ("Hades".to_string(), PathBuf::from("/prefixes/shared")),
            ("celeste".to_string(), PathBuf::from("/prefixes/shared/")),
            ("Doom".to_string(), PathBuf::from("/prefixes/doom")),
            ("Hades".to_string(), PathBuf::from("/prefixes/shared")),
        ];
        assert_eq!(
            titles_in_prefix(others.clone().into_iter(), Path::new("/prefixes/shared")),
            ["celeste", "Hades"]
        );
        assert!(titles_in_prefix(others.into_iter(), Path::new("/prefixes/mine")).is_empty());
    }

    #[tokio::test]
    async fn uninstall_never_removes_shared_crossover_bottles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cxbottle.conf"), "[Bottle]").unwrap();
        std::fs::create_dir_all(dir.path().join("drive_c")).unwrap();
        let error = remove_prefix_dir(dir.path(), &irori_core::AppSettings::default())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("CrossOver"));
        assert!(dir.path().join("cxbottle.conf").exists());
    }
}

#[cfg(any(windows, test))]
const ERROR_ELEVATION_REQUIRED: i32 = 740;

#[cfg(any(windows, test))]
fn is_elevation_required(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .and_then(std::io::Error::raw_os_error)
            == Some(ERROR_ELEVATION_REQUIRED)
    })
}

#[cfg(any(windows, test))]
fn format_shell_execute_parameters(spec: &process::CommandSpec) -> String {
    let mut parts: Vec<String> = spec
        .args
        .iter()
        .map(|arg| {
            let s = arg.to_string_lossy();
            if s.is_empty() || s.contains([' ', '\t', '"']) {
                process::windows_arg(&s)
            } else {
                s.into_owned()
            }
        })
        .collect();
    parts.extend(
        spec.raw_args
            .iter()
            .map(|raw| raw.to_string_lossy().into_owned()),
    );
    parts.join(" ")
}

#[cfg(windows)]
pub(crate) async fn run_windows_command_spec(
    spec: &process::CommandSpec,
    cancel: CancellationToken,
) -> Result<ExecResult> {
    match process::run(spec, RunOptions::default().cancel(cancel.clone())).await {
        Ok(res) => Ok(res),
        Err(err) if is_elevation_required(&err) => run_elevated_windows(spec, cancel).await,
        Err(err) => Err(err),
    }
}

#[cfg(windows)]
async fn run_windows_installer(installer: &Path, cancel: CancellationToken) -> Result<ExecResult> {
    let argv = irori_runtime::windows_file::installer_command(installer);
    let Some((program, rest)) = argv.split_first() else {
        bail!("installer command is empty");
    };
    let mut spec = process::CommandSpec::new(program).args(rest);
    if let Some(dir) = installer.parent().filter(|p| !p.as_os_str().is_empty()) {
        spec = spec.cwd(dir);
    }
    run_windows_command_spec(&spec, cancel).await
}

#[cfg(windows)]
async fn run_elevated_windows(
    spec: &process::CommandSpec,
    cancel: CancellationToken,
) -> Result<ExecResult> {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_CANCELLED, GetLastError, HANDLE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, GetExitCodeProcess, INFINITE, SetEvent, TerminateProcess,
        WaitForMultipleObjects,
    };
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an open Win32 kernel handle owned exclusively here.
                unsafe { CloseHandle(self.0) };
            }
        }
    }
    // SAFETY: Win32 event and process handles can be signaled and waited on across threads.
    unsafe impl Send for OwnedHandle {}
    // SAFETY: `SetEvent` and `WaitForMultipleObjects` are thread-safe on the same kernel handle.
    unsafe impl Sync for OwnedHandle {}

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    if cancel.is_cancelled() {
        return Ok(ExecResult {
            aborted: true,
            ..Default::default()
        });
    }

    // SAFETY: null security attributes and unnamed manual-reset event are always valid.
    let raw_event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if raw_event.is_null() {
        return Err(anyhow::anyhow!(std::io::Error::last_os_error()))
            .context("Could not prepare cancellation handle for elevated installer");
    }
    let cancel_event = Arc::new(OwnedHandle(raw_event));
    let watcher_event = Arc::clone(&cancel_event);
    let watcher_cancel = cancel.clone();
    let cancel_watcher = tokio::spawn(async move {
        watcher_cancel.cancelled().await;
        // SAFETY: `watcher_event` keeps the event handle open for the lifetime of the task.
        unsafe { SetEvent(watcher_event.0) };
    });

    let program = spec.program.clone();
    let parameters = format_shell_execute_parameters(spec);
    let cwd = spec.cwd.clone();
    let wait_event = Arc::clone(&cancel_event);
    let result = tokio::task::spawn_blocking(move || -> Result<ExecResult> {
        if cancel.is_cancelled() {
            return Ok(ExecResult {
                aborted: true,
                ..Default::default()
            });
        }
        let verb = wide("runas");
        let file = wide(&program.to_string_lossy());
        let params_wide = (!parameters.is_empty()).then(|| wide(&parameters));
        let dir_wide = cwd.as_ref().map(|d| wide(&d.to_string_lossy()));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: verb.as_ptr(),
            lpFile: file.as_ptr(),
            lpParameters: params_wide.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            lpDirectory: dir_wide.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        // SAFETY: all wide string buffers are NUL-terminated and live until after the call.
        if unsafe { ShellExecuteExW(&mut info) } == 0 {
            // SAFETY: immediately reads the Win32 error from the failed `ShellExecuteExW` call.
            let error = unsafe { GetLastError() };
            if error == ERROR_CANCELLED {
                bail!("Windows' permission prompt was declined");
            }
            return Err(anyhow::anyhow!(std::io::Error::from_raw_os_error(
                error as i32
            )))
            .with_context(|| format!("failed to start elevated {}", program.display()));
        }
        if info.hProcess.is_null() {
            return Ok(ExecResult {
                code: Some(0),
                ..Default::default()
            });
        }
        let process_handle = OwnedHandle(info.hProcess);
        let handles = [process_handle.0, wait_event.0];
        // SAFETY: both handles are valid open kernel handles for the duration of the wait.
        let waited =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) };
        if waited == WAIT_OBJECT_0 {
            let mut exit_code = 0u32;
            // SAFETY: `process_handle` is a valid process handle and `exit_code` is a live local.
            let ok = unsafe { GetExitCodeProcess(process_handle.0, &mut exit_code) } != 0;
            Ok(ExecResult {
                code: ok.then_some(exit_code as i32),
                stdout: String::new(),
                stderr: String::new(),
                aborted: false,
            })
        } else if waited == WAIT_OBJECT_0 + 1 {
            // SAFETY: best-effort termination on cancellation; may fail if the elevated token denies it.
            let _ = unsafe { TerminateProcess(process_handle.0, 1) };
            Ok(ExecResult {
                code: None,
                stdout: String::new(),
                stderr: String::new(),
                aborted: true,
            })
        } else {
            Err(anyhow::anyhow!(std::io::Error::last_os_error()))
                .context("failed while waiting for elevated installer")
        }
    })
    .await
    .context("elevated installer task failed")?;

    cancel_watcher.abort();
    result
}

#[cfg(test)]
mod tests {
    use super::{
        ERROR_ELEVATION_REQUIRED, failed_start, format_shell_execute_parameters,
        is_elevation_required, launch_sandbox, launch_steam_runtime, propagate_env_remove,
    };
    use irori_core::process::CommandSpec;
    use irori_core::{InstallPlatform, Runner, SandboxSettings};
    use std::process::ExitStatus;

    #[test]
    fn the_default_steam_runtime_leaves_emulators_alone() {
        let sniper = || Some("umu-sniper".to_string());
        for runner in [Runner::Gog, Runner::Sideload, Runner::Legendary] {
            assert_eq!(launch_steam_runtime(runner, false, sniper()), sniper());
        }
        assert_eq!(
            launch_steam_runtime(Runner::Emulation, false, sniper()),
            None
        );
        // A ROM's own choice is kept as it is.
        assert_eq!(
            launch_steam_runtime(Runner::Emulation, true, sniper()),
            sniper()
        );
    }

    #[test]
    fn the_default_sandbox_holds_only_games_it_can() {
        let on = SandboxSettings {
            no_network: true,
            no_home: false,
        };
        let off = SandboxSettings::default();
        let linux = cfg!(target_os = "linux");
        let windows_game = launch_sandbox(Runner::Gog, InstallPlatform::Windows, false, on);
        assert_eq!(windows_game, if linux { on } else { off });
        // ROMs, launchers' games, Steam's and web apps keep starting.
        for runner in [Runner::Emulation, Runner::Launchers, Runner::Steam] {
            assert_eq!(
                launch_sandbox(runner, InstallPlatform::Windows, false, on),
                off
            );
        }
        assert_eq!(
            launch_sandbox(Runner::Sideload, InstallPlatform::Browser, false, on),
            off
        );
        // A game's own choice is kept as it is.
        assert_eq!(
            launch_sandbox(Runner::Emulation, InstallPlatform::Windows, true, on),
            on
        );
    }

    fn exit(code: i32) -> ExitStatus {
        #[cfg(unix)]
        {
            std::os::unix::process::ExitStatusExt::from_raw(code << 8)
        }
        #[cfg(windows)]
        {
            std::os::windows::process::ExitStatusExt::from_raw(code as u32)
        }
    }

    #[test]
    fn counts_only_unasked_quick_errors_as_failed_starts() {
        assert!(failed_start(Some(exit(1)), 2, false));
        assert!(failed_start(None, 30, false), "lost track of the process");
        assert!(!failed_start(Some(exit(0)), 1, false), "launchers exit 0");
        assert!(
            !failed_start(Some(exit(1)), 600, false),
            "played, then failed"
        );
        assert!(!failed_start(Some(exit(1)), 2, true), "the user stopped it");
        assert!(!failed_start(None, 2, true));
    }

    #[test]
    fn propagate_env_remove_appends_unique_keys_in_order() {
        let mut cmd = CommandSpec::new("/usr/bin/game").env_remove("MANGOHUD_CONFIG");
        propagate_env_remove(
            &mut cmd,
            &[
                "MANGOHUD_CONFIG".to_string(),
                "DISABLE_MANGOHUD".to_string(),
                "MTL_HUD_ALIGNMENT".to_string(),
                "DISABLE_MANGOHUD".to_string(),
            ],
        );
        assert_eq!(
            cmd.env_remove,
            vec!["MANGOHUD_CONFIG", "DISABLE_MANGOHUD", "MTL_HUD_ALIGNMENT"]
        );
    }

    #[test]
    fn detects_windows_elevation_required_error() {
        let err = anyhow::Error::new(std::io::Error::from_raw_os_error(ERROR_ELEVATION_REQUIRED))
            .context("failed to start setup.exe");
        assert!(is_elevation_required(&err));

        let other = anyhow::Error::new(std::io::Error::from_raw_os_error(2))
            .context("failed to start setup.exe");
        assert!(!is_elevation_required(&other));
        assert!(!is_elevation_required(&anyhow::anyhow!("plain error")));
    }

    #[test]
    fn formats_shell_execute_parameters_with_quoted_and_raw_args() {
        let spec = CommandSpec::new(r"C:\dl\setup.exe")
            .args(["/S", r"C:\My Folder\pkg.msi"])
            .raw_arg(r"/D=C:\Games\My Game");
        assert_eq!(
            format_shell_execute_parameters(&spec),
            r#"/S "C:\My Folder\pkg.msi" /D=C:\Games\My Game"#
        );

        let msi = CommandSpec::new("msiexec").args([
            "/i",
            r"C:\My Folder\game.msi",
            "/qn",
            "/norestart",
            r"INSTALLDIR=C:\Games\My Game",
            "",
        ]);
        assert_eq!(
            format_shell_execute_parameters(&msi),
            r#"/i "C:\My Folder\game.msi" /qn /norestart "INSTALLDIR=C:\Games\My Game" """#
        );
    }
}

//! Programs started alongside a game (`iroriLaunchPrograms`): trainers,
//! overlays, voice chat, scripts. [`plan`] turns the settings into commands;
//! [`Programs`] starts them before or after the game, writes what happens to
//! the game log, and at the end of the session (or of a launch that failed)
//! stops the ones that stop with it.
//!
//! Windows programs run with the game's own Wine or Proton build and prefix,
//! prepared for the game, so they see the same `C:` drive. Steam games run
//! in Steam's Proton prefix, which only `protontricks-launch` can reach.
//!
//! Under umu every `umu-run` starts a Steam runtime container of its own,
//! and a program in another container can't see the game's processes (a
//! trainer can't attach to it). So the game and the programs started with
//! it carry `UMU_CONTAINER_NSENTER=1`: the game's container then offers
//! Steam's launcher service, and the programs enter that container instead
//! of starting one. A program started before the game has no container to
//! enter yet, and the game doesn't enter the program's: a program that
//! exits would take the game's container down with it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use irori_core::{
    CancellationToken, CommandSpec, GameInfo, HostPlatform, LaunchEnvironment, WineKind,
};
use irori_core_io::process;
use irori_settings_schema::LaunchProgram;
use tokio::task::JoinHandle;

/// A program ready to start.
#[derive(Debug, Clone)]
pub(crate) struct Planned {
    pub label: String,
    pub spec: CommandSpec,
    /// After the game starts, or (`before_game`) how long the game waits
    /// for it.
    pub delay: Duration,
    pub stop_with_game: bool,
    pub in_prefix: bool,
    /// Started before the game.
    pub before_game: bool,
}

/// Why a program in the list doesn't start this time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Skip {
    /// No program is set.
    NoProgram,
    /// It should run in the game's prefix, but the game has none (a native
    /// game, or one another launcher runs).
    NoPrefix,
    /// A Steam game's Proton prefix needs `protontricks-launch`, which isn't
    /// installed, or Steam made no prefix for the game.
    SteamPrefix,
}

impl Skip {
    /// For the game log, which stays English.
    fn reason(self) -> &'static str {
        match self {
            Skip::NoProgram => "no program is set",
            Skip::NoPrefix => {
                "it runs in the game's Wine prefix, and this game doesn't run in one Irori prepares"
            }
            Skip::SteamPrefix => {
                "Steam's Proton prefix needs protontricks-launch, and either it isn't installed or Steam hasn't made a prefix for this game yet"
            }
        }
    }
}

/// What [`plan`] works from.
pub(crate) struct PlanInput<'a> {
    pub programs: &'a [LaunchProgram],
    /// What the runtime prepared for the game (its Wine layer, variables).
    pub environment: &'a LaunchEnvironment,
    pub host: HostPlatform,
    /// Variables naming the game (`IRORI_GAME_TITLE`, …).
    pub identity: BTreeMap<String, String>,
    /// For a Steam game with a Proton prefix: `protontricks-launch` and its
    /// arguments up to the program (`… --appid <id>`).
    pub steam_launch: Option<Vec<String>>,
}

/// Variable that sends a `umu-run` into the running Steam runtime container
/// of its prefix, and makes the container it starts offer that.
pub(crate) const UMU_NSENTER: &str = "UMU_CONTAINER_NSENTER";

/// Whether the game should run in a umu container that the programs started
/// with it can enter ([`UMU_NSENTER`] on the game too): it runs under umu
/// and one of them runs in its prefix. Costs the game a few seconds at start,
/// while umu looks for a container to enter first.
pub(crate) fn shares_container(
    programs: &[LaunchProgram],
    environment: &LaunchEnvironment,
    host: HostPlatform,
) -> bool {
    host != HostPlatform::Windows
        && environment.wine.as_ref().is_some_and(|w| w.uses_umu)
        && programs
            .iter()
            .any(|p| p.enabled && p.in_prefix && !p.start_before_game && !p.path.trim().is_empty())
}

/// The programs to start and the ones skipped, with why.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub start: Vec<Planned>,
    pub skipped: Vec<(String, Skip)>,
}

/// Commands for the enabled programs of a launch.
pub(crate) fn plan(input: &PlanInput<'_>) -> Plan {
    let mut out = Plan::default();
    for program in input.programs.iter().filter(|p| p.enabled) {
        let label = program.label();
        let path = program.path.trim();
        if path.is_empty() {
            out.skipped.push((label, Skip::NoProgram));
            continue;
        }
        // Windows runs Windows programs itself.
        let in_prefix = program.in_prefix && input.host != HostPlatform::Windows;
        // A program in the prefix is a Windows program and reads Windows
        // quoting, backslashes included.
        let args = if input.host == HostPlatform::Windows || in_prefix {
            process::split_windows_args(&program.args)
        } else {
            process::split_args(&program.args)
        };
        let file = irori_core::paths::expand_home(path);
        let spec = if !in_prefix {
            let mut spec = process::program_command(&file)
                .args(args)
                .envs(input.identity.clone());
            if let Some(wine) = &input.environment.wine {
                spec = spec.env("WINEPREFIX", wine.prefix.to_string_lossy().into_owned());
            }
            spec
        } else if let Some(wine) = &input.environment.wine {
            // `waitforexitandrun` would wait for the game to end first;
            // `run` joins the session the game started.
            let mut argv = vec![wine.bin.to_string_lossy().into_owned()];
            let mut env = input.environment.env.clone();
            irori_runtime::hud::launch_env::strip_hud_env_vars(&mut env);
            if wine.uses_umu {
                env.insert("PROTON_VERB".into(), "run".into());
                // Into the game's container; see the module's header.
                if !program.start_before_game {
                    env.insert(UMU_NSENTER.into(), "1".into());
                }
            } else if wine.kind == WineKind::Proton {
                argv.push("run".into());
            }
            argv.push(file.to_string_lossy().into_owned());
            argv.extend(args);
            CommandSpec::new(argv.remove(0)).args(argv).envs(env)
        } else if let Some(launch) = &input.steam_launch {
            let mut argv = launch.clone();
            argv.push(file.to_string_lossy().into_owned());
            argv.extend(args);
            CommandSpec::new(argv.remove(0))
                .args(argv)
                .envs(input.identity.clone())
        } else {
            let skip = if input.identity_is_steam() {
                Skip::SteamPrefix
            } else {
                Skip::NoPrefix
            };
            out.skipped.push((label, skip));
            continue;
        };
        let spec = match file
            .parent()
            .filter(|p| file.is_absolute() && !p.as_os_str().is_empty())
        {
            Some(dir) => spec.cwd(dir),
            None => spec,
        };
        out.start.push(Planned {
            label,
            spec,
            delay: Duration::from_secs(program.delay_seconds.min(LaunchProgram::MAX_DELAY).into()),
            stop_with_game: program.stop_with_game,
            in_prefix,
            before_game: program.start_before_game,
        });
    }
    out
}

/// The before-launch script, run alongside the game
/// (`iroriBeforeLaunchScriptAlongside`): started at once, with the variables
/// naming the game, and stopped when the session ends.
pub(crate) fn script_alongside(script: &str, game: &GameInfo) -> Plan {
    let spec = process::program_command(Path::new(script)).envs(identity_env(game));
    Plan {
        start: vec![Planned {
            label: "the script before launch".into(),
            spec,
            delay: Duration::ZERO,
            stop_with_game: true,
            in_prefix: false,
            before_game: false,
        }],
        skipped: Vec::new(),
    }
}

impl PlanInput<'_> {
    fn identity_is_steam(&self) -> bool {
        self.identity.get("IRORI_RUNNER").map(String::as_str) == Some("steam")
    }
}

/// Variables that name the game, for its scripts and programs.
pub(crate) fn identity_env(game: &GameInfo) -> BTreeMap<String, String> {
    let runner = game.runner().id().to_string();
    [
        ("IRORI_GAME_TITLE", game.title.clone()),
        ("IRORI_APP_NAME", game.app_name.to_string()),
        ("IRORI_RUNNER", runner.clone()),
        ("HEROIC_GAME_TITLE", game.title.clone()),
        ("HEROIC_APP_NAME", game.app_name.to_string()),
        ("HEROIC_APP_RUNNER", runner),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

/// How the end of a session waits for the game's prefix to empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PrefixWait {
    /// Not at all.
    None,
    /// Until the prefix's last process exits (`wineserver -w`).
    Wineserver,
    /// While a process runs from the game's folder. `wineserver -w` would
    /// also wait for the programs started alongside, which only stop once
    /// the session ends.
    Folder(String),
}

/// How to wait for a game whose launcher exits before it does
/// (`track_wineserver`), given whether programs started alongside still run
/// in its prefix.
pub(crate) fn prefix_wait(
    track_wineserver: bool,
    needs_wine: bool,
    prefix_programs_running: bool,
    install_path: Option<&str>,
) -> PrefixWait {
    if !track_wineserver || !needs_wine {
        return PrefixWait::None;
    }
    if !prefix_programs_running {
        return PrefixWait::Wineserver;
    }
    match install_path.filter(|p| !p.trim().is_empty()) {
        Some(path) => PrefixWait::Folder(path.to_string()),
        None => PrefixWait::None,
    }
}

/// Whether the end of a session stops a program that is still running.
pub(crate) fn stops_at_end(stop_with_game: bool) -> bool {
    stop_with_game
}

/// The programs of one session. Dropping it without [`Programs::end`] (a
/// launch that failed after they started) still stops the ones that stop
/// with the game.
pub(crate) struct Programs {
    /// Cancelled when the session ends: programs still waiting for their
    /// delay never start, and running ones that stop with the game stop.
    end: CancellationToken,
    /// Programs running in the game's prefix right now.
    in_prefix: Arc<AtomicUsize>,
    /// Tasks of programs that stop with the game, awaited at the end so
    /// they are gone before the after-launch script runs.
    stopping: Vec<JoinHandle<()>>,
    /// Planned programs not started yet.
    pending: Vec<Planned>,
    log_file: PathBuf,
}

impl Programs {
    /// Start every planned program at once (each after its delay; those
    /// without one before this returns) and log the skipped. Call from
    /// inside the backend runtime.
    pub(crate) fn start(plan: Plan, log_file: &Path) -> Self {
        let mut programs = Self::prepare(plan, log_file);
        programs.start_with_game();
        programs
    }

    /// Hold the planned programs without starting any, and log the skipped.
    pub(crate) fn prepare(plan: Plan, log_file: &Path) -> Self {
        for (label, skip) in &plan.skipped {
            append_log(
                log_file,
                &format!("Not starting {label}: {}\n", skip.reason()),
            );
        }
        Self {
            end: CancellationToken::new(),
            in_prefix: Arc::new(AtomicUsize::new(0)),
            stopping: Vec::new(),
            pending: plan.start,
            log_file: log_file.to_path_buf(),
        }
    }

    /// Start the programs that start before the game, in their order, each
    /// followed by its wait. Returns early when `cancel` fires (the launch
    /// was cancelled; dropping `self` then stops what started).
    pub(crate) async fn start_before(&mut self, cancel: &CancellationToken) {
        let (before, rest) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition::<Vec<_>, _>(|p| p.before_game);
        self.pending = rest;
        for planned in before {
            if cancel.is_cancelled() {
                return;
            }
            let started = launch(&planned, &self.log_file);
            let ran = started.is_some();
            let delay = planned.delay;
            let label = planned.label.clone();
            self.follow(planned, Some(started));
            if ran && !delay.is_zero() {
                append_log(
                    &self.log_file,
                    &format!(
                        "Waiting {} s for {label} before starting the game\n",
                        delay.as_secs()
                    ),
                );
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    _ = cancel.cancelled() => return,
                }
            }
        }
    }

    /// Start the programs that start with the game (each after its delay;
    /// those without one before this returns), and any not started yet.
    pub(crate) fn start_with_game(&mut self) {
        for planned in std::mem::take(&mut self.pending) {
            let started = (planned.before_game || planned.delay.is_zero())
                .then(|| launch(&planned, &self.log_file));
            self.follow(planned, started);
        }
    }

    fn follow(&mut self, planned: Planned, started: Option<Option<StartedProgram>>) {
        let stops = stops_at_end(planned.stop_with_game);
        let task = irori_core::task::spawn_erased(Box::pin(run(
            planned,
            self.log_file.clone(),
            self.end.clone(),
            self.in_prefix.clone(),
            started,
        )));
        if stops {
            self.stopping.push(task);
        }
    }

    /// Cancellation token that stops all `stop_with_game` programs and cancels
    /// pending delayed launches (triggered immediately on user Stop).
    pub(crate) fn cancel_token(&self) -> CancellationToken {
        self.end.clone()
    }

    /// Whether a program started alongside still runs in the game's prefix.
    pub(crate) fn running_in_prefix(&self) -> bool {
        self.in_prefix.load(Ordering::SeqCst) > 0
    }

    /// End the session: cancel the programs still waiting and stop the ones
    /// that stop with the game. Returns once they have exited.
    pub(crate) async fn end(mut self) {
        self.end.cancel();
        for task in std::mem::take(&mut self.stopping) {
            let _ = task.await;
        }
    }
}

impl Drop for Programs {
    fn drop(&mut self) {
        self.end.cancel();
    }
}

struct StartedProgram {
    child: tokio::process::Child,
    job: Option<process::ProcessJob>,
}

/// Start one program, writing to the game log what happened; `None` when it
/// could not start.
fn launch(planned: &Planned, log_file: &Path) -> Option<StartedProgram> {
    let label = &planned.label;
    append_log(log_file, &format!("Starting {label}: {}\n", planned.spec));
    match process::spawn(&planned.spec, Some(log_file)) {
        Ok(child) => {
            let job = process::ProcessJob::attach_child(&child);
            Some(StartedProgram { child, job })
        }
        Err(e) => {
            tracing::warn!("starting {label}: {e:#}");
            append_log(log_file, &format!("Could not start {label}: {e:#}\n"));
            None
        }
    }
}

/// Follow one program: `started` holds the program already started (`None`
/// inside when that failed); otherwise it starts after its delay.
async fn run(
    planned: Planned,
    log_file: PathBuf,
    end: CancellationToken,
    in_prefix: Arc<AtomicUsize>,
    started: Option<Option<StartedProgram>>,
) {
    let label = &planned.label;
    let launched = match started {
        Some(started) => started,
        None => {
            tokio::select! {
                _ = tokio::time::sleep(planned.delay) => {}
                _ = end.cancelled() => {
                    append_log(&log_file, &format!("Not starting {label}: the game ended first\n"));
                    return;
                }
            }
            launch(&planned, &log_file)
        }
    };
    let Some(StartedProgram { mut child, job }) = launched else {
        return;
    };
    if planned.in_prefix {
        in_prefix.fetch_add(1, Ordering::SeqCst);
    }
    let pid = child.id().unwrap_or_default();
    let when = if planned.before_game {
        "before"
    } else {
        "with"
    };
    tracing::info!("started {label} {when} the game (pid {pid})");
    let status = tokio::select! {
        status = child.wait() => status.ok(),
        _ = end.cancelled(), if planned.stop_with_game => {
            append_log(&log_file, &format!("Stopping {label}: the game ended\n"));
            process::terminate_with_job(&mut child, job.as_ref()).await;
            None
        }
    };
    if let Some(status) = status {
        let code = status
            .code()
            .map_or_else(|| "a signal".to_string(), |c| c.to_string());
        append_log(&log_file, &format!("{label} exited with {code}\n"));
        // If a `stop_with_game` launcher/wrapper exited while its spawned child
        // processes are still alive, wait with zero polling until the session
        // ends and then terminate the remaining process tree.
        if planned.stop_with_game {
            let job_check = job.clone();
            let has_survivors = irori_core::task::spawn_blocking(move || {
                job_check
                    .as_ref()
                    .is_some_and(process::ProcessJob::has_live_processes)
                    || (pid != 0 && process::has_live_descendants(pid))
            })
            .await
            .unwrap_or(false);
            if has_survivors {
                end.cancelled().await;
                append_log(&log_file, &format!("Stopping {label}: the game ended\n"));
                if let Some(job) = &job {
                    job.terminate_force();
                }
                if pid != 0
                    && let Err(err) = irori_core::task::spawn_blocking(move || {
                        process::kill_tree_force(&[pid], cfg!(unix), None);
                    })
                    .await
                {
                    tracing::debug!(pid, "stopping companion descendants failed: {err}");
                }
            }
        }
    }
    if planned.in_prefix {
        in_prefix.fetch_sub(1, Ordering::SeqCst);
    }
}

fn append_log(path: &Path, text: &str) {
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = f.write_all(text.as_bytes());
    }
}

#[cfg(test)]
mod tests;

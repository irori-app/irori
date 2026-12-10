//! Wine prefixes and the generic Wine/Proton command runner.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::log_cap;
use irori_core::process::{self, CancellationToken, CommandSpec, ExecResult, RunOptions};
use irori_core::{AppSettings, GameSettings, OpContext, WineInstallation, WineKind};

use crate::discovery;
use crate::env::{self, EnvMap, HostEnv, WineEnvInput};
use crate::locations;
use crate::runtimes::{self, RuntimeName};

/// The Wine layer resolved for one game: which build, which prefix, and
/// whether umu runs it.
#[derive(Debug, Clone)]
pub struct WineContext {
    /// The build (single quotes already removed from `bin`).
    pub wine: WineInstallation,
    pub prefix: PathBuf,
    pub uses_umu: bool,
    /// umu-run path (meaningful when `uses_umu`).
    pub umu: PathBuf,
}

impl WineContext {
    /// Build a context, normalising the binary path.
    pub fn new(mut wine: WineInstallation, prefix: PathBuf, uses_umu: bool, umu: PathBuf) -> Self {
        wine.bin = discovery::unquote(&wine.bin);
        Self {
            wine,
            prefix,
            uses_umu,
            umu,
        }
    }

    pub fn is_proton(&self) -> bool {
        self.wine.kind == WineKind::Proton
    }

    /// Program that runs Windows binaries: umu-run, the proton script or wine.
    pub fn runner_bin(&self) -> PathBuf {
        if self.uses_umu {
            self.umu.clone()
        } else {
            PathBuf::from(&self.wine.bin)
        }
    }

    /// The real Wine prefix (`<prefix>/pfx` for direct Proton, flat for UMU).
    pub fn wine_prefix_dir(&self) -> PathBuf {
        if self.is_proton() && !self.uses_umu {
            self.prefix.join("pfx")
        } else {
            self.prefix.clone()
        }
    }
}

/// A command to run inside a prefix.
#[derive(Debug, Clone)]
pub struct WineCommand {
    pub argv: Vec<String>,
    /// Proton verb (`run`, `waitforexitandrun`, `runinprefix`, …).
    pub verb: &'static str,
    /// Wait for the prefix's wineserver to exit afterwards (Wine builds).
    pub wait: bool,
    pub cwd: Option<PathBuf>,
    /// Base variables (lowest precedence).
    pub env: EnvMap,
    pub install_path: Option<PathBuf>,
    /// Identifier for `SteamGameId` (`heroic-<id>`).
    pub game_id: String,
    pub skip_prefix_check: bool,
    /// Unattended base-prefix creation; optional add-ons are installed per game.
    pub initialize_prefix: bool,
    /// Start the process and return immediately.
    pub detach: bool,
    /// Programs to run it through, outermost first (the sandbox).
    pub wrappers: Vec<Vec<String>>,
    /// Status step restored once prefix/runtime preparation finishes and the
    /// command itself starts.
    pub run_step: Option<&'static str>,
}

impl WineCommand {
    pub fn new<I, S>(argv: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            argv: argv.into_iter().map(Into::into).collect(),
            verb: "run",
            wait: false,
            cwd: None,
            env: EnvMap::new(),
            install_path: None,
            game_id: "0".into(),
            skip_prefix_check: false,
            initialize_prefix: false,
            detach: false,
            wrappers: Vec::new(),
            run_step: None,
        }
    }
}

/// Inputs for [`env::wine_env`] from a context and settings.
pub fn wine_env_for(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    game_id: &str,
    host: &HostEnv,
) -> EnvMap {
    let steam = locations::steam_client_install_path(app);
    let log_dir = locations::flatpak_home();
    let eac = runtimes::effective_runtime_dir(RuntimeName::EacRuntime);
    let be = runtimes::effective_runtime_dir(RuntimeName::BattlEyeRuntime);
    env::wine_env(&WineEnvInput {
        settings,
        wine: &wc.wine,
        prefix: &wc.prefix,
        game_id,
        steam_client_path: &steam,
        proton_log_dir: &log_dir,
        eac_runtime: &eac,
        battleye_runtime: &be,
        host,
    })
}

/// Files that must exist in an initialised prefix of this kind.
fn required_files(wc: &WineContext) -> &'static [&'static str] {
    match (wc.wine.kind, wc.uses_umu) {
        (WineKind::Proton, false) => &[
            "pfx.lock",
            "tracked_files",
            "version",
            "config_info",
            "pfx/dosdevices",
            "pfx/drive_c",
            "pfx/system.reg",
            "pfx/user.reg",
            "pfx/userdef.reg",
        ],
        _ => &[
            "dosdevices",
            "drive_c",
            "system.reg",
            "user.reg",
            "userdef.reg",
        ],
    }
}

/// Where a prefix keeps its Windows files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefixLayout {
    /// Nothing there yet: any build may create it.
    Empty,
    /// `drive_c` and the registry at the top: made by Wine, CrossOver, Game
    /// Porting Toolkit or umu. umu adds a `pfx` link to the prefix itself, so
    /// Proton run directly can use it too.
    Flat { pfx_link: bool },
    /// `drive_c` and the registry in a `pfx` folder: made by Proton run
    /// directly.
    Proton,
}

fn holds_windows(dir: &Path) -> bool {
    dir.join("drive_c").is_dir() || dir.join("system.reg").is_file()
}

/// How the prefix at `prefix` is laid out, read from its files.
pub fn prefix_layout(prefix: &Path) -> PrefixLayout {
    let pfx = prefix.join("pfx");
    let linked = std::fs::symlink_metadata(&pfx).is_ok_and(|m| m.file_type().is_symlink());
    let to_self = linked
        && matches!(
            (pfx.canonicalize(), prefix.canonicalize()),
            (Ok(a), Ok(b)) if a == b
        );
    if !linked && pfx.is_dir() && holds_windows(&pfx) {
        PrefixLayout::Proton
    } else if holds_windows(prefix) {
        PrefixLayout::Flat { pfx_link: to_self }
    } else {
        PrefixLayout::Empty
    }
}

/// Refuse to start `wc`'s build in a prefix laid out for another kind of
/// runner. Proton run directly keeps its files in `pfx/`, so started in a
/// prefix Wine made it would create a second, empty prefix inside it (and
/// the game's files would seem gone); Wine started in Proton's prefix would
/// create one beside `pfx/`. Neither writes anything once refused.
pub fn check_layout(wc: &WineContext) -> Result<()> {
    if wc.wine.kind == WineKind::Crossover {
        return Ok(());
    }
    let layout = prefix_layout(&wc.prefix);
    let direct_proton = wc.is_proton() && !wc.uses_umu;
    match layout {
        PrefixLayout::Flat { pfx_link: false } if direct_proton => bail!(
            "The prefix at {} was made by Wine or umu and keeps its files at its top, but {} \
             runs Proton directly, which keeps them in a pfx folder. Turn umu on for this \
             game, choose a Wine build, or choose another prefix.",
            wc.prefix.display(),
            wc.wine.name
        ),
        PrefixLayout::Proton if !direct_proton => bail!(
            "The prefix at {} was made by Proton run directly and keeps its files in its pfx \
             folder, but {} uses them at the prefix's top. Choose a Proton build with umu \
             turned off, or choose another prefix.",
            wc.prefix.display(),
            wc.wine.name
        ),
        _ => Ok(()),
    }
}

const BOOTSTRAP_MARKER: &str = ".irori-prefix-incomplete";

/// Whether the prefix looks complete for this build.
pub fn prefix_complete(wc: &WineContext) -> bool {
    wc.prefix.is_dir()
        && !wc.prefix.join(BOOTSTRAP_MARKER).exists()
        && required_files(wc)
            .iter()
            .all(|f| wc.prefix.join(f).exists())
}

/// Validate the Wine build, ensure the prefix exists when required, and build
/// the full [`CommandSpec`] ready to spawn or run.
pub async fn prepare_wine_spec(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    cmd: &WineCommand,
    ctx: &OpContext,
) -> Result<CommandSpec> {
    if !discovery::is_valid(&wc.wine) {
        bail!(
            "The Wine version \"{}\" was not found at {}",
            wc.wine.name,
            wc.wine.bin
        );
    }
    check_layout(wc)?;
    if !cmd.skip_prefix_check && wc.wine.kind != WineKind::Crossover && !prefix_complete(wc) {
        tracing::warn!(
            "prefix {} is incomplete; initialising it",
            wc.prefix.display()
        );
        if !wc.uses_umu {
            tokio::fs::create_dir_all(&wc.prefix)
                .await
                .with_context(|| format!("creating {}", wc.prefix.display()))?;
        }
        let created = Box::pin(verify_prefix(app, settings, wc, ctx)).await?;
        if created
            && let Err(e) = Box::pin(crate::tools::apply_configured_prefix_profile(
                app,
                settings,
                wc,
                &cmd.game_id,
                ctx,
            ))
            .await
        {
            if crate::is_cancelled(&e) {
                return Err(e);
            }
            tracing::warn!("applying prefix profile: {e:#}");
        }
    }
    Ok(wine_spec(app, settings, wc, cmd, &HostEnv::current()).wrapped(&cmd.wrappers))
}

/// Run a command in the prefix (Heroic's `runWineCommand`).
///
/// Environment: `cmd.env` < generic variables < Wine variables <
/// `PROTON_VERB`. umu runs the command when enabled; Proton without umu gets
/// the verb as its first argument. Unlike Heroic, a spawn failure is
/// returned as an error instead of hanging.
pub async fn run_wine(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    cmd: WineCommand,
    ctx: &OpContext,
) -> Result<ExecResult> {
    let spec = prepare_wine_spec(app, settings, wc, &cmd, ctx).await?;
    if let Some(step) = cmd.run_step {
        (ctx.step)(step);
        (ctx.progress)(irori_core::InstallProgress::default());
    }
    if cmd.detach {
        let keep = ctx
            .log_file
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map_or(0, |m| m.len());
        let mut child = process::spawn(&spec, ctx.log_file.as_deref())?;
        // A program left running in the prefix writes its own output, like a
        // game; keep its log bounded the same way.
        let bound = ctx.log_file.clone().map(|log| {
            irori_core::task::spawn(log_cap::bound_log(log, keep, log_cap::OPERATION_LOG_CAP))
        });
        irori_core::task::spawn(async move {
            let _ = child.wait().await;
            if let Some(bound) = bound {
                bound.abort();
            }
        });
        return Ok(ExecResult {
            code: Some(0),
            ..Default::default()
        });
    }
    let mut opts = RunOptions::default().cancel(ctx.cancel.clone());
    if let Some(log) = &ctx.log_file {
        opts = opts.log_file(log);
    }
    let res = process::run(&spec, opts).await?;
    if cmd.wait {
        if res.aborted {
            let (_, real_prefix) = server_for(&wc.wine, &wc.prefix);
            if real_prefix.is_dir()
                && let Err(err) = kill(&wc.wine, &wc.prefix).await
            {
                tracing::debug!("wineserver -k after abort: {err:#}");
            }
        } else {
            wait_wineserver(wc, &spec.env, ctx.cancel.clone()).await;
        }
    }
    Ok(res)
}

/// The full command line (program, args, env, cwd) for a Wine command.
pub fn wine_spec(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    cmd: &WineCommand,
    host: &HostEnv,
) -> CommandSpec {
    let mut vars = cmd.env.clone();
    env::layer(
        &mut vars,
        env::generic_env(settings, cmd.install_path.as_deref(), None, host),
    );
    env::layer(
        &mut vars,
        wine_env_for(app, settings, wc, &cmd.game_id, host),
    );
    if cmd.initialize_prefix && cfg!(target_os = "macos") {
        let value = bootstrap_overrides(
            vars.get("WINEDLLOVERRIDES")
                .map(String::as_str)
                .unwrap_or(""),
        );
        vars.insert("WINEDLLOVERRIDES".into(), value);
    }
    if wc.is_proton() {
        vars.insert("PROTON_VERB".into(), cmd.verb.into());
    }
    if wc.uses_umu {
        vars.entry("GAMEID".into())
            .or_insert_with(|| "umu-0".into());
    }
    let mut args: Vec<String> = Vec::new();
    if wc.is_proton() && !wc.uses_umu {
        args.push(cmd.verb.to_string());
    }
    args.extend(cmd.argv.iter().cloned());
    let mut spec = CommandSpec::new(wc.runner_bin()).args(args).envs(vars);
    if let Some(dir) = &cmd.cwd {
        spec = spec.cwd(dir);
    }
    spec
}

/// Wine's optional Mono/Gecko downloader is interactive and some older builds
/// point at stale download endpoints. Disable those DLLs only for initial
/// wineboot, without persisting overrides or weakening add-on checksum checks.
fn bootstrap_overrides(existing: &str) -> String {
    let mut parts = Vec::new();
    for entry in existing.split(';').filter(|s| !s.trim().is_empty()) {
        let Some((names, order)) = entry.split_once('=') else {
            parts.push(entry.to_owned());
            continue;
        };
        let names: Vec<_> = names
            .split(',')
            .filter(|name| {
                let name = name.trim().to_ascii_lowercase();
                !matches!(name.trim_end_matches(".dll"), "mscoree" | "mshtml")
            })
            .collect();
        if !names.is_empty() {
            parts.push(format!("{}={order}", names.join(",")));
        }
    }
    parts.push("mscoree,mshtml=d".into());
    parts.join(";")
}

/// Wait for the prefix's wineserver (Wine builds only; Proton manages its
/// own). Cancels cleanly when `cancel` fires.
async fn wait_wineserver(wc: &WineContext, env: &EnvMap, cancel: CancellationToken) {
    if wc.wine.kind == WineKind::Proton {
        return;
    }
    let Some(server) = wc.wine.wineserver.as_deref().filter(|s| !s.is_empty()) else {
        return;
    };
    let spec = CommandSpec::new(server).arg("--wait").envs(env.clone());
    if let Err(e) = process::run(&spec, RunOptions::default().cancel(cancel)).await {
        tracing::debug!("wineserver --wait: {e:#}");
    }
}

/// Create the prefix when it does not exist yet (Heroic's
/// `verifyWinePrefix`): `umu-run createprefix`, `proton run wineboot --init`
/// or `wine wineboot --init`. Returns whether a prefix was created.
///
/// Heroic runs `wineboot --init` on every launch; Wine and Proton already
/// upgrade an existing prefix themselves when the build changes, so Irori
/// only runs it when the prefix's registry is missing.
pub async fn verify_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    ctx: &OpContext,
) -> Result<bool> {
    if !discovery::is_valid(&wc.wine) || wc.wine.kind == WineKind::Crossover {
        return Ok(false);
    }
    check_layout(wc)?;
    if !wc.prefix.exists() && !wc.uses_umu {
        tokio::fs::create_dir_all(&wc.prefix)
            .await
            .with_context(|| format!("creating {}", wc.prefix.display()))?;
    }
    if prefix_complete(wc) {
        return Ok(false);
    }
    if cfg!(target_os = "macos")
        && let Err(e) = crate::sikarugir::ensure_for_wine(&wc.wine, ctx).await
    {
        if e.downcast_ref::<crate::download::Cancelled>().is_some() {
            return Err(e);
        }
        tracing::warn!("Could not fetch Sikarugir support libraries before wineboot: {e:#}");
    }
    let marker = wc.prefix.join(BOOTSTRAP_MARKER);
    tokio::fs::create_dir_all(&wc.prefix).await?;
    tokio::fs::write(&marker, b"initializing").await?;
    (ctx.step)("Creating Wine prefix");
    (ctx.progress)(irori_core::InstallProgress::default());
    let argv: Vec<&str> = if wc.uses_umu {
        vec!["createprefix"]
    } else {
        vec!["wineboot", "--init"]
    };
    let mut cmd = WineCommand::new(argv);
    cmd.wait = true;
    cmd.skip_prefix_check = true;
    cmd.initialize_prefix = true;
    let res = run_wine(app, settings, wc, cmd, ctx)
        .await
        .context("Unable to create Wineprefix")?;
    if res.aborted {
        return Err(crate::download::Cancelled.into());
    }
    let missing: Vec<&str> = required_files(wc)
        .iter()
        .copied()
        .filter(|f| !wc.prefix.join(f).exists())
        .collect();
    // `umu-run createprefix` has Proton start an empty program once the
    // prefix exists, so it always exits 1; only its files tell the outcome.
    let exit_failed = !res.success() && !wc.uses_umu;
    if exit_failed || !missing.is_empty() {
        bail!(
            "Unable to create Wineprefix at {}: {}",
            wc.prefix.display(),
            prefix_failure(wc, &res, &missing)
        );
    }
    tokio::fs::remove_file(&marker)
        .await
        .context("Could not finish prefix initialization")?;
    tracing::info!("Created Wineprefix at {}", wc.prefix.display());
    Ok(true)
}

/// Why prefix creation failed, for the user: Wine's exit code or the files it
/// didn't create, then its last line of output that isn't a `fixme:` notice.
/// Wine prints those on every start (`loader_init` asks for bug reports with
/// the exact version), so the raw last line often says nothing.
fn prefix_failure(wc: &WineContext, res: &ExecResult, missing: &[&str]) -> String {
    let wine = if wc.wine.name.is_empty() {
        "Wine"
    } else {
        wc.wine.name.as_str()
    };
    let mut reason = match res.code {
        Some(0) => format!(
            "{wine} finished, but the prefix is missing {}",
            missing.join(", ")
        ),
        Some(code) => format!("{wine} exited with code {code}"),
        None => format!("{wine} was stopped before it finished"),
    };
    let detail = res
        .stderr
        .lines()
        .rev()
        .chain(res.stdout.lines().rev())
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.contains(":fixme:"));
    if let Some(detail) = detail {
        reason.push_str(&format!(" ({detail})"));
    }
    reason
}

/// Record `app_name` in `<prefix>/installed_games`. Returns true when the
/// game was not listed yet (first launch in this prefix).
/// Whether `app_name` has already been registered in `prefix` (local file check).
pub async fn is_game_registered(prefix: &Path, app_name: &str) -> bool {
    let file = prefix.join("installed_games");
    let games: Vec<String> = match tokio::fs::read(&file).await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => return false,
    };
    games.iter().any(|g| g == app_name)
}

pub async fn register_game(prefix: &Path, app_name: &str) -> Result<bool> {
    let file = prefix.join("installed_games");
    let mut games: Vec<String> = match tokio::fs::read(&file).await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    if games.iter().any(|g| g == app_name) {
        return Ok(false);
    }
    games.push(app_name.to_string());
    tokio::fs::create_dir_all(prefix).await?;
    tokio::fs::write(&file, serde_json::to_vec(&games)?)
        .await
        .with_context(|| format!("writing {}", file.display()))?;
    Ok(true)
}

/// The Wine binaries inside a Proton build (`files/` for GE and Experimental,
/// `dist/` for old Valve builds).
pub fn wine_inside_proton(proton: &WineInstallation) -> Option<WineInstallation> {
    let dir = Path::new(&proton.bin).parent()?;
    ["files", "dist"].iter().find_map(|d| {
        let bin = dir.join(d).join("bin/wine");
        bin.is_file().then(|| {
            let server = dir.join(d).join("bin/wineserver");
            WineInstallation {
                bin: bin.to_string_lossy().into_owned(),
                name: proton.name.clone(),
                kind: WineKind::Wine,
                lib: None,
                lib32: None,
                wineserver: server
                    .is_file()
                    .then(|| server.to_string_lossy().into_owned()),
            }
        })
    })
}

/// Heroic's `getWineFromProton`: for Proton without umu, the inner Wine and
/// `<prefix>/pfx`; otherwise the inputs unchanged.
pub fn wine_from_proton(wc: &WineContext) -> (WineInstallation, PathBuf) {
    if !wc.is_proton() || wc.uses_umu {
        return (wc.wine.clone(), wc.prefix.clone());
    }
    match wine_inside_proton(&wc.wine) {
        Some(w) => (w, wc.prefix.join("pfx")),
        None => {
            tracing::warn!(
                "Proton {} has an abnormal structure; no inner Wine found",
                wc.wine.name
            );
            (wc.wine.clone(), wc.prefix.clone())
        }
    }
}

/// The wineserver and real prefix to address processes of `prefix`.
pub(crate) fn server_for(wine: &WineInstallation, prefix: &Path) -> (Option<PathBuf>, PathBuf) {
    match wine.kind {
        WineKind::Proton => {
            let server = wine_inside_proton(wine)
                .and_then(|w| w.wineserver)
                .map(PathBuf::from);
            (server, prefix.join("pfx"))
        }
        _ => {
            let server = wine
                .wineserver
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .or_else(|| discovery::wineserver_for(Path::new(&discovery::unquote(&wine.bin))))
                .or_else(|| which::which("wineserver").ok());
            (server, prefix.to_path_buf())
        }
    }
}

pub(super) fn server_command(
    server: PathBuf,
    wine: &WineInstallation,
    prefix: &Path,
) -> CommandSpec {
    let mut spec = if wine.kind == WineKind::Crossover {
        let mut s = CommandSpec::new(server).env(
            "CX_BOTTLE",
            prefix.file_name().unwrap_or_default().to_string_lossy(),
        );
        if let Some(bottles) = prefix.parent()
            && !bottles.as_os_str().is_empty()
        {
            s = s.env("CX_BOTTLE_PATH", bottles.to_string_lossy());
        }
        s
    } else {
        CommandSpec::new(server).env("WINEPREFIX", prefix.to_string_lossy())
    };
    if cfg!(target_os = "macos") {
        let fw = crate::sikarugir::cached_frameworks();
        let host = std::env::var("DYLD_FALLBACK_LIBRARY_PATH").ok();
        if let Some(v) =
            crate::sikarugir::dyld_fallback_library_path(wine, fw.as_deref(), host.as_deref())
        {
            spec = spec.env("DYLD_FALLBACK_LIBRARY_PATH", v);
        }
    }
    spec
}

/// Kill every process of a prefix (`wineserver -k`).
pub async fn kill(wine: &WineInstallation, prefix: &Path) -> Result<()> {
    let (server, real_prefix) = server_for(wine, prefix);
    let Some(server) = server else {
        bail!("no wineserver found for {}", wine.name);
    };
    let spec = server_command(server, wine, &real_prefix).arg("-k");
    match discovery::run_with_timeout(&spec, Duration::from_secs(20)).await {
        Some(_) => Ok(()),
        None => bail!("wineserver -k did not finish"),
    }
}

/// Outcome of waiting for a Wine prefix's `wineserver` to drain within a timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefixWaitOutcome {
    /// `wineserver -w` exited cleanly (or the prefix directory does not exist).
    Idle,
    /// `wineserver -w` did not finish before the timeout and was terminated.
    TimedOut,
    /// No `wineserver` binary was found for this Wine build.
    NoServer,
}

/// Wait until every process of a prefix exited (`wineserver -w`).
pub async fn wait(wine: &WineInstallation, prefix: &Path) -> Result<()> {
    let (server, real_prefix) = server_for(wine, prefix);
    let Some(server) = server else {
        return Ok(());
    };
    if !real_prefix.is_dir() {
        return Ok(());
    }
    let spec = server_command(server, wine, &real_prefix).arg("-w");
    process::run(&spec, RunOptions::default()).await?;
    Ok(())
}

/// Result of creating and initializing a Wine prefix ahead of launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedPrefix {
    /// Top-level prefix directory (the path stored in `winePrefix`).
    pub prefix: PathBuf,
    /// Real `drive_c` directory inside the prefix (`<prefix>/drive_c` or
    /// `<prefix>/pfx/drive_c`).
    pub drive_c: PathBuf,
    /// Ready-to-use game directory at `<drive_c>/Games/<sanitized_title>`.
    pub games_dir: PathBuf,
    /// Whether Wine/Proton initialized a fresh prefix (`false` if an existing
    /// complete prefix was reused).
    pub newly_initialized: bool,
}

/// Expand `~` and validate that `raw` is an absolute Wine prefix path with
/// no parent-directory (`..`) traversal segments.
pub fn validate_prefix_path(raw: &str) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Choose a Wine prefix folder.");
    }
    let expanded = irori_core::paths::expand_home(trimmed);
    validate_resolved_prefix_path(&expanded)?;
    Ok(expanded)
}

/// Validate an already-resolved prefix path (absolute, no `..` segments).
pub fn validate_resolved_prefix_path(path: &Path) -> Result<()> {
    if !path.is_absolute() {
        bail!(
            "Wine prefix path must be an absolute path: {}",
            path.display()
        );
    }
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        bail!(
            "Wine prefix path cannot contain parent traversal (..): {}",
            path.display()
        );
    }
    Ok(())
}

/// Validate and sanitize `title` into a single safe folder segment for
/// `<drive_c>/Games/<sanitized_title>`. Rejects empty titles and path
/// traversal segments such as `..`.
pub fn sanitized_game_folder_name(title: &str) -> Result<String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        bail!("Enter a title first so Irori can name the Wine prefix.");
    }
    if trimmed == "."
        || trimmed
            .split(['/', '\\'])
            .any(|segment| segment.trim() == "..")
    {
        bail!("Title cannot contain path traversal segments.");
    }
    let clean = irori_core::paths::sanitize(trimmed);
    let mut comps = Path::new(&clean).components();
    let single_normal =
        matches!(comps.next(), Some(std::path::Component::Normal(_))) && comps.next().is_none();
    if !single_normal {
        bail!("Title must form a valid folder name.");
    }
    Ok(clean)
}

/// Ensure `<wine_prefix_dir>/drive_c/Games/<sanitized_title>` exists and
/// return `(drive_c, games_dir)`.
pub async fn ensure_prefix_games_dir(
    wine_prefix_dir: &Path,
    title: &str,
) -> Result<(PathBuf, PathBuf)> {
    validate_resolved_prefix_path(wine_prefix_dir)?;
    let folder = sanitized_game_folder_name(title)?;
    let drive_c = wine_prefix_dir.join("drive_c");
    let games_dir = drive_c.join("Games").join(folder);
    tokio::fs::create_dir_all(&games_dir)
        .await
        .with_context(|| format!("creating {}", games_dir.display()))?;
    Ok((drive_c, games_dir))
}

mod create;

pub use create::{create_wine_prefix, wait_with_timeout};
#[cfg(test)]
mod tests;

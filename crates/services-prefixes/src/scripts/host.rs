//! [`ScriptHost`] implementation executing Lutris script actions against
//! Irori's Wine, sandbox, and engine runtimes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use futures::channel::{mpsc, oneshot};
use irori_core::{CancellationToken, CommandSpec, GameId, Runner, WineKind, async_trait};
use irori_core_io::process::{self, RunOptions};
use irori_runtime::Cancelled;
use irori_runtime::prefix::{self, WineCommand, WineContext};
use irori_runtime::sandbox::{SandboxKind, SandboxPlan};
use irori_scripts::{
    AutosetupRequest, DiscRequest, DosExecRequest, ExecRequest, FileRequest, MenuRequest,
    PrefixRequest, RegistryRequest, ScriptHost, ShellRequest, WineExecRequest, WineKillRequest,
    WinetricksRequest,
};
use irori_settings_schema::{
    AppSettings, EnvVar, GameSettings, OpContext, SandboxSettings, WineInstallation,
};
use parking_lot::Mutex;

use super::plan::{InstallFromStore, find_any_case, install_sandbox_id, reg_text, wine_path};
use super::{LOG_LINES, ScriptProgress, ScriptPrompt};
use irori_services::Backend;

pub(super) fn push_log(progress: &Mutex<ScriptProgress>, line: &str) {
    let mut p = progress.lock();
    for l in line.lines().filter(|l| !l.trim().is_empty()) {
        if p.log.len() == LOG_LINES {
            p.log.pop_front();
        }
        p.log.push_back(l.to_string());
    }
}

pub(super) fn append_file(path: &Path, text: &str) {
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{text}");
    }
}

/// Irori's side of a script install.
pub(super) struct Host {
    pub(super) backend: Backend,
    pub(super) app: Arc<AppSettings>,
    /// The global game settings, the base for every Wine command.
    pub(super) defaults: GameSettings,
    pub(super) wine: Option<WineInstallation>,
    pub(super) picked: BTreeMap<String, PathBuf>,
    pub(super) prompts: mpsc::UnboundedSender<ScriptPrompt>,
    pub(super) progress: Arc<Mutex<ScriptProgress>>,
    pub(super) log_file: PathBuf,
    pub(super) cache_dir: PathBuf,
    pub(super) game_dir: PathBuf,
    pub(super) sandbox: SandboxSettings,
    /// The script's slug, which names the sandbox's home folder.
    pub(super) slug: String,
    /// Folders outside the game folder the user let the script write to.
    pub(super) approved_writes: Vec<PathBuf>,
    /// Files and folders the user handed the script (installers, discs),
    /// shown read-only in the sandbox.
    pub(super) handed: Mutex<Vec<PathBuf>>,
}

impl Host {
    /// The sandbox to run a program of the script in (`kind`, with the
    /// read-only `tools` it needs), when the user chose one; else nothing.
    async fn sandbox_wrappers(
        &self,
        kind: SandboxKind,
        tools: Vec<PathBuf>,
        prefix: Option<&Path>,
    ) -> Result<Vec<Vec<String>>> {
        if !self.sandbox.is_enabled() {
            return Ok(Vec::new());
        }
        // A folder missing when the sandbox starts would be made in its empty
        // root, and what the script writes there lost.
        for dir in [self.game_dir.as_path(), self.cache_dir.as_path()]
            .into_iter()
            .chain(prefix)
        {
            tokio::fs::create_dir_all(dir)
                .await
                .with_context(|| format!("Could not create {}", dir.display()))?;
        }
        let mut game_dirs = vec![self.game_dir.clone(), self.cache_dir.clone()];
        game_dirs.extend(prefix.map(Path::to_path_buf));
        game_dirs.extend(self.approved_writes.iter().cloned());
        let mut tool_dirs = self.handed.lock().clone();
        tool_dirs.extend(tools);
        let overlay_dirs = (kind == SandboxKind::PressureVessel)
            .then(irori_runtime::umu_data_dir)
            .flatten()
            .into_iter()
            .collect();
        let id = install_sandbox_id(&self.slug);
        let plan = SandboxPlan {
            settings: self.sandbox,
            kind,
            game_dirs,
            tool_dirs,
            overlay_dirs,
            home: irori_runtime::sandbox::sandbox_home(&id),
            gamescope: false,
        };
        Ok(vec![irori_runtime::sandbox::wrapper(&id, plan).await?])
    }

    /// Remember a file or folder the user handed the script.
    fn handed(&self, path: Option<PathBuf>) -> Option<PathBuf> {
        if let Some(p) = &path {
            self.handed.lock().push(p.clone());
        }
        path
    }

    fn log(&self, line: &str) {
        push_log(&self.progress, line);
        append_file(&self.log_file, line);
    }

    fn op(&self, cancel: &CancellationToken) -> OpContext {
        let progress = self.progress.clone();
        OpContext {
            progress: irori_core::ignore_progress(),
            cancel: cancel.clone(),
            step: Arc::new(move |s| push_log(&progress, s)),
            log_file: Some(self.log_file.clone()),
            settings: None,
            rate_limiter: None,
        }
    }

    fn wine(&self) -> Result<WineInstallation> {
        if cfg!(windows) {
            anyhow::bail!(
                "This script runs Windows programs through Wine, which Irori uses on Linux and macOS only"
            );
        }
        self.wine.clone().context(
            "No Wine or Proton version was found. Download one in the Wine manager, then try again",
        )
    }

    /// The settings a Wine command runs with: the defaults, the chosen
    /// build and prefix, plus the script's variables.
    fn settings_for(
        &self,
        wine: &WineInstallation,
        prefix: &Path,
        env: &BTreeMap<String, String>,
        arch: Option<&str>,
        overrides: &BTreeMap<String, String>,
    ) -> GameSettings {
        let mut s = self.defaults.clone();
        s.wine_version = wine.clone();
        s.wine_prefix = prefix.to_string_lossy().into_owned();
        let arch = arch.filter(|a| !a.is_empty());
        let has_overrides = !overrides.is_empty();
        s.environment_options.retain(|e| {
            !env.contains_key(&e.key)
                && (arch.is_none() || e.key != "WINEARCH")
                && (!has_overrides || e.key != "WINEDLLOVERRIDES")
        });
        s.environment_options
            .extend(env.iter().map(|(k, v)| EnvVar {
                key: k.clone(),
                value: v.clone(),
            }));
        if let Some(arch) = arch {
            s.environment_options.push(EnvVar {
                key: "WINEARCH".into(),
                value: arch.to_string(),
            });
        }
        if has_overrides {
            let mut joined = String::new();
            for (ix, (k, v)) in overrides.iter().enumerate() {
                if ix > 0 {
                    joined.push(';');
                }
                joined.push_str(k);
                joined.push('=');
                joined.push_str(v);
            }
            s.environment_options.push(EnvVar {
                key: "WINEDLLOVERRIDES".into(),
                value: joined,
            });
        }
        s
    }

    async fn context(
        &self,
        wine: WineInstallation,
        prefix: &Path,
        settings: &GameSettings,
        ctx: &OpContext,
    ) -> WineContext {
        let mut uses_umu = irori_runtime::runtimes::is_umu_supported(settings, false);
        let mut umu = PathBuf::new();
        if uses_umu {
            match irori_runtime::runtimes::ensure_umu(ctx).await {
                Ok(p) => umu = p,
                Err(e) => {
                    self.log(&format!("{e:#}; running Proton directly"));
                    uses_umu = false;
                }
            }
        }
        WineContext::new(wine, prefix.to_path_buf(), uses_umu, umu)
    }

    /// Run `argv` in `prefix` with Wine and wait for it.
    async fn run_wine(
        &self,
        argv: Vec<String>,
        cwd: Option<PathBuf>,
        prefix: &Path,
        settings: GameSettings,
        cancel: &CancellationToken,
    ) -> Result<i32> {
        let wine = self.wine()?;
        let ctx = self.op(cancel);
        let wc = self.context(wine, prefix, &settings, &ctx).await;
        let mut cmd = WineCommand::new(argv);
        if self.sandbox.is_enabled() {
            let (kind, tools) = irori_runtime::sandbox_wine_parts(&self.app, &wc).await?;
            cmd.wrappers = self.sandbox_wrappers(kind, tools, Some(prefix)).await?;
        }
        cmd.cwd = cwd;
        cmd.wait = true;
        cmd.verb = "waitforexitandrun";
        cmd.game_id = "lutris-script".into();
        let res = prefix::run_wine(&self.app, &settings, &wc, cmd, &ctx).await?;
        if res.aborted {
            return Err(Cancelled.into());
        }
        Ok(res.code.unwrap_or(-1))
    }

    /// Run a program, logging its output.
    async fn run(&self, spec: CommandSpec, cancel: &CancellationToken) -> Result<i32> {
        let progress = self.progress.clone();
        let opts = RunOptions::default()
            .cancel(cancel.clone())
            .log_file(&self.log_file)
            .on_line(move |_, line| push_log(&progress, line));
        let program = spec.program.display().to_string();
        let res = process::run(&spec, opts)
            .await
            .with_context(|| format!("Could not start {program}"))?;
        if res.aborted {
            return Err(Cancelled.into());
        }
        Ok(res.code.unwrap_or(-1))
    }

    async fn ask<T>(
        &self,
        make: impl FnOnce(oneshot::Sender<Option<T>>) -> ScriptPrompt,
    ) -> Option<T> {
        let (tx, rx) = oneshot::channel();
        self.prompts.unbounded_send(make(tx)).ok()?;
        rx.await.ok().flatten()
    }
}

#[async_trait]
impl ScriptHost for Host {
    async fn pick_file(&self, request: &FileRequest) -> Result<Option<PathBuf>> {
        if let Some(p) = self.picked.get(&request.file_id) {
            return Ok(Some(p.clone()));
        }
        let request = request.clone();
        let picked = self
            .ask(|reply| ScriptPrompt::File { request, reply })
            .await;
        Ok(self.handed(picked))
    }

    async fn steam_file(
        &self,
        appid: &str,
        path: &str,
        _cancel: &CancellationToken,
    ) -> Result<PathBuf> {
        let id = GameId::new(Runner::Steam, appid);
        let dir = self
            .backend
            .game(&id)
            .filter(|g| g.is_installed)
            .and_then(|g| g.install_path())
            .with_context(|| {
                format!(
                    "This script needs files from the Steam game {appid}. Install it in Steam, then try again"
                )
            })?;
        let rel = path.trim_matches(['/', '\\']);
        let file = if rel.is_empty() || rel == "." {
            dir
        } else {
            dir.join(rel)
        };
        Ok(self.handed(Some(file)).unwrap_or_default())
    }

    async fn choose(&self, menu: &MenuRequest) -> Result<Option<String>> {
        let request = menu.clone();
        Ok(self
            .ask(|reply| ScriptPrompt::Menu { request, reply })
            .await)
    }

    async fn insert_disc(&self, request: &DiscRequest) -> Result<Option<PathBuf>> {
        let mut retry = false;
        loop {
            let request_now = request.clone();
            let Some(root) = self
                .ask(|reply| ScriptPrompt::Disc {
                    request: request_now,
                    retry,
                    reply,
                })
                .await
            else {
                return Ok(None);
            };
            let (r, requires) = (root.clone(), request.requires.clone());
            let found = irori_core::task::spawn_blocking(move || find_any_case(&r, &requires))
                .await
                .unwrap_or(None);
            if found.is_some() {
                self.log(&format!("Using the disc at {}", root.display()));
                return Ok(self.handed(Some(root)));
            }
            retry = true;
        }
    }

    async fn wine_bin(&self) -> Result<PathBuf> {
        let wine = self.wine()?;
        let bin = if wine.kind == WineKind::Proton {
            prefix::wine_inside_proton(&wine)
                .map(|w| w.bin)
                .context("This Proton build has no Wine program the script can use")?
        } else {
            wine.bin
        };
        Ok(PathBuf::from(bin))
    }

    async fn create_prefix(
        &self,
        request: &PrefixRequest,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let wine = self.wine()?;
        self.log(&format!(
            "Creating the Wine prefix {} with {}",
            request.prefix.display(),
            wine.name
        ));
        let settings = self.settings_for(
            &wine,
            &request.prefix,
            &BTreeMap::new(),
            request.arch.as_deref(),
            &request.overrides,
        );
        let ctx = self.op(cancel);
        let wc = self.context(wine, &request.prefix, &settings, &ctx).await;
        prefix::verify_prefix(&self.app, &settings, &wc, &ctx).await?;
        Ok(())
    }

    async fn wineexec(&self, request: &WineExecRequest, cancel: &CancellationToken) -> Result<i32> {
        let wine = self.wine()?;
        self.log(&format!(
            "Running {} with {}",
            request.executable.display(),
            wine.name
        ));
        let settings = self.settings_for(
            &wine,
            &request.prefix,
            &request.env,
            request.arch.as_deref(),
            &request.overrides,
        );
        let mut argv = vec![request.executable.to_string_lossy().into_owned()];
        argv.extend(request.args.iter().cloned());
        let cwd = request.working_dir.clone().or_else(|| {
            request
                .executable
                .parent()
                .filter(|p| p.is_absolute())
                .map(Path::to_path_buf)
        });
        self.run_wine(argv, cwd, &request.prefix, settings, cancel)
            .await
    }

    async fn winetricks(
        &self,
        request: &WinetricksRequest,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let wine = self.wine()?;
        self.log(&format!("Running winetricks {}", request.verbs.join(" ")));
        let settings = self.settings_for(
            &wine,
            &request.prefix,
            &request.env,
            request.arch.as_deref(),
            &BTreeMap::new(),
        );
        let ctx = self.op(cancel);
        let wc = self.context(wine, &request.prefix, &settings, &ctx).await;
        prefix::verify_prefix(&self.app, &settings, &wc, &ctx).await?;
        let res = irori_runtime::tools::run_winetricks(
            &self.app,
            &settings,
            &wc,
            "lutris-script",
            &request.verbs,
            &ctx,
        )
        .await?;
        if res.aborted {
            return Err(Cancelled.into());
        }
        res.check().map(|_| ())
    }

    async fn set_regedit(
        &self,
        request: &RegistryRequest,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let wine = self.wine()?;
        let text = reg_text(request)?;
        self.log(&format!(
            "Setting {}\\{} in the registry",
            request.path, request.key
        ));
        let mut data = vec![0xff, 0xfe];
        for u in text.encode_utf16() {
            data.extend(u.to_le_bytes());
        }
        tokio::fs::create_dir_all(&self.cache_dir).await?;
        let file = self.cache_dir.join("irori-registry.reg");
        tokio::fs::write(&file, data)
            .await
            .with_context(|| format!("Could not write {}", file.display()))?;
        let settings = self.settings_for(
            &wine,
            &request.prefix,
            &BTreeMap::new(),
            request.arch.as_deref(),
            &BTreeMap::new(),
        );
        let argv = vec!["regedit".into(), "/S".into(), wine_path(&file)];
        let code = self
            .run_wine(argv, None, &request.prefix, settings, cancel)
            .await;
        let _ = tokio::fs::remove_file(&file).await;
        match code? {
            0 => Ok(()),
            code => Err(anyhow!("The registry editor exited with code {code}")),
        }
    }

    async fn winekill(&self, request: &WineKillRequest, _cancel: &CancellationToken) -> Result<()> {
        match &self.wine {
            Some(wine) if !cfg!(windows) => prefix::kill(wine, &request.prefix).await,
            _ => Ok(()),
        }
    }

    async fn dosexec(&self, request: &DosExecRequest, cancel: &CancellationToken) -> Result<i32> {
        const DOSBOX: &str = "dosbox-staging";
        let manifest = irori_engines::engine(DOSBOX).context("DOSBox Staging is not available")?;
        let state = irori_core::task::spawn_blocking(irori_engines::state::load)
            .await
            .context("looking for DOSBox stopped")?;
        let m = manifest.clone();
        let installs = irori_core::task::spawn_blocking(move || {
            irori_engines::discovery::find(&m, &irori_engines::state::load())
        })
        .await
        .context("looking for DOSBox stopped")?;
        let install = irori_engines::launch::resolve(
            &manifest,
            &installs,
            None,
            state.preferred.get(DOSBOX).map(String::as_str),
        )
        .map_err(anyhow::Error::from)
        .context("Install DOSBox Staging on the Emulators page, then try again")?;

        let mut args: Vec<String> = Vec::new();
        if let Some(conf) = &request.config_file {
            args.extend(["-conf".into(), conf.to_string_lossy().into_owned()]);
        }
        if let Some(exe) = &request.executable {
            args.push(exe.to_string_lossy().into_owned());
        }
        args.extend(request.args.iter().cloned());
        if request.exit {
            args.push("-exit".into());
        }
        let cwd = request
            .working_dir
            .clone()
            .or_else(|| {
                request
                    .executable
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
            })
            .unwrap_or_else(|| self.game_dir.clone());
        // DOSBox from Flatpak runs in Flatpak's own sandbox, which can't
        // start inside this one.
        anyhow::ensure!(
            !(self.sandbox.is_enabled() && install.flatpak.is_some()),
            "DOSBox Staging from Flatpak can't run in the sandbox. Install DOSBox Staging on the Emulators page, or turn the sandbox off for this install"
        );
        let wrappers = self
            .sandbox_wrappers(
                SandboxKind::Native,
                install
                    .program
                    .parent()
                    .map(Path::to_path_buf)
                    .into_iter()
                    .collect(),
                None,
            )
            .await?;
        let spec = match &install.flatpak {
            Some(id) => CommandSpec::new("flatpak")
                .arg("run")
                .arg(format!("--filesystem={}", self.game_dir.display()))
                .arg(format!("--filesystem={}", cwd.display()))
                .arg(id)
                .args(args),
            None if install.program.extension().is_some_and(|e| e == "app") => {
                CommandSpec::new(irori_core::platform::bundle_executable(&install.program)?)
                    .args(args)
            }
            None => CommandSpec::new(&install.program).args(args),
        }
        .cwd(cwd);
        let shown: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        self.log(&format!("Running DOSBox Staging {}", shown.join(" ")));
        self.run(spec.wrapped(&wrappers), cancel).await
    }

    async fn execute(&self, request: &ExecRequest, cancel: &CancellationToken) -> Result<i32> {
        self.log(&format!("Running {}", request.program.display()));
        let wrappers = self
            .sandbox_wrappers(SandboxKind::Native, Vec::new(), None)
            .await?;
        let spec = CommandSpec::new(&request.program)
            .args(request.args.iter().cloned())
            .envs(request.env.clone())
            .cwd(&request.working_dir)
            .wrapped(&wrappers);
        self.run(spec, cancel).await
    }

    async fn run_shell(&self, request: &ShellRequest, cancel: &CancellationToken) -> Result<i32> {
        self.log(&format!("Running the shell command: {}", request.command));
        let spec = if cfg!(windows) {
            CommandSpec::new("cmd").args(["/C", request.command.as_str()])
        } else {
            CommandSpec::new("sh").args(["-c", request.command.as_str()])
        }
        .envs(request.env.clone())
        .cwd(&request.working_dir);
        let wrappers = self
            .sandbox_wrappers(SandboxKind::Native, Vec::new(), None)
            .await?;
        self.run(spec.wrapped(&wrappers), cancel).await
    }

    async fn store_autosetup(
        &self,
        request: &AutosetupRequest,
        _cancel: &CancellationToken,
    ) -> Result<()> {
        Err(InstallFromStore(request.store).into())
    }
}

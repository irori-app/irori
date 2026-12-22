//! Launcher setup, Wine/Proton installation flows, prefix adoption, and command building.

use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use irori_core::log_cap;
use irori_core::process::{self, CommandSpec};
use irori_core::{
    AppSettings, EnvVar, GameId, GameSettings, InstallPlatform, OpContext, Paths, Runner,
    WineInstallation, WineKind, util,
};
use irori_launchers_data::Launcher;

use crate::{INSTALL_POLL, LaunchersStore, Setup};

/// System directories where a Wine prefix must never be created.
const SYSTEM_PREFIX_ROOTS: &[&str] = &[
    "/bin", "/boot", "/dev", "/etc", "/lib", "/lib32", "/lib64", "/proc", "/root", "/run", "/sbin",
    "/snap", "/sys", "/usr", "/var",
];

impl LaunchersStore {
    /// Download the launcher's official installer and run it: inside `prefix`
    /// (or [`Self::default_prefix`] when `None`) with `wine` on Linux and
    /// macOS, natively on Windows. Waits until the launcher is installed, then
    /// lists the launcher's games.
    pub async fn set_up(
        &self,
        launcher: Launcher,
        wine: Option<WineInstallation>,
        prefix: Option<PathBuf>,
        ctx: &OpContext,
    ) -> Result<()> {
        self.set_up_from_url(launcher, wine, prefix, launcher.installer_url(), ctx)
            .await
    }

    pub(crate) async fn set_up_from_url(
        &self,
        launcher: Launcher,
        wine: Option<WineInstallation>,
        prefix: Option<PathBuf>,
        installer_url: &str,
        ctx: &OpContext,
    ) -> Result<()> {
        let _one = self.busy.lock().await;
        let wine = if cfg!(windows) {
            WineInstallation::default()
        } else {
            wine.filter(WineInstallation::is_set)
                .context("Choose a Wine build for the launcher")?
        };
        let resolved_prefix = if cfg!(windows) {
            PathBuf::new()
        } else {
            let app = (self.settings)();
            let default_prefix = self.default_prefix(launcher);
            let wine_for_check = wine.clone();
            irori_core::task::spawn_blocking(move || {
                resolve_setup_prefix(&app, default_prefix, prefix, &wine_for_check)
            })
            .await
            .context("checking the Wine prefix stopped")??
        };
        (ctx.step)("Downloading");
        let installer = self.downloads.join(format!("{}-setup.exe", launcher.id()));
        irori_runtime::download::download(installer_url, &installer, &ctx.progress, &ctx.cancel)
            .await
            .with_context(|| {
                format!(
                    "Could not download the {} installer",
                    launcher.display_name()
                )
            })?;
        let setup = Setup {
            prefix: resolved_prefix,
            wine,
            set_up_at: util::now_rfc3339(),
            settings: Default::default(),
        };
        self.run_installer(launcher, &setup, &installer, ctx)
            .await
            .with_context(|| format!("The {} installer failed", launcher.display_name()))?;
        self.state.write().setups.insert(launcher, setup);
        self.save().await?;
        let _ = tokio::fs::remove_file(&installer).await;
        drop(_one);
        self.rescan().await;
        Ok(())
    }

    /// Run `installer` until the launcher's program exists. The installers
    /// start the launcher when they finish, and the launcher (and its update
    /// agent) keep running with the installer's process tree and the prefix,
    /// so neither ever ends on its own: waiting for them stalls the setup
    /// until the user quits the launcher.
    pub(crate) async fn run_installer(
        &self,
        launcher: Launcher,
        setup: &Setup,
        installer: &Path,
        ctx: &OpContext,
    ) -> Result<()> {
        let _ = launcher_program(launcher, Some(setup)).context("no launcher program")?;
        let log = self.logs.join(format!("{}-setup.log", launcher.id()));
        let _ = tokio::fs::remove_file(&log).await;
        let spec = if cfg!(windows) {
            CommandSpec::new(installer)
        } else {
            let app = (self.settings)();
            let mut settings = game_settings(&app.game, setup);
            // Installers should not be throttled by a global game FPS cap.
            settings.enable_dxvk_fps_limit = false;
            let umu = if irori_runtime::runtimes::is_umu_supported(&settings, false) {
                match irori_runtime::runtimes::ensure_umu(ctx).await {
                    Ok(path) => Some(path),
                    Err(e) => {
                        tracing::warn!("{e:#}; running Proton directly");
                        None
                    }
                }
            } else {
                None
            };
            let wc = wine_context(setup, umu);
            irori_runtime::prefix::verify_prefix(&app, &settings, &wc, ctx).await?;
            // Before the installer starts the launcher for the first time,
            // so it reads them from the start.
            let drive = irori_launchers_data::drive_c(&windows_root(setup));
            match irori_core::task::spawn_blocking(move || {
                irori_launchers_data::wine_config::prepare(launcher, &drive)
            })
            .await
            {
                Ok(Ok(files)) => {
                    for file in files {
                        tracing::info!("Wine-friendly settings in {}", file.display());
                    }
                }
                Ok(Err(e)) => tracing::warn!(
                    "could not write {}'s Wine settings: {e}",
                    launcher.display_name()
                ),
                Err(e) => tracing::warn!("writing launcher settings stopped: {e}"),
            }
            let mut cmd =
                irori_runtime::prefix::WineCommand::new(installer_argv(launcher, installer));
            cmd.skip_prefix_check = true;
            irori_runtime::prefix::wine_spec(
                &app,
                &settings,
                &wc,
                &cmd,
                &irori_runtime::env::HostEnv::current(),
            )
        };
        let program_installed =
            || launcher_program(launcher, Some(setup)).is_some_and(|p| p.exists());
        if program_installed() {
            return Ok(());
        }
        (ctx.step)("Installing");
        let mut child = process::spawn(&spec, Some(&log))?;
        let mut tick = tokio::time::interval(INSTALL_POLL);
        let mut exited = false;
        let settled = async {
            if !cfg!(windows) {
                // A setup program may hand over to a process of its own and
                // exit; the prefix tells when everything it started is done.
                let _ = irori_runtime::prefix::wait(&setup.wine, &setup.prefix).await;
            }
        };
        tokio::pin!(settled);
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    if program_installed() {
                        tracing::info!("{} installed in {}", launcher.display_name(), setup.prefix.display());
                        return Ok(());
                    }
                }
                _ = child.wait(), if !exited => exited = true,
                _ = &mut settled, if exited => {
                    if program_installed() {
                        return Ok(());
                    }
                    bail!(
                        "The installer closed before {} was installed. Its output is in {}",
                        launcher.display_name(),
                        log.display()
                    );
                }
                _ = ctx.cancel.cancelled() => {
                    process::terminate(&mut child).await;
                    if !cfg!(windows) {
                        let _ = irori_runtime::prefix::kill(&setup.wine, &setup.prefix).await;
                    }
                    bail!("The installer was stopped");
                }
            }
        }
    }

    /// The launchers set up in a prefix of their own, whose Wine settings
    /// Irori keeps (none on Windows). Reads no files.
    pub fn wine_launchers(&self) -> Vec<Launcher> {
        self.state.read().setups.keys().copied().collect()
    }

    /// The launchers Irori set up, or whose games it found (on Windows the
    /// launchers need no setup). Reads no files.
    pub fn known_launchers(&self) -> Vec<Launcher> {
        let s = self.state.read();
        Launcher::ALL
            .into_iter()
            .filter(|l| {
                s.setups.contains_key(l)
                    || s.found.iter().any(|g| g.launcher == *l)
                    || s.owned.iter().any(|g| g.launcher == *l)
            })
            .collect()
    }

    /// The launcher's program, when it is installed (its icon makes the
    /// launcher's shortcuts').
    pub fn program(&self, launcher: Launcher) -> Option<PathBuf> {
        let setup = self.state.read().setups.get(&launcher).cloned();
        launcher_program(launcher, setup.as_ref())
    }

    /// Ensure `umu-run` is present before launching a Proton-backed launcher
    /// (for example after adopting a Lutris prefix or before `set_up` ran).
    pub(crate) async fn ensure_launcher_umu(&self, setup: &Setup) {
        if cfg!(windows) {
            return;
        }
        let app = (self.settings)();
        let settings = game_settings(&app.game, setup);
        if irori_runtime::runtimes::is_umu_supported(&settings, false)
            && !irori_runtime::runtimes::umu_path().is_file()
            && let Err(e) = irori_runtime::runtimes::ensure_umu(&OpContext::detached()).await
        {
            tracing::warn!("{e:#}; running Proton directly");
        }
    }

    /// Start the launcher itself (to sign in or install games there).
    pub async fn open(&self, launcher: Launcher) -> Result<()> {
        let setup = self.state.read().setups.get(&launcher).cloned();
        let program = launcher_program(launcher, setup.as_ref())
            .filter(|p| p.exists())
            .with_context(|| format!("{} isn't set up yet", launcher.display_name()))?;
        if let Some(ref s) = setup {
            self.ensure_launcher_umu(s).await;
        }
        let mut spec = self.command(launcher, setup.as_ref(), &program, Vec::new())?;
        self.apply_hud_with_paths(&mut spec, Paths::get(), None)
            .await?;
        let log = self.logs.join(format!("{}.log", launcher.id()));
        let _ = tokio::fs::remove_file(&log).await;
        let child = process::spawn(&spec, Some(&log))?;
        let bound = tokio::runtime::Handle::try_current().ok().map(|_| {
            irori_core::task::spawn(log_cap::bound_log(
                log.clone(),
                0,
                log_cap::OPERATION_LOG_CAP,
            ))
        });
        self.watch_launchers();
        self.watch_open_exit(launcher, child, log, Instant::now(), bound);
        Ok(())
    }

    /// Use a prefix the user already has, with the launcher installed in it,
    /// run with `wine`. Nothing in the prefix changes.
    pub async fn adopt(
        &self,
        launcher: Launcher,
        prefix: PathBuf,
        wine: Option<WineInstallation>,
    ) -> Result<()> {
        anyhow::ensure!(
            !cfg!(windows),
            "On Windows, Irori finds the launcher by itself"
        );
        let wine = wine
            .filter(WineInstallation::is_set)
            .context("Choose a Wine build for the launcher")?;
        let _one = self.busy.lock().await;
        let prefix = irori_core::task::spawn_blocking(move || adoptable_prefix(launcher, &prefix))
            .await
            .context("checking the prefix stopped")??;
        self.state.write().setups.insert(
            launcher,
            Setup {
                prefix,
                wine,
                set_up_at: util::now_rfc3339(),
                settings: Default::default(),
            },
        );
        self.save().await?;
        drop(_one);
        self.rescan().await;
        Ok(())
    }

    /// Stop the launcher, and with it everything running in its prefix
    /// (its games too). On Windows, the processes started from its folder.
    pub async fn close(&self, launcher: Launcher) -> Result<()> {
        let setup = self.state.read().setups.get(&launcher).cloned();
        if cfg!(windows) {
            let folder = launcher_program(launcher, setup.as_ref())
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .context("unknown launcher folder")?;
            irori_core::task::spawn_blocking(move || stop_processes_in(&folder))
                .await
                .context("closing stopped")?;
        } else {
            let setup =
                setup.with_context(|| format!("{} isn't set up yet", launcher.display_name()))?;
            irori_runtime::prefix::kill(&setup.wine, &setup.prefix)
                .await
                .with_context(|| format!("Could not close {}", launcher.display_name()))?;
        }
        self.rescan().await;
        Ok(())
    }

    /// A set-up launcher's Wine build and its own environment variables.
    pub fn wine_settings(&self, launcher: Launcher) -> Option<(WineInstallation, Vec<EnvVar>)> {
        let s = self.state.read();
        let setup = s.setups.get(&launcher)?;
        let variables = setup
            .settings
            .get(VARIABLES)
            .and_then(|v| serde_json::from_value::<Vec<EnvVar>>(v.clone()).ok())
            .unwrap_or_default();
        Some((setup.wine.clone(), variables))
    }

    /// Change a set-up launcher's Wine build and environment variables; the
    /// launcher and its games run with them from their next start.
    pub async fn set_wine_settings(
        &self,
        launcher: Launcher,
        wine: WineInstallation,
        variables: Vec<EnvVar>,
    ) -> Result<()> {
        anyhow::ensure!(wine.is_set(), "Choose a Wine build for the launcher");
        let previous = {
            let mut s = self.state.write();
            let setup = s
                .setups
                .get_mut(&launcher)
                .with_context(|| format!("{} isn't set up yet", launcher.display_name()))?;
            let changed_build = (!cfg!(windows) && setup.wine.bin != wine.bin)
                .then(|| (setup.wine.clone(), setup.prefix.clone()));
            setup.wine = wine;
            if variables.is_empty() {
                setup.settings.remove(VARIABLES);
            } else {
                setup
                    .settings
                    .insert(VARIABLES.into(), serde_json::to_value(&variables)?);
            }
            changed_build
        };
        // Stop any lingering wineserver/tray process from the old Wine/Proton
        // build so the new build does not exit silently with a version mismatch.
        if let Some((old_wine, prefix)) = previous
            && let Err(e) = irori_runtime::prefix::kill(&old_wine, &prefix).await
        {
            tracing::debug!(
                "stopping {}'s previous wineserver after build change: {e:#}",
                launcher.display_name()
            );
        }
        self.save().await
    }

    /// Forget a launcher's setup. Its prefix and games stay on disk.
    pub async fn forget(&self, launcher: Launcher) -> Result<()> {
        self.state.write().setups.remove(&launcher);
        self.save().await?;
        self.rescan().await;
        Ok(())
    }

    /// The command that runs `program` of `launcher` with `args`.
    pub(crate) fn command(
        &self,
        launcher: Launcher,
        setup: Option<&Setup>,
        program: &Path,
        args: Vec<String>,
    ) -> Result<CommandSpec> {
        if cfg!(windows) {
            return Ok(CommandSpec::new(program).args(args));
        }
        let setup =
            setup.with_context(|| format!("{} isn't set up yet", launcher.display_name()))?;
        let app = (self.settings)();
        let settings = game_settings(&app.game, setup);
        let umu = irori_runtime::runtimes::is_umu_supported(&settings, true)
            .then(irori_runtime::runtimes::umu_path);
        let wc = wine_context(setup, umu);
        irori_runtime::prefix::check_layout(&wc)?;
        let mut argv = vec![program.display().to_string()];
        argv.extend(args);
        if launcher == Launcher::BattleNet
            && !argv[1..]
                .iter()
                .any(|arg| arg == BATTLENET_IN_PROCESS_GPU_FLAG)
        {
            argv.push(BATTLENET_IN_PROCESS_GPU_FLAG.to_string());
        }
        let mut cmd = irori_runtime::prefix::WineCommand::new(argv);
        cmd.skip_prefix_check = true;
        cmd.cwd = program.parent().map(Path::to_path_buf);
        let mut spec = irori_runtime::prefix::wine_spec(
            &app,
            &settings,
            &wc,
            &cmd,
            &irori_runtime::env::HostEnv::current(),
        );
        if launcher == Launcher::BattleNet {
            merge_dll_override(&mut spec, "locationapi", "d");
        }
        Ok(spec)
    }

    /// Write any managed HUD config under `paths` and apply HUD environment
    /// variables to `spec` for either a specific game or the global profile.
    pub(crate) async fn apply_hud_with_paths(
        &self,
        spec: &mut CommandSpec,
        paths: &Paths,
        game: Option<(&str, &GameSettings)>,
    ) -> Result<()> {
        if cfg!(windows) {
            return Ok(());
        }
        let app = (self.settings)();
        let default_settings = GameSettings::default();
        let (game_id, settings) = match game {
            Some((app_name, settings)) => {
                (Some(GameId::new(Runner::Launchers, app_name)), settings)
            }
            None => (None, &default_settings),
        };
        irori_runtime::apply_hud_to_command_with_paths(
            spec,
            paths,
            &app,
            settings,
            game_id.as_ref(),
            InstallPlatform::Windows,
        )
        .await
    }
}

/// Launch settings for a launcher's prefix and Wine build.
///
/// Third-party launchers (Battle.net, EA app, Ubisoft Connect, Rockstar Games
/// Launcher) render their windows with CEF/Chromium and frequently fail to open
/// windows under Wine's Wayland driver, so global `enable_wine_wayland` is not
/// inherited; users can still set `PROTON_ENABLE_WAYLAND` explicitly in the
/// launcher's own environment variables.
pub(crate) fn game_settings(defaults: &GameSettings, setup: &Setup) -> GameSettings {
    let own = irori_core::GameSettingsOverrides(setup.settings.clone()).apply(defaults);
    GameSettings {
        wine_version: setup.wine.clone(),
        wine_prefix: setup.prefix.display().to_string(),
        enable_wine_wayland: false,
        ..own
    }
}

/// The settings key of the launcher's environment variables (Heroic's).
pub(crate) const VARIABLES: &str = "enviromentOptions";

/// Keeps Battle.net's CEF GPU process inside the main process under Wine/Proton
/// so hardware-accelerated UI rendering stays responsive without blank windows.
const BATTLENET_IN_PROCESS_GPU_FLAG: &str = "--in-process-gpu";

/// Forces `battlenet-setup.exe` to install where [`Launcher::exe_path`]
/// expects `Battle.net.exe` inside the Wine prefix.
const BATTLENET_INSTALL_PATH_FLAG: &str = r"--installpath=C:\Program Files (x86)\Battle.net";

/// Arguments passed to Wine/Proton when running a launcher's Windows installer.
pub(crate) fn installer_argv(launcher: Launcher, installer: &Path) -> Vec<String> {
    let mut argv = vec![installer.display().to_string()];
    if launcher == Launcher::BattleNet {
        argv.push(BATTLENET_INSTALL_PATH_FLAG.to_string());
    }
    argv
}

/// Merge `dll=mode` into `spec.env`'s `WINEDLLOVERRIDES` entry (preserving any
/// existing overrides and key casing without duplicating `dll`).
pub(crate) fn merge_dll_override(spec: &mut CommandSpec, dll: &str, mode: &str) {
    let key = spec
        .env
        .keys()
        .find(|k| k.eq_ignore_ascii_case("WINEDLLOVERRIDES"))
        .cloned()
        .unwrap_or_else(|| "WINEDLLOVERRIDES".to_string());
    let merged = irori_runtime::env::add_dll_overrides(
        spec.env.get(&key).map(String::as_str),
        &[(dll, mode)],
    );
    spec.env.insert(key, merged);
}

/// The Wine layer a launcher's prefix runs with. Proton goes through `umu`
/// when there is one, as games do: run directly, outside the Steam Linux
/// Runtime, its 32-bit parts need the system's 32-bit loader, which a
/// Flatpak without its i386 extension doesn't have, and the installer can't
/// start. A prefix Proton made directly keeps working, since umu uses its
/// `pfx` folder.
pub(crate) fn wine_context(setup: &Setup, umu: Option<PathBuf>) -> irori_runtime::WineContext {
    irori_runtime::WineContext::new(
        setup.wine.clone(),
        setup.prefix.clone(),
        umu.is_some(),
        umu.unwrap_or_default(),
    )
}

/// Where the setup's `drive_c` and registry are: what [`wine_root`] finds on
/// disk, and before the prefix exists, `<prefix>/pfx` for Proton, which
/// keeps them there. An existing flat prefix (`<prefix>/drive_c`) stays at
/// `<prefix>` even when run with Proton (for example via umu).
pub(crate) fn windows_root(setup: &Setup) -> PathBuf {
    let found = wine_root(&setup.prefix);
    if found == setup.prefix
        && setup.wine.kind == WineKind::Proton
        && !setup.prefix.join("drive_c").is_dir()
    {
        setup.prefix.join("pfx")
    } else {
        found
    }
}

/// The launcher's program on this computer.
pub(crate) fn launcher_program(launcher: Launcher, setup: Option<&Setup>) -> Option<PathBuf> {
    if cfg!(windows) {
        return Some(launcher.exe_in_drive(Path::new(r"C:\")));
    }
    setup.map(|s| launcher.exe_in_prefix(&windows_root(s)))
}

/// The folder of a prefix that holds `drive_c` and the registry: `pfx`
/// inside a Proton prefix.
pub(crate) fn wine_root(prefix: &Path) -> PathBuf {
    let proton = prefix.join("pfx");
    if proton.join("drive_c").is_dir() {
        proton
    } else {
        prefix.to_path_buf()
    }
}

/// `prefix` when the launcher is installed in it, else an error saying what
/// is wrong. A Proton prefix may be given by its `pfx` folder or the folder
/// holding it. Blocking.
pub(crate) fn adoptable_prefix(launcher: Launcher, prefix: &Path) -> Result<PathBuf> {
    let prefix = if prefix.file_name().is_some_and(|n| n == "pfx")
        && prefix.parent().is_some_and(|p| p.join("pfx").is_dir())
    {
        prefix.parent().map(Path::to_path_buf).unwrap_or_default()
    } else {
        prefix.to_path_buf()
    };
    let root = wine_root(&prefix);
    let drive = irori_launchers_data::drive_c(&root);
    anyhow::ensure!(
        drive.is_dir(),
        "{} isn't a Wine prefix: it has no drive_c folder",
        prefix.display()
    );
    let program = launcher.exe_in_prefix(&root);
    anyhow::ensure!(
        program.is_file(),
        "{} isn't installed in {}",
        launcher.display_name(),
        prefix.display()
    );
    Ok(prefix)
}

/// Resolve and validate the Wine prefix path for a launcher setup: expands a
/// leading `~`, falls back to `default_prefix` when `custom` is `None`, rejects
/// unsafe or malformed paths, and checks prefix layout compatibility with
/// `wine`. Blocking.
pub(crate) fn resolve_setup_prefix(
    app: &AppSettings,
    default_prefix: PathBuf,
    custom: Option<PathBuf>,
    wine: &WineInstallation,
) -> Result<PathBuf> {
    let prefix = match custom {
        None => default_prefix,
        Some(raw) => {
            if raw.to_string_lossy().contains('\0') {
                bail!("The Wine prefix path contains an invalid character.");
            }
            match raw.to_str() {
                Some(text) => {
                    let trimmed = text.trim();
                    anyhow::ensure!(
                        !trimmed.is_empty(),
                        "Choose a folder path for the Wine prefix, or reset to the default."
                    );
                    irori_core::paths::expand_home(trimmed)
                }
                None => {
                    anyhow::ensure!(
                        !raw.as_os_str().is_empty(),
                        "Choose a folder path for the Wine prefix, or reset to the default."
                    );
                    raw
                }
            }
        }
    };
    validate_setup_prefix(&prefix)?;
    let probe = Setup {
        prefix: prefix.clone(),
        wine: wine.clone(),
        set_up_at: String::new(),
        settings: Default::default(),
    };
    let settings = game_settings(&app.game, &probe);
    let umu = irori_runtime::runtimes::is_umu_supported(&settings, false)
        .then(irori_runtime::runtimes::umu_path);
    let wc = wine_context(&probe, umu);
    irori_runtime::prefix::check_layout(&wc)?;
    Ok(prefix)
}

/// Reject relative, traversing, shallow, non-directory, home-root, or system
/// prefix paths before anything is downloaded or written to disk.
pub(crate) fn validate_setup_prefix(path: &Path) -> Result<()> {
    anyhow::ensure!(
        path.is_absolute(),
        "The Wine prefix path \"{}\" must be a full folder path.",
        path.display()
    );
    anyhow::ensure!(
        !path.components().any(|c| c == Component::ParentDir),
        "The Wine prefix path \"{}\" cannot contain \"..\" segments.",
        path.display()
    );
    let depth = path
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    anyhow::ensure!(
        depth >= 2,
        "The Wine prefix path \"{}\" is too shallow; choose a subfolder for the launcher prefix.",
        path.display()
    );

    let resolved = resolve_with_existing_ancestor(path)?;
    let resolved_depth = resolved
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    anyhow::ensure!(
        resolved_depth >= 2,
        "The Wine prefix path \"{}\" resolves to a top-level folder; choose a subfolder instead.",
        path.display()
    );

    let home = irori_core::paths::expand_home("~");
    let canonical_home = home
        .is_absolute()
        .then(|| std::fs::canonicalize(&home).unwrap_or(home));
    if let Some(ref home) = canonical_home
        && home.starts_with(&resolved)
    {
        bail!("Choose a dedicated subfolder for the Wine prefix instead of your home folder.");
    }
    // Immutable Linux systems (such as Silverblue and Bazzite) symlink `/home`
    // to `/var/home` and `/mnt` to `/var/mnt`, and removable/secondary drives
    // mount under `/run/media`. Folders strictly inside home or a mounted
    // drive subfolder remain valid while other `/var/*` and `/run/*` system
    // paths stay blocked.
    let in_home = canonical_home
        .as_ref()
        .is_some_and(|home| resolved.starts_with(home) && resolved != *home);
    let in_user_mount = irori_core::fs_guard::is_user_mount_subpath(&resolved);

    let temp = std::env::temp_dir();
    let temp = std::fs::canonicalize(&temp).unwrap_or(temp);
    let in_temp = resolved.starts_with(&temp) && resolved != temp;
    let mac_system = cfg!(target_os = "macos")
        && ["/System", "/Library", "/private"]
            .iter()
            .any(|root| resolved.starts_with(root));
    if !in_temp
        && !in_home
        && !in_user_mount
        && (SYSTEM_PREFIX_ROOTS
            .iter()
            .any(|root| resolved.starts_with(root))
            || mac_system)
    {
        bail!(
            "Cannot place a Wine prefix inside the system folder \"{}\".",
            path.display()
        );
    }
    Ok(())
}

/// Resolve symlinks on the deepest existing ancestor of `path` and ensure no
/// existing target or ancestor is a non-directory file or broken symlink.
fn resolve_with_existing_ancestor(path: &Path) -> Result<PathBuf> {
    let mut suffix = Vec::new();
    let mut cur = path;
    loop {
        match std::fs::symlink_metadata(cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() && !cur.exists() {
                    bail!(
                        "The Wine prefix path \"{}\" passes through a broken symbolic link.",
                        path.display()
                    );
                }
                if !cur.is_dir() {
                    if suffix.is_empty() {
                        bail!(
                            "The Wine prefix path \"{}\" is a file, not a folder.",
                            path.display()
                        );
                    }
                    bail!(
                        "The Wine prefix path \"{}\" cannot be created because \"{}\" is not a folder.",
                        path.display(),
                        cur.display()
                    );
                }
                break;
            }
            Err(_) => {
                let Some(name) = cur.file_name() else {
                    return Ok(path.to_path_buf());
                };
                suffix.push(name.to_os_string());
                let Some(parent) = cur.parent() else {
                    return Ok(path.to_path_buf());
                };
                cur = parent;
            }
        }
    }
    let mut resolved = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    for part in suffix.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

/// Stop every process started from `folder` (Windows). Blocking.
pub(crate) fn stop_processes_in(folder: &Path) {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let folder = folder.to_string_lossy();
    let Ok(mut sys) =
        System::new().inspect_err(|e| tracing::warn!("listing processes to stop in {folder}: {e}"))
    else {
        return;
    };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    for process in sys.processes().values() {
        if process::runs_from(&folder, process.exe(), &[]) {
            process.kill();
        }
    }
}

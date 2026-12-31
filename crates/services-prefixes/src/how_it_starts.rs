//! "How it starts" for a game's settings: the command, wrappers and
//! variables its next launch gets, from the same facts and composition the
//! launch uses ([`irori_runtime::preview_launch`]), worked out without
//! creating the prefix, downloading or writing anything. Secrets (tokens,
//! keys, passwords) are masked here, before anything reaches the screen or
//! the clipboard.

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use irori_core::cmd_spec::{is_secret_var, split_program_args};
use irori_core::{GameId, InstallPlatform};
use irori_runtime::{LaunchPreview, Target};

use crate::Svc;

/// What a masked value shows.
pub const MASK: &str = "••••••";

/// How a game's next launch starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HowItStarts {
    /// Wrappers, the Wine layer, the program and its arguments, in order.
    pub command: Vec<String>,
    /// The variables Irori sets, by name; secret ones masked.
    pub env: Vec<(String, String)>,
    /// How many values were masked.
    pub masked: usize,
    /// The Wine prefix of a Windows game.
    pub prefix: Option<PathBuf>,
    /// The game runs in a bubblewrap sandbox.
    pub sandboxed: bool,
    /// A Windows build starts its native program without Wine.
    pub without_wine: bool,
    /// An Intel Mac program starts through Rosetta (`arch -x86_64`).
    pub rosetta: bool,
    /// The program isn't known before the store builds the launch (a store
    /// game without a chosen program), so the command names the install
    /// folder instead.
    pub program_from_store: bool,
    /// Another program starts the game with its own settings (Steam, the
    /// other launchers): Irori's variables and wrappers don't apply.
    pub handed_over: bool,
}

impl HowItStarts {
    /// One line a shell runs: the variables, then the command, each value
    /// quoted. Masked values stay masked.
    pub fn as_command(&self) -> String {
        let mut words: Vec<String> = self
            .env
            .iter()
            .map(|(k, v)| {
                format!(
                    "{k}={}",
                    irori_runtime::wrappers::shell_join(std::slice::from_ref(v))
                )
            })
            .collect();
        words.push(irori_runtime::wrappers::shell_join(&self.command));
        words.join(" ")
    }
}

/// The preview's command and masked variables.
pub(crate) fn assemble(
    preview: LaunchPreview,
    program: Option<PathBuf>,
    install_folder: Option<&str>,
    args: Vec<String>,
) -> HowItStarts {
    let program_from_store = program.is_none();
    let program_arg = match program {
        Some(p) => p.to_string_lossy().into_owned(),
        None => install_folder.unwrap_or_default().to_string(),
    };
    let command = preview
        .wrappers
        .into_iter()
        .flatten()
        .chain(preview.runner)
        .chain(std::iter::once(program_arg))
        .chain(args)
        .filter(|w| !w.is_empty())
        .collect();
    let mut masked = 0;
    let env = preview
        .env
        .into_iter()
        .map(|(k, v)| {
            if is_secret_var(&k) && !v.is_empty() {
                masked += 1;
                (k, MASK.to_string())
            } else {
                (k, v)
            }
        })
        .collect();
    HowItStarts {
        command,
        env,
        masked,
        prefix: preview.prefix,
        sandboxed: preview.sandboxed,
        without_wine: preview.without_wine,
        rosetta: false,
        program_from_store,
        handed_over: false,
    }
}

fn ms_store_preview(aumid: &str) -> HowItStarts {
    HowItStarts {
        command: vec![
            "rundll32.exe".into(),
            "shell32.dll,ShellExec_RunDLL".into(),
            format!("shell:AppsFolder\\{aumid}"),
        ],
        without_wine: true,
        handed_over: true,
        ..Default::default()
    }
}

fn flatpak_preview_command(
    flatpak_id: &str,
    working_dir: &str,
    args: Vec<String>,
    in_flatpak: bool,
) -> (PathBuf, Vec<String>) {
    let mut fp_args = Vec::with_capacity(args.len() + 3);
    fp_args.push("run".to_string());
    if let Some(dir) = irori_core_io::flatpak::resolve_cwd(flatpak_id, working_dir) {
        fp_args.push(format!("--cwd={}", dir.display()));
    }
    fp_args.push(flatpak_id.to_string());
    fp_args.extend(args);
    if in_flatpak {
        let mut host_args = Vec::with_capacity(fp_args.len() + 2);
        host_args.push("--host".to_string());
        host_args.push("flatpak".to_string());
        host_args.extend(fp_args);
        (PathBuf::from("flatpak-spawn"), host_args)
    } else {
        (PathBuf::from("flatpak"), fp_args)
    }
}

pub(crate) fn apply_preview_bypass(
    game: &irori_core::GameInfo,
    settings: &mut irori_settings_schema::GameSettings,
) {
    if !settings.bypass_launcher
        || !settings.target_exe.trim().is_empty()
        || game.runner() == irori_core::Runner::Emulation
        || game.browser_url.is_some()
        || game.flatpak_app_id.is_some()
        || game.ms_store_aumid.is_some()
    {
        return;
    }
    let Some(install_dir) = game.install_path() else {
        return;
    };
    let platform = game
        .installed_platform()
        .unwrap_or(InstallPlatform::Windows);
    let store_exe = game
        .install
        .as_ref()
        .and_then(|i| irori_services::resolve_game_exe_path(&i.executable, Some(&install_dir)));
    let Some(action) = irori_core_io::launcher_bypass::resolve_launcher_bypass(
        &install_dir,
        store_exe.as_deref(),
        platform,
        &game.title,
    ) else {
        return;
    };
    match action {
        irori_core_io::launcher_bypass::LauncherBypassAction::DirectExecutable {
            direct_absolute,
            ..
        } => {
            settings.target_exe = direct_absolute.to_string_lossy().into_owned();
        }
        irori_core_io::launcher_bypass::LauncherBypassAction::SkipFlag { flag, .. } => {
            settings.launcher_args =
                irori_core_io::launcher_bypass::append_skip_flag(&settings.launcher_args, flag);
        }
    }
}

impl Svc {
    /// How `id`'s next launch starts (see the module notes).
    pub(crate) async fn how_it_starts(&self, id: &GameId) -> Result<HowItStarts> {
        let game = self.game(id).context("unknown game")?;
        if !self.store_manages_installs_directly(&id.runner) {
            return Ok(HowItStarts {
                handed_over: true,
                ..Default::default()
            });
        }
        let app = self.settings.app();
        let mut settings = self.settings.game(id);
        if settings.bypass_launcher && settings.target_exe.trim().is_empty() {
            let g = game.clone();
            let mut s = settings.clone();
            if let Ok(updated) = self
                .spawn_blocking(move || {
                    apply_preview_bypass(&g, &mut s);
                    s
                })
                .await
            {
                settings = updated;
            }
        }
        let offline = settings.offline_mode || !self.is_online();
        if let Some(store) = self.store(&id.runner)
            && store
                .delegates_launch(&id.app_name, &settings, offline)
                .await
        {
            return Ok(HowItStarts {
                handed_over: true,
                ..Default::default()
            });
        }
        if let Some(aumid) = game.ms_store_aumid.as_deref() {
            return Ok(ms_store_preview(aumid));
        }
        let platform = game
            .installed_platform()
            .unwrap_or(InstallPlatform::Windows);
        settings.sandbox = if game.flatpak_app_id.is_some() {
            irori_settings_schema::SandboxSettings::default()
        } else {
            self.sandbox_of(id)
        };
        let target = Target {
            id,
            game: &game,
            platform,
        };
        let mut preview = irori_runtime::preview_launch(&app, &settings, target).await?;
        // What the launch adds for ReShade, mods, and controller remaps, read the same way.
        let mut env: std::collections::BTreeMap<String, String> = preview.env.into_iter().collect();
        if !preview.runner.is_empty() {
            self.0.apply_wine_env_hooks(id, &game, &mut env).await;
        }
        if let Some(sdl_cfg) = app
            .controller
            .sdl_gamecontrollerconfig_for_override(Some(settings.controller_profile.as_str()))
        {
            irori_settings_schema::controller_prefs::merge_sdl_gamecontrollerconfig(
                &mut env, &sdl_cfg,
            );
        }
        preview.env = env.into_iter().collect();
        let windows = platform == InstallPlatform::Windows && !preview.without_wine;
        let mut args = split_program_args(windows, &settings.launcher_args);
        if let Some(flatpak_id) = game.flatpak_app_id.as_deref() {
            let (program, fp_args) = flatpak_preview_command(
                flatpak_id,
                &settings.working_dir,
                args,
                irori_core_io::host::is_flatpak(),
            );
            preview
                .wrappers
                .retain(|w| !irori_core_io::flatpak::is_mangohud_wrapper(w));
            preview.sandboxed = false;
            return Ok(assemble(preview, Some(program), None, fp_args));
        }
        let mut program = irori_runtime::without_wine::launch_program(&settings, &game);
        // An Intel Mac program goes through Rosetta, as the launch does.
        let mut rosetta = false;
        if platform == InstallPlatform::Mac
            && cfg!(all(target_os = "macos", target_arch = "aarch64"))
            && let Some(p) = program.clone()
        {
            let (folder, force) = (game.install_path(), settings.rosetta);
            let spec = irori_core::CommandSpec::new(p).args(args.clone());
            let (spec, wrapped) = self
                .spawn_blocking(move || {
                    irori_runtime::rosetta::wrap(spec, folder.as_deref(), force)
                })
                .await?;
            if wrapped {
                rosetta = true;
                program = Some(spec.program.clone());
                args = spec
                    .args
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect();
            }
        }
        let folder = game.install.as_ref().map(|i| i.install_path.as_str());
        let mut how = assemble(preview, program, folder, args);
        how.rosetta = rosetta;
        Ok(how)
    }
}

#[cfg(test)]
#[path = "how_it_starts_tests.rs"]
mod tests;

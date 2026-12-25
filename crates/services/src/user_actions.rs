//! Running the actions the user added beside a game's Play button
//! (`iroriActions`, [`irori_core::UserAction`]): links go to the program the
//! system opens them with, programs start as programs of this computer or,
//! outside Windows, in the game's Wine prefix. An action that counts as
//! playing holds the game's Playing status while it runs and adds its time
//! to the game's playtime and session history, like a session Irori started.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::process::{self, CommandSpec};
use irori_core::{GameId, HostPlatform, InstallPlatform, Runner, StatusKind, UserAction};

use crate::Backend;

/// How an action starts.
#[derive(Debug, Clone)]
pub enum ActionRun {
    /// Hand the link to the system's opener.
    Link(String),
    /// Run with the game's Wine or Proton in its prefix: the program, then
    /// its arguments.
    InPrefix(Vec<String>),
    /// Run as a program of this computer.
    Program(CommandSpec),
}

/// How `action` starts on `host`. A program in the prefix reads Windows
/// quoting, backslashes included; a program of this computer is started
/// from its own folder.
pub(crate) fn plan(action: &UserAction, host: HostPlatform) -> Result<ActionRun> {
    ensure!(action.is_set(), "The action has nothing to run");
    let target = action.target.trim();
    if action.is_link() {
        return Ok(ActionRun::Link(target.to_string()));
    }
    let file = irori_core::paths::expand_home(target);
    if action.in_prefix && host != HostPlatform::Windows {
        let mut argv = vec![file.to_string_lossy().into_owned()];
        argv.extend(process::split_windows_args(&action.args));
        return Ok(ActionRun::InPrefix(argv));
    }
    let spec = process::program_command(&file).args(process::split_args(&action.args));
    let spec = match file
        .parent()
        .filter(|p| file.is_absolute() && !p.as_os_str().is_empty())
    {
        Some(dir) => spec.cwd(dir),
        None => spec,
    };
    Ok(ActionRun::Program(spec))
}

/// The command that hands `url` to the program the system opens it with;
/// inside the Flatpak, the host's.
fn open_url(url: &str) -> CommandSpec {
    let local = if cfg!(target_os = "macos") {
        CommandSpec::new("/usr/bin/open").arg(url)
    } else if cfg!(windows) {
        CommandSpec::new("rundll32.exe")
            .arg("url.dll,FileProtocolHandler")
            .arg(url)
    } else {
        CommandSpec::new("xdg-open").arg(url)
    };
    irori_core::host::command(local)
}

impl Backend {
    /// Run the `index`-th action of `id`. Returns once it has started; an
    /// action that counts as playing keeps the game's Playing status until
    /// it exits.
    pub async fn run_user_action(&self, id: &GameId, index: usize) -> Result<()> {
        let settings = self.settings.game(id);
        let action = settings
            .actions
            .get(index)
            .cloned()
            .context("This action is no longer in the game's settings")?;
        let game = self
            .game(id)
            .context("The game is no longer in the library")?;
        let counts = action.counts_as_playing && !action.is_link();
        if counts {
            ensure!(
                !self.statuses.is_busy(id),
                "{} is busy; wait until it is done",
                game.title
            );
        }
        let run = plan(&action, HostPlatform::current())?;
        tracing::info!("running the action {} of {id}", action.label());
        match run {
            ActionRun::Link(url) => process::open_detached(&open_url(&url))
                .await
                .with_context(|| format!("Could not open {url}")),
            ActionRun::Program(spec) => {
                let hint = (action.looks_like_windows() && prefix_backend(&game).is_some())
                    .then_some(" Enable \"Run in the game's Wine prefix\" for Windows programs.");
                self.spawn_action_process(id, &action.label(), &spec, counts, hint)
            }
            ActionRun::InPrefix(argv) => {
                let Some(backend_kind) = prefix_backend(&game) else {
                    bail!("{} doesn't run through Wine", game.title);
                };
                let (program, program_args) = argv
                    .split_first()
                    .context("The action has nothing to run")?;
                ensure!(
                    tokio::fs::metadata(program)
                        .await
                        .is_ok_and(|m| m.is_file()),
                    "{program} was not found"
                );
                match backend_kind {
                    PrefixBackend::Irori => {
                        let (b, id, label) = (self.clone(), id.clone(), action.label());
                        let started = counts.then(|| self.begin_action_session(&id));
                        self.spawn(async move {
                            if let Err(e) = b.run_in_prefix(&id, argv).await {
                                tracing::warn!("the action {label} of {id}: {e:#}");
                            }
                            if let Some(started) = started {
                                b.end_action_session(&id, started);
                            }
                        });
                        Ok(())
                    }
                    PrefixBackend::SteamProton => {
                        let steam_dir = irori_runtime::locations::steam_path(&self.settings.app());
                        let candidates = irori_runtime::protontricks::prefix_candidates(
                            game.install_path().as_deref(),
                            &steam_dir,
                            &id.app_name,
                        );
                        let prefix_exists = has_any_dir(&candidates).await;
                        let launcher = if prefix_exists {
                            self.spawn_blocking(irori_runtime::protontricks::launch_command)
                                .await?
                        } else {
                            None
                        };
                        let spec = build_steam_prefix_spec(
                            &game.title,
                            &id.app_name,
                            &steam_dir,
                            Path::new(program),
                            program_args,
                            prefix_exists,
                            launcher,
                        )?;
                        self.spawn_action_process(id, &action.label(), &spec, counts, None)
                    }
                }
            }
        }
    }

    fn spawn_action_process(
        &self,
        id: &GameId,
        label: &str,
        spec: &CommandSpec,
        counts: bool,
        error_hint: Option<&str>,
    ) -> Result<()> {
        let mut child = process::spawn(spec, None).with_context(|| match error_hint {
            Some(hint) => format!("Could not start {label}.{hint}"),
            None => format!("Could not start {label}"),
        })?;
        let started = counts.then(|| self.begin_action_session(id));
        let (b, id, label) = (self.clone(), id.clone(), label.to_string());
        self.spawn(async move {
            match child.wait().await {
                Ok(status) if !status.success() => {
                    tracing::warn!("the action {label} of {id} exited with {status}");
                }
                Err(e) => {
                    tracing::warn!("waiting for the action {label} of {id}: {e:#}");
                }
                Ok(_) => {}
            }
            if let Some(started) = started {
                b.end_action_session(&id, started);
            }
        });
        Ok(())
    }

    /// Mark `id` as playing, for an action that counts as playing.
    fn begin_action_session(&self, id: &GameId) -> (std::time::Instant, String) {
        self.statuses.set(id, StatusKind::Playing);
        self.userdata
            .record_launch(id, self.settings.app().max_recent_games as usize);
        (std::time::Instant::now(), irori_core::util::now_rfc3339())
    }

    /// Add the action's time to the game's playtime and history.
    fn end_action_session(&self, id: &GameId, (started, started_at): (std::time::Instant, String)) {
        let seconds = started.elapsed().as_secs();
        {
            // Sync sees both or neither.
            let _playtime = self.lock_playtime_guards();
            let session = crate::sessions::Session {
                game: id.key(),
                started: started_at,
                seconds,
                crashed: false,
                exit_code: None,
            };
            if let Err(e) = crate::sessions::append(&session) {
                tracing::warn!("recording the action's session of {id}: {e:#}");
            }
            // After the history, so screens redrawn for the new playtime
            // also count the new session.
            self.userdata.record_session(id, seconds);
        }
        self.statuses.clear(id);
    }
}

/// Which runtime handles a game's prefix actions on the current host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrefixBackend {
    /// A Windows build run in an Irori-managed Wine or Proton prefix.
    Irori,
    /// A Steam game running through Proton on Linux (`protontricks-launch`).
    SteamProton,
}

fn prefix_backend(game: &irori_core::GameInfo) -> Option<PrefixBackend> {
    prefix_backend_on(game, HostPlatform::current())
}

fn prefix_backend_on(game: &irori_core::GameInfo, host: HostPlatform) -> Option<PrefixBackend> {
    if host == HostPlatform::Windows {
        return None;
    }
    let platform = game
        .installed_platform()
        .unwrap_or(InstallPlatform::Windows);
    if !host.needs_wine(platform) {
        return None;
    }
    if game.runner().manages_installs() {
        Some(PrefixBackend::Irori)
    } else if game.runner() == Runner::Steam && host == HostPlatform::Linux {
        Some(PrefixBackend::SteamProton)
    } else {
        None
    }
}

async fn has_any_dir(paths: &[PathBuf]) -> bool {
    for path in paths {
        if tokio::fs::metadata(path)
            .await
            .is_ok_and(|meta| meta.is_dir())
        {
            return true;
        }
    }
    false
}

fn build_steam_prefix_spec(
    title: &str,
    app_id: &str,
    steam_dir: &Path,
    program: &Path,
    program_args: &[String],
    prefix_exists: bool,
    launcher: Option<Vec<String>>,
) -> Result<CommandSpec> {
    if !prefix_exists {
        bail!(
            "Steam hasn't made a Proton prefix for {title} yet. Play it once with Proton in Steam first."
        );
    }
    let launcher = launcher.with_context(|| {
        format!(
            "Protontricks isn't installed. Install it with your package manager or from Flathub ({}).",
            irori_runtime::protontricks::FLATPAK_ID
        )
    })?;
    irori_runtime::protontricks::launch_spec(launcher, steam_dir, app_id, program, program_args)
        .context("Protontricks isn't installed")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(target: &str, args: &str, in_prefix: bool) -> UserAction {
        UserAction {
            target: target.into(),
            args: args.into(),
            in_prefix,
            ..Default::default()
        }
    }

    #[test]
    fn links_programs_and_prefix_programs_start_their_own_way() {
        assert!(matches!(
            plan(&action("https://example.org/wiki", "", true), HostPlatform::Linux).unwrap(),
            ActionRun::Link(url) if url == "https://example.org/wiki"
        ));
        let ActionRun::InPrefix(argv) = plan(
            &action(r"C:\Tools\Map.exe", r#"--level "C:\Maps\one.map""#, true),
            HostPlatform::Linux,
        )
        .unwrap() else {
            panic!("in the prefix")
        };
        assert_eq!(argv, [r"C:\Tools\Map.exe", "--level", r"C:\Maps\one.map"]);
        // Windows runs Windows programs itself.
        let native = plan(&action("/opt/tool", "a 'b c'", true), HostPlatform::Windows).unwrap();
        assert!(matches!(native, ActionRun::Program(_)));
        // An absolute path on this system: `/opt/…` isn't one on Windows.
        let dir = std::env::temp_dir().join("r2");
        let program = dir.join("r2modman");
        let ActionRun::Program(spec) = plan(
            &action(&program.to_string_lossy(), "--game ror2", false),
            HostPlatform::Linux,
        )
        .unwrap() else {
            panic!("a program")
        };
        assert_eq!(spec.program, program);
        assert_eq!(spec.cwd.as_deref(), Some(dir.as_path()));
        assert!(plan(&action(" ", "", false), HostPlatform::Linux).is_err());
    }

    #[test]
    fn steam_proton_games_use_steam_prefix_backend_on_linux_only() {
        let steam_proton = irori_core::GameInfo {
            runner: Some(Runner::Steam),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            prefix_backend_on(&steam_proton, HostPlatform::Linux),
            Some(PrefixBackend::SteamProton)
        );
        assert_eq!(prefix_backend_on(&steam_proton, HostPlatform::Mac), None);
        assert_eq!(
            prefix_backend_on(&steam_proton, HostPlatform::Windows),
            None
        );

        let steam_native = irori_core::GameInfo {
            install: Some(irori_core::InstalledInfo {
                platform: InstallPlatform::Linux,
                ..Default::default()
            }),
            ..steam_proton.clone()
        };
        assert_eq!(prefix_backend_on(&steam_native, HostPlatform::Linux), None);

        let gog_win = irori_core::GameInfo {
            runner: Some(Runner::Gog),
            ..steam_proton.clone()
        };
        assert_eq!(
            prefix_backend_on(&gog_win, HostPlatform::Linux),
            Some(PrefixBackend::Irori)
        );
        assert_eq!(prefix_backend_on(&gog_win, HostPlatform::Windows), None);

        let launcher_game = irori_core::GameInfo {
            runner: Some(Runner::Launchers),
            ..steam_proton
        };
        assert_eq!(prefix_backend_on(&launcher_game, HostPlatform::Linux), None);
    }

    #[test]
    fn steam_prefix_spec_reports_missing_prefix_or_protontricks() {
        let steam_dir = Path::new("/home/u/.local/share/Steam");
        let program = std::env::temp_dir().join("smf").join("Mod Manager.exe");

        let missing_pfx = build_steam_prefix_spec(
            "HITMAN World of Assassination",
            "1659040",
            steam_dir,
            &program,
            &[],
            false,
            Some(vec!["/usr/bin/protontricks-launch".into()]),
        )
        .unwrap_err();
        assert!(missing_pfx.to_string().contains("Proton prefix"));

        let missing_pt = build_steam_prefix_spec(
            "HITMAN World of Assassination",
            "1659040",
            steam_dir,
            &program,
            &[],
            true,
            None,
        )
        .unwrap_err();
        assert!(
            missing_pt
                .to_string()
                .contains("Protontricks isn't installed")
        );

        let spec = build_steam_prefix_spec(
            "HITMAN World of Assassination",
            "1659040",
            steam_dir,
            &program,
            &["--auto".into()],
            true,
            Some(vec!["/usr/bin/protontricks-launch".into()]),
        )
        .unwrap();
        assert_eq!(spec.program, Path::new("/usr/bin/protontricks-launch"));
        assert_eq!(
            spec.args,
            ["--appid", "1659040", &program.to_string_lossy(), "--auto"]
        );
        assert_eq!(
            spec.env.get("STEAM_DIR").map(String::as_str),
            Some("/home/u/.local/share/Steam")
        );
        assert_eq!(spec.cwd.as_deref(), program.parent());
    }

    #[tokio::test]
    async fn has_any_dir_finds_secondary_or_primary_compatdata() {
        let tmp = tempfile::tempdir().unwrap();
        let secondary_install = tmp.path().join("lib2/steamapps/common/HITMAN 3");
        let primary_steam = tmp.path().join("steam");
        let candidates = irori_runtime::protontricks::prefix_candidates(
            Some(&secondary_install),
            &primary_steam,
            "1659040",
        );
        assert!(!has_any_dir(&candidates).await);

        let primary_pfx = primary_steam.join("steamapps/compatdata/1659040/pfx");
        std::fs::create_dir_all(&primary_pfx).unwrap();
        assert!(has_any_dir(&candidates).await);
    }
}

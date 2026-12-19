//! Talking to the Steam client: `steam://` links for what Steam does itself
//! (install, uninstall, verify, show a game), and its program for launches
//! with arguments. When Irori runs as a Flatpak both run on the host, where
//! Steam is (`irori_core::host`). Both are started detached from Irori
//! ([`Opener`]): an opener that starts Steam would otherwise leave Steam with
//! Irori's pipes and in a game's process group.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use futures::future::BoxFuture;
use irori_core::host;
use irori_core::process::{CommandSpec, ConsoleWindow};
use parking_lot::Mutex;

/// Flatpak Steam's application ID.
const FLATPAK_ID: &str = "com.valvesoftware.Steam";

/// How long to wait for a direct Steam client invocation (`steam`, `steam.exe`,
/// `steam_osx`, Flatpak/Snap Steam, or a macOS Windows Steam bottle) to report
/// an immediate startup failure before treating it as running and detaching.
const DIRECT_LAUNCH_WAIT: Duration = Duration::from_millis(1500);

/// A command to hand a request to Steam, tagging whether it invokes Steam's own
/// client process directly (`true`) or an OS URL opener (`false`).
#[derive(Debug, Clone)]
pub(crate) struct HandoverCommand {
    pub(crate) spec: CommandSpec,
    pub(crate) direct: bool,
}

impl HandoverCommand {
    pub(crate) fn opener(spec: CommandSpec) -> Self {
        Self {
            spec,
            direct: false,
        }
    }

    pub(crate) fn direct(spec: CommandSpec) -> Self {
        Self { spec, direct: true }
    }
}

/// The command that hands `url` to the program registered for it. Inside a
/// Flatpak, [`Opener::open`] uses the sandbox's `xdg-open` (which calls
/// `org.freedesktop.portal.OpenURI`) unless host spawning is enabled.
pub(crate) fn open_url(url: &str) -> CommandSpec {
    local_open_url(url)
}

fn local_open_url(url: &str) -> CommandSpec {
    if cfg!(target_os = "macos") {
        CommandSpec::new("/usr/bin/open").arg(url)
    } else if cfg!(windows) {
        CommandSpec::new("rundll32.exe")
            .arg("url.dll,FileProtocolHandler")
            .arg(url)
    } else {
        CommandSpec::new("xdg-open").arg(url)
    }
}

/// How links and launches reach Steam.
pub(crate) enum Opener {
    /// Started detached from Irori ([`irori_core::process::open_detached`]),
    /// so a Steam it starts never depends on Irori and outlives it.
    System,
    /// Recorded and never run, for test stores: no test starts Steam.
    Recorded(Mutex<Vec<CommandSpec>>),
}

impl Opener {
    /// Run an OS URL opener `command`; an error when the opener says it couldn't.
    pub(crate) async fn open(&self, command: &CommandSpec) -> Result<()> {
        match self {
            Opener::System => {
                let effective = if command.program == Path::new("xdg-open") {
                    host::preferred_command(command.clone()).await
                } else {
                    command.clone()
                };
                irori_core::process::open_detached(&effective).await
            }
            Opener::Recorded(opened) => {
                opened.lock().push(command.clone());
                Ok(())
            }
        }
    }

    /// Run a direct Steam client `command` with a short startup-failure probe
    /// so cold-starting Steam does not block for the full URL-opener timeout.
    pub(crate) async fn open_direct(&self, command: &CommandSpec) -> Result<()> {
        match self {
            Opener::System => {
                irori_core::process::open_detached_within(command, DIRECT_LAUNCH_WAIT).await
            }
            Opener::Recorded(opened) => {
                opened.lock().push(command.clone());
                Ok(())
            }
        }
    }

    /// Try `commands` in order until one reaches Steam; the one that did.
    pub(crate) async fn hand_over(&self, commands: Vec<HandoverCommand>) -> Result<CommandSpec> {
        hand_over(
            |command| {
                Box::pin(async move {
                    if command.direct {
                        self.open_direct(&command.spec).await
                    } else {
                        self.open(&command.spec).await
                    }
                })
            },
            commands,
        )
        .await
    }

    /// Hand `url` to Steam: through the system's opener, else Steam's own
    /// program for `steam_dir`.
    pub(crate) async fn open_link(&self, steam_dir: &Path, url: &str) -> Result<()> {
        let commands = link_commands(url, steam_program(steam_dir).await);
        self.hand_over(commands).await.map(drop)
    }

    /// What a test store was asked to open, in order.
    #[cfg(test)]
    pub(crate) fn opened(&self) -> Vec<CommandSpec> {
        match self {
            Opener::System => Vec::new(),
            Opener::Recorded(opened) => opened.lock().clone(),
        }
    }
}

/// The launch plan's command once Steam has the game: Steam was already
/// handed it through the [`Opener`], so this only exits at once and the
/// session follows the game's own processes.
pub(crate) fn handed_over() -> CommandSpec {
    if cfg!(windows) {
        CommandSpec::new("cmd.exe")
            .args(["/d", "/c", "exit 0"])
            .console(irori_core::process::ConsoleWindow::Hidden)
    } else {
        CommandSpec::new("true")
    }
}

/// Note in the game's log what Steam was handed, since the launch plan's
/// own command says nothing.
pub(crate) async fn log_handover(log_file: &Path, command: &CommandSpec) {
    use tokio::io::AsyncWriteExt as _;
    let line = format!("Handed to Steam: {command}\n");
    let written = async {
        tokio::fs::OpenOptions::new()
            .append(true)
            .open(log_file)
            .await?
            .write_all(line.as_bytes())
            .await
    };
    if let Err(e) = written.await {
        tracing::debug!("writing to {}: {e}", log_file.display());
    }
}

fn is_snap_steam_dir(steam_dir: &Path) -> bool {
    let mut prev_snap = false;
    for component in steam_dir.components() {
        let s = component.as_os_str();
        if prev_snap && s == "steam" {
            return true;
        }
        prev_snap = s == "snap";
    }
    false
}

/// The Steam program for `steam_dir`, as a command to add arguments to.
/// `None` when it can't be found; `steam://` links still work then.
pub(crate) async fn steam_program(steam_dir: &Path) -> Option<CommandSpec> {
    if cfg!(target_os = "linux") {
        if steam_dir.components().any(|c| c.as_os_str() == FLATPAK_ID) {
            let flatpak = host::find_program("flatpak").await?;
            return Some(host::command(
                CommandSpec::new(flatpak).arg("run").arg(FLATPAK_ID),
            ));
        }
        if is_snap_steam_dir(steam_dir)
            && let Some(snap) = host::find_program("snap").await
        {
            return Some(host::command(
                CommandSpec::new(snap).arg("run").arg("steam"),
            ));
        }
        let steam = host::find_program("steam").await?;
        return Some(host::command(CommandSpec::new(steam)));
    }
    let candidates: Vec<PathBuf> = if cfg!(windows) {
        vec![steam_dir.join("steam.exe")]
    } else {
        vec![
            PathBuf::from("/Applications/Steam.app/Contents/MacOS/steam_osx"),
            irori_core::paths::expand_home("~/Applications/Steam.app/Contents/MacOS/steam_osx"),
        ]
    };
    candidates.into_iter().find(|p| p.is_file()).map(|p| {
        let spec = CommandSpec::new(p);
        if cfg!(windows) {
            spec.console(ConsoleWindow::Shown)
        } else {
            spec
        }
    })
}

/// The arguments a Steam game gets: the game's launch options in Irori, then
/// `extra`. They are split by the rules of the program that reads them
/// (`split_program_args`): a Windows build, which every game is on Windows
/// and a game Steam runs through Proton is elsewhere, reads Windows
/// quoting, so `C:\Users\me\saves` keeps its backslashes on every system.
pub(crate) fn game_args(
    launcher_args: &str,
    extra: &[String],
    windows_program: bool,
) -> Vec<String> {
    let mut args = irori_core::process::split_program_args(windows_program, launcher_args);
    args.extend(extra.iter().cloned());
    args
}

/// The commands that can start `app_id` with `args`, in the order to try
/// them. When `silent` is on and Steam's program is found, `-silent` precedes
/// `-applaunch` so Steam starts directly in the system tray without opening its
/// main window, falling back to `steam://` links if the binary fails or is
/// missing. When `silent` is off, launches without arguments prefer Steam's
/// `rungameid` link ([`link_commands`]) and launches with arguments use
/// `-applaunch` with the `steam://run` link as fallback.
pub(crate) async fn launch_commands(
    steam_dir: &Path,
    app_id: &str,
    args: &[String],
    silent: bool,
) -> Vec<HandoverCommand> {
    launch_commands_with(steam_program(steam_dir).await, app_id, args, silent)
}

/// [`launch_commands`], given Steam's program when found.
fn launch_commands_with(
    steam: Option<CommandSpec>,
    app_id: &str,
    args: &[String],
    silent: bool,
) -> Vec<HandoverCommand> {
    if silent {
        let fallback = if args.is_empty() {
            HandoverCommand::opener(open_url(&format!("steam://rungameid/{app_id}")))
        } else {
            HandoverCommand::opener(open_url(&run_link(app_id, args)))
        };
        return match steam {
            Some(steam) => vec![
                HandoverCommand::direct(
                    steam
                        .arg("-silent")
                        .arg("-applaunch")
                        .arg(app_id)
                        .args(args.iter()),
                ),
                fallback,
            ],
            None => vec![fallback],
        };
    }
    if args.is_empty() {
        return link_commands(&format!("steam://rungameid/{app_id}"), steam);
    }
    let link = HandoverCommand::opener(open_url(&run_link(app_id, args)));
    match steam {
        Some(steam) => vec![
            HandoverCommand::direct(steam.arg("-applaunch").arg(app_id).args(args.iter())),
            link,
        ],
        None => vec![link],
    }
}

/// The commands that can hand `url` to Steam, in the order to try them: the
/// system's opener, then Steam's own program with the link, which is what
/// Steam's desktop entry runs. The second is for systems whose opener
/// can't open `steam://` links (a default handler that is missing or names
/// a program that is gone).
pub(crate) fn link_commands(url: &str, steam: Option<CommandSpec>) -> Vec<HandoverCommand> {
    let mut commands = vec![HandoverCommand::opener(open_url(url))];
    commands.extend(steam.map(|steam| HandoverCommand::direct(steam.arg(url))));
    commands
}

/// Run `commands` with `open` in order until one hands its request over;
/// the one that did. When none does, the last one's error.
pub(crate) async fn hand_over<'a>(
    open: impl Fn(HandoverCommand) -> BoxFuture<'a, Result<()>>,
    commands: Vec<HandoverCommand>,
) -> Result<CommandSpec> {
    let mut failed = None;
    for command in commands {
        match open(command.clone()).await {
            Ok(()) => return Ok(command.spec),
            Err(e) => {
                tracing::warn!("{} didn't reach Steam: {e:#}", command.spec);
                failed = Some(e);
            }
        }
    }
    Err(failed.unwrap_or_else(|| anyhow::anyhow!("nothing can open Steam")))
}

/// Steam's `run` link for `app_id` with `args`. Each argument stays one
/// argument: the link quotes those with blanks or quotes.
fn run_link(app_id: &str, args: &[String]) -> String {
    let joined = args
        .iter()
        .map(|a| {
            if a.is_empty() || a.chars().any(|c| c.is_whitespace() || c == '"') {
                irori_core::process::windows_arg(a)
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let encoded: String = url::form_urlencoded::byte_serialize(joined.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    format!("steam://run/{app_id}//{encoded}/")
}

/// Build the launch command for `app_id` with `args` inside a configured macOS
/// Windows Steam bottle (`steam.exe [-silent] -applaunch <appid> ...`).
pub(crate) fn bottle_launch_commands(
    config: &irori_core::MacSteamBottleConfig,
    app: &irori_core::AppSettings,
    runtime: &irori_core::WineInstallation,
    app_id: &str,
    args: &[String],
) -> Result<Vec<HandoverCommand>> {
    Ok(vec![HandoverCommand::direct(
        crate::bottle::launch_game_command(config, app, runtime, app_id, args)?,
    )])
}

/// Build the command to hand `url` (`steam://install/...`, `steam://validate/...`,
/// etc.) to Windows Steam inside a configured macOS Windows Steam bottle.
pub(crate) fn bottle_link_commands(
    config: &irori_core::MacSteamBottleConfig,
    app: &irori_core::AppSettings,
    runtime: &irori_core::WineInstallation,
    url: &str,
) -> Result<Vec<HandoverCommand>> {
    Ok(vec![HandoverCommand::direct(
        crate::bottle::client_link_command(config, app, runtime, url)?,
    )])
}

/// A request to the Steam client about one game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClientLink {
    Install,
    Uninstall,
    Verify,
    Details,
}

impl ClientLink {
    pub(crate) fn url(self, app_id: &str) -> String {
        match self {
            ClientLink::Install => format!("steam://install/{app_id}"),
            ClientLink::Uninstall => format!("steam://uninstall/{app_id}"),
            ClientLink::Verify => format!("steam://validate/{app_id}"),
            ClientLink::Details => format!("steam://nav/games/details/{app_id}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(spec: &CommandSpec) -> Vec<String> {
        spec.args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[tokio::test]
    async fn launches_through_links_or_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let plain = launch_commands(dir.path(), "620", &[], false).await;
        assert_eq!(
            argv(&plain[0].spec).last().unwrap(),
            "steam://rungameid/620"
        );
        assert!(!plain[0].direct);

        let silent_plain = launch_commands(dir.path(), "620", &[], true).await;
        let v = argv(&silent_plain[0].spec);
        if steam_program(dir.path()).await.is_some() {
            assert!(silent_plain[0].direct);
            assert_eq!(&v[v.len() - 3..], ["-silent", "-applaunch", "620"]);
            assert!(!silent_plain[1].direct);
            assert_eq!(
                argv(&silent_plain[1].spec).last().unwrap(),
                "steam://rungameid/620"
            );
        } else {
            assert!(!silent_plain[0].direct);
            assert_eq!(v.last().unwrap(), "steam://rungameid/620");
        }

        let args = vec!["-novid".to_string(), "+map test".to_string()];
        let with_args = launch_commands(dir.path(), "620", &args, false).await;
        let v = argv(&with_args[0].spec);
        if steam_program(dir.path()).await.is_some() {
            assert!(with_args[0].direct);
            assert_eq!(
                &v[v.len() - 4..],
                ["-applaunch", "620", "-novid", "+map test"]
            );
        } else {
            assert_eq!(
                v.last().unwrap(),
                "steam://run/620//-novid%20%22%2Bmap%20test%22/"
            );
        }

        let silent_with_args = launch_commands(dir.path(), "620", &args, true).await;
        let v = argv(&silent_with_args[0].spec);
        if steam_program(dir.path()).await.is_some() {
            assert!(silent_with_args[0].direct);
            assert_eq!(
                &v[v.len() - 5..],
                ["-silent", "-applaunch", "620", "-novid", "+map test"]
            );
        } else {
            assert_eq!(
                v.last().unwrap(),
                "steam://run/620//-novid%20%22%2Bmap%20test%22/"
            );
        }
    }

    /// An opener that can't open `steam://` links (Zorin OS with a broken
    /// default handler: `xdg-open` exits 4) leaves the link to Steam's own
    /// program, as Steam's desktop entry would run it.
    #[tokio::test]
    async fn a_link_the_opener_refuses_goes_to_steams_program() {
        let steam = CommandSpec::new("/usr/bin/steam");
        let opener = open_url("steam://x").program;
        let tried = std::sync::Arc::new(Mutex::new(Vec::new()));
        // A fake opener refusing every command of `refused`, noting each.
        let refusing = |refused: std::path::PathBuf| {
            let tried = tried.clone();
            move |command: HandoverCommand| -> BoxFuture<'static, Result<()>> {
                tried.lock().push(command.clone());
                let refuses = command.spec.program == refused;
                Box::pin(async move {
                    if refuses {
                        anyhow::bail!("it couldn't open it (exit status: 4)")
                    }
                    Ok(())
                })
            }
        };

        let commands = launch_commands_with(Some(steam.clone()), "620", &[], false);
        let used = hand_over(refusing(opener.clone()), commands).await.unwrap();
        assert_eq!(used.program, steam.program);
        assert_eq!(argv(&used), ["steam://rungameid/620"]);
        assert_eq!(tried.lock().len(), 2);

        // A working opener is the only one asked when silent is off.
        tried.lock().clear();
        let commands = launch_commands_with(Some(steam.clone()), "620", &[], false);
        let used = hand_over(refusing("nothing".into()), commands)
            .await
            .unwrap();
        assert_eq!(used.program, opener);
        assert_eq!(tried.lock().len(), 1);

        // Silent mode tries Steam directly with `-silent -applaunch` first, and
        // falls back to `steam://rungameid/<id>` when Steam's program refuses.
        tried.lock().clear();
        let commands = launch_commands_with(Some(steam.clone()), "620", &[], true);
        let used = hand_over(refusing("nothing".into()), commands)
            .await
            .unwrap();
        assert_eq!(used.program, steam.program);
        assert_eq!(argv(&used), ["-silent", "-applaunch", "620"]);
        assert_eq!(tried.lock().len(), 1);
        assert!(tried.lock()[0].direct);

        tried.lock().clear();
        let commands = launch_commands_with(Some(steam.clone()), "620", &[], true);
        let used = hand_over(refusing(steam.program.clone()), commands)
            .await
            .unwrap();
        assert_eq!(used.program, opener);
        assert_eq!(argv(&used).last().unwrap(), "steam://rungameid/620");
        assert_eq!(tried.lock().len(), 2);
        assert!(!tried.lock()[1].direct);

        // Without Steam's program the opener's refusal is the error.
        let commands = launch_commands_with(None, "620", &[], false);
        let e = hand_over(refusing(opener.clone()), commands)
            .await
            .unwrap_err();
        assert!(format!("{e:#}").contains("exit status: 4"), "{e:#}");

        // `-applaunch` that fails falls back to the `run` link (silent on and off).
        let args = ["-novid".to_string()];
        for silent in [false, true] {
            let commands = launch_commands_with(Some(steam.clone()), "620", &args, silent);
            let used = hand_over(refusing(steam.program.clone()), commands)
                .await
                .unwrap();
            assert_eq!(argv(&used).last().unwrap(), "steam://run/620//-novid/");
        }

        // Every link has the same fallback.
        let link = link_commands("steam://validate/70", Some(steam.clone()));
        assert_eq!(link.len(), 2);
        assert!(!link[0].direct);
        assert!(link[1].direct);
        assert_eq!(argv(&link[1].spec), ["steam://validate/70"]);
    }

    #[test]
    fn snap_steam_dir_detection_matches_only_snap_steam() {
        assert!(is_snap_steam_dir(Path::new(
            "/home/u/snap/steam/common/.local/share/Steam"
        )));
        assert!(!is_snap_steam_dir(Path::new("/home/u/.local/share/Steam")));
        assert!(!is_snap_steam_dir(Path::new(
            "/home/u/.var/app/com.valvesoftware.Steam/data/Steam"
        )));
    }

    /// Launch options with a Windows path and a quoted value, as a user
    /// types them for a Windows build.
    const OPTIONS: &str = r#"-savedir C:\Users\me\saves "+connect 10.0.0.2:27015""#;

    fn expected() -> Vec<String> {
        [
            "-savedir",
            r"C:\Users\me\saves",
            "+connect 10.0.0.2:27015",
            "-novid",
        ]
        .map(String::from)
        .to_vec()
    }

    #[test]
    fn windows_builds_get_their_launch_options_as_written_everywhere() {
        let extra = ["-novid".to_string()];
        let args = game_args(OPTIONS, &extra, true);
        assert_eq!(args, expected());
        // The command line steam.exe gets on Windows, and the one Steam's
        // program gets elsewhere, carry the same arguments (with `-silent`
        // placed before `-applaunch` so it stays a Steam client flag).
        let windows = launch_commands_with(
            Some(CommandSpec::new(r"C:\Program Files (x86)\Steam\steam.exe")),
            "620",
            &args,
            true,
        )
        .remove(0)
        .spec;
        let linux =
            launch_commands_with(Some(CommandSpec::new("/usr/bin/steam")), "620", &args, true)
                .remove(0)
                .spec;
        assert_eq!(
            windows.program,
            std::path::PathBuf::from(r"C:\Program Files (x86)\Steam\steam.exe")
        );
        let mut want = vec![
            "-silent".to_string(),
            "-applaunch".to_string(),
            "620".to_string(),
        ];
        want.extend(expected());
        assert_eq!(argv(&windows), want);
        assert_eq!(argv(&linux), want);
        // Quoted the way Windows programs read their command line, each
        // argument comes back whole.
        let command_line = argv(&windows)
            .iter()
            .map(|a| irori_core::process::windows_arg(a))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(
            irori_core::process::split_program_args(true, &command_line),
            want
        );
        // A native build reads this system's quoting.
        if !cfg!(windows) {
            assert_eq!(game_args("-x 'two words'", &[], false), ["-x", "two words"]);
        }
    }

    #[test]
    fn the_link_keeps_each_argument_whole() {
        let link = launch_commands_with(None, "620", &expected(), true)
            .remove(0)
            .spec;
        let link = argv(&link).last().unwrap().clone();
        let encoded = link
            .strip_prefix("steam://run/620//")
            .and_then(|l| l.strip_suffix('/'))
            .unwrap();
        let joined: String = url::form_urlencoded::parse(format!("a={encoded}").as_bytes())
            .next()
            .unwrap()
            .1
            .into_owned();
        assert_eq!(
            irori_core::process::split_program_args(true, &joined),
            expected()
        );
    }

    #[test]
    fn links_name_the_app() {
        assert_eq!(ClientLink::Install.url("70"), "steam://install/70");
        assert_eq!(ClientLink::Uninstall.url("70"), "steam://uninstall/70");
        assert_eq!(ClientLink::Verify.url("70"), "steam://validate/70");
        assert_eq!(
            ClientLink::Details.url("70"),
            "steam://nav/games/details/70"
        );
    }
}

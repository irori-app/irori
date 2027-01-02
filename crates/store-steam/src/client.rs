//! Talking to the Steam client: `steam://` links for what Steam does itself
//! (install, uninstall, verify, show a game), and its program for launches
//! with arguments. When Irori runs as a Flatpak both run on the host, where
//! Steam is (`irori_core_io::host`). Both are started detached from Irori
//! ([`Opener`]): an opener that starts Steam would otherwise leave Steam with
//! Irori's pipes and in a game's process group.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use futures::future::BoxFuture;
use irori_core::cmd_spec::{CommandSpec, ConsoleWindow};
use irori_core_io::host;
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
    /// Started detached from Irori ([`irori_core_io::process::open_detached`]),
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
                irori_core_io::process::open_detached(&effective).await
            }
            Opener::Recorded(opened) => {
                opened.lock().push(command.clone());
                Ok(())
            }
        }
    }

    /// Run a direct Steam client `command` with a short startup-failure probe
    /// so cold-starting Steam does not block for the full URL-opener timeout.
    /// When `-silent` is requested, a non-zero exit code from Steam's wrapper
    /// script after IPC handover is not treated as a failure so we do not fall
    /// back to an OS `steam://` opener that drops `-silent`.
    pub(crate) async fn open_direct(&self, command: &CommandSpec) -> Result<()> {
        match self {
            Opener::System => {
                let is_silent = command
                    .args
                    .iter()
                    .any(|a| a.to_string_lossy().eq_ignore_ascii_case("-silent"));
                if is_silent {
                    irori_core_io::process::start_detached_within(command, DIRECT_LAUNCH_WAIT)
                        .await
                        .map(|_| ())
                } else {
                    irori_core_io::process::open_detached_within(command, DIRECT_LAUNCH_WAIT).await
                }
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
    /// program for `steam_dir`. When `client_args` is non-empty and Steam's
    /// program is found, the program is tried first so the flags reach Steam.
    pub(crate) async fn open_link(
        &self,
        steam_dir: &Path,
        url: &str,
        client_args: &[String],
    ) -> Result<()> {
        let steam = steam_program(steam_dir).await;
        let has_steam = steam.is_some();
        let commands = link_commands(url, steam, client_args);
        self.hand_over(commands).await.map(drop).inspect_err(|_| {
            if !has_steam {
                tracing::warn!(
                    steam_dir = %steam_dir.display(),
                    "no Steam executable found for fallback after link handover failed"
                );
            }
        })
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
            .console(irori_core::cmd_spec::ConsoleWindow::Hidden)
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

/// Parse configured extra Steam client flags using the host OS quoting rules.
#[cfg(test)]
pub(crate) fn client_args(raw: &str) -> Vec<String> {
    irori_core::cmd_spec::split_args(raw)
}

/// Whether `args` already contains `flag` (case-insensitive).
pub(crate) fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a.eq_ignore_ascii_case(flag))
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
    let mut args = irori_core::cmd_spec::split_program_args(windows_program, launcher_args);
    args.extend(extra.iter().cloned());
    args
}

/// The commands that can start `app_id` with `args`, in the order to try
/// them. When `client_args` is non-empty and Steam's program is found, Steam is
/// invoked directly first so flags like `-steamchina` reach the client instead
/// of being dropped by the OS `steam://` handler. When `silent` is on and
/// Steam's program is found, `-silent` precedes `-applaunch` (unless already
/// present in `client_args`) so Steam starts in the system tray without opening
/// its main window, falling back to `steam://` links if the binary fails or is
/// missing. When `silent` and `client_args` are both empty, launches without
/// arguments prefer Steam's `rungameid` link ([`link_commands`]) and launches
/// with arguments use `-applaunch` with the `steam://run` link as fallback.
pub(crate) async fn launch_commands(
    steam_dir: &Path,
    app_id: &str,
    args: &[String],
    silent: bool,
    client_args: &[String],
) -> Vec<HandoverCommand> {
    let standalone_linux =
        cfg!(target_os = "linux") && irori_core::platform::in_standalone_session();
    launch_commands_with(
        steam_program(steam_dir).await,
        app_id,
        args,
        silent || standalone_linux,
        client_args,
    )
}

/// [`launch_commands`], given Steam's program when found.
fn launch_commands_with(
    steam: Option<CommandSpec>,
    app_id: &str,
    args: &[String],
    silent: bool,
    client_args: &[String],
) -> Vec<HandoverCommand> {
    if !silent && args.is_empty() && client_args.is_empty() {
        return link_commands(&format!("steam://rungameid/{app_id}"), steam, &[]);
    }
    let fallback = if args.is_empty() {
        HandoverCommand::opener(open_url(&format!("steam://rungameid/{app_id}")))
    } else {
        HandoverCommand::opener(open_url(&run_link(app_id, args)))
    };
    match steam {
        Some(steam) => {
            let mut cmd = steam.args(client_args.iter());
            if silent && !has_flag(client_args, "-silent") {
                cmd = cmd.arg("-silent");
            }
            vec![
                HandoverCommand::direct(cmd.arg("-applaunch").arg(app_id).args(args.iter())),
                fallback,
            ]
        }
        None => vec![fallback],
    }
}

/// Build the command to relaunch Steam silently in the background with any
/// configured `client_args`, avoiding a duplicate `-silent` flag.
pub(crate) fn relaunch_silent_command(steam: CommandSpec, client_args: &[String]) -> CommandSpec {
    let mut cmd = steam.args(client_args.iter());
    if !has_flag(client_args, "-silent") {
        cmd = cmd.arg("-silent");
    }
    cmd
}

/// The commands that can hand `url` to Steam, in the order to try them.
/// Without `client_args`, tries the system's opener first, then Steam's own
/// program with the link, which is what Steam's desktop entry runs (fallback
/// for systems whose opener cannot open `steam://` links). With `client_args`,
/// tries Steam's own program first so flags like `-steamchina` are preserved.
pub(crate) fn link_commands(
    url: &str,
    steam: Option<CommandSpec>,
    client_args: &[String],
) -> Vec<HandoverCommand> {
    let opener = HandoverCommand::opener(open_url(url));
    if !client_args.is_empty()
        && let Some(steam) = steam
    {
        return vec![
            HandoverCommand::direct(steam.args(client_args.iter()).arg(url)),
            opener,
        ];
    }
    let mut commands = vec![opener];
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
                irori_core::cmd_spec::windows_arg(a)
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
    config: &irori_settings_schema::MacSteamBottleConfig,
    app: &irori_settings_schema::AppSettings,
    runtime: &irori_settings_schema::WineInstallation,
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
    config: &irori_settings_schema::MacSteamBottleConfig,
    app: &irori_settings_schema::AppSettings,
    runtime: &irori_settings_schema::WineInstallation,
    url: &str,
) -> Result<Vec<HandoverCommand>> {
    Ok(vec![HandoverCommand::direct(
        crate::bottle::client_link_command(config, app, runtime, url)?,
    )])
}

fn contains_launch_args(line: &str, args: &[String], windows: bool) -> bool {
    let tail = line.split_once("%command%").map_or(line, |(_, tail)| tail);
    let saved = irori_core::cmd_spec::split_program_args(windows, tail);
    !args.is_empty() && saved.windows(args.len()).any(|w| w == args)
}

impl crate::SteamStore {
    /// Do not pass an argument sequence twice after it was applied to Steam.
    pub(crate) async fn launch_args_once(
        &self,
        app: &str,
        configured: &str,
        extra: &[String],
        windows: bool,
    ) -> Vec<String> {
        let args = game_args(configured, extra, windows);
        let count = args.len().saturating_sub(extra.len());
        if count > 0
            && let Ok(state) = self.launch_options(app).await
            && let Some(line) = state.line.as_deref()
            && state
                .record
                .as_ref()
                .is_some_and(|r| r.applied == state.line)
            && let Some(prefix) = args.get(..count)
            && contains_launch_args(line, prefix, windows)
        {
            return extra.to_vec();
        }
        args
    }

    /// Effective extra arguments configured for the Steam client executable,
    /// combining the dedicated Steam China toggle and freeform launch flags.
    pub(crate) fn steam_client_args(&self) -> Vec<String> {
        (self.settings)().effective_steam_client_args(cfg!(windows))
    }

    /// Apply only to the version the caller reviewed. Returns false only if
    /// the write was verified but Steam could not be restarted.
    pub async fn apply_checked_launch_options(
        &self,
        app_id: &str,
        edit: irori_settings_schema::steam_sync::SteamEdit,
        restart: bool,
    ) -> Result<bool> {
        let _guard = self
            .account_ops
            .try_lock()
            .map_err(|_| anyhow::anyhow!("Steam is busy"))?;
        let current = self.launch_options(app_id).await?;
        anyhow::ensure!(
            current.matches_source(&edit.expected),
            "Steam launch options changed before apply"
        );
        let close = current.steam_running && restart;
        if current.steam_running {
            anyhow::ensure!(
                close && current.can_close_steam,
                "Steam must be closed first"
            );
            anyhow::ensure!(
                self.active_watches
                    .load(std::sync::atomic::Ordering::SeqCst)
                    == 0,
                "Steam game running"
            );
            self.close_steam().await?;
        }
        let write: Result<()> = async {
            let before = self.launch_options(app_id).await?;
            anyhow::ensure!(
                !before.steam_running && before.matches_source(&edit.expected),
                "Steam settings changed during exit"
            );
            if let Some(line) = edit.launch {
                crate::compat::persist_launch(
                    &self.files.config_root,
                    app_id,
                    before,
                    line.clone(),
                    edit.managed,
                )
                .await?;
                let observed = self.launch_options(app_id).await?;
                anyhow::ensure!(
                    observed.account_file == current.account_file && observed.line == line,
                    "Steam launch options changed during apply"
                );
            }
            if let Some(compat) = edit.compat {
                self.set_compat_tool(app_id, compat.as_deref()).await?;
                anyhow::ensure!(
                    self.compat_tools(app_id).await?.current == compat,
                    "Steam compatibility tool changed during apply"
                );
            }
            Ok(())
        }
        .await;
        if close && let Err(error) = self.relaunch_steam_silent().await {
            tracing::warn!(%error, "Could not reopen Steam");
            write?;
            return Ok(false);
        }
        write?;
        Ok(true)
    }

    /// Start the Steam client silently in the background (`-silent`) so it
    /// returns to the system tray without opening a window or stealing focus.
    pub async fn relaunch_steam_silent(&self) -> Result<()> {
        let Some(steam) = steam_program(&self.steam_dir()).await else {
            anyhow::bail!("Steam executable was not found");
        };
        let cmd = relaunch_silent_command(steam, &self.steam_client_args());
        self.opener.open_direct(&cmd).await
    }

    /// Open a `steam://` URL in the Steam client, honoring configured client
    /// launch arguments (such as `-steamchina`) when Steam's executable is found.
    pub async fn open_client_url(&self, url: &str) -> Result<()> {
        anyhow::ensure!(
            url.starts_with("steam://"),
            "refusing non-steam:// URL: {url}"
        );
        self.opener
            .open_link(&self.steam_dir(), url, &self.steam_client_args())
            .await
    }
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
mod tests;

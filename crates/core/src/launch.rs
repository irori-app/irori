//! The contract between the runtime (Wine/Proton/wrappers), the stores (which
//! know their own launch tool flags) and the services layer (which spawns and
//! tracks the game).

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::game::LaunchOption;
use crate::process::CommandSpec;
use crate::settings::{GameSettings, WineKind};

/// How to run Windows binaries for this launch.
#[derive(Debug, Clone)]
pub struct WineLaunch {
    /// Program to execute Windows binaries: `wine`, the `proton` script, or `umu-run`.
    pub bin: PathBuf,
    /// The configured Wine/Proton build (`bin` of the settings), even when `bin` is umu-run.
    pub build_bin: PathBuf,
    pub kind: WineKind,
    pub prefix: PathBuf,
    /// Launch goes through umu-run (Proton with the Steam Linux Runtime).
    pub uses_umu: bool,
    /// Proton verb to use when `kind` is Proton without umu (`waitforexitandrun`).
    pub proton_verb: &'static str,
}

impl WineLaunch {
    /// Command prefix that runs a Windows executable: `[wine]`, `[proton, verb]` or `[umu-run]`.
    pub fn exec_prefix(&self) -> Vec<String> {
        let bin = self.bin.to_string_lossy().into_owned();
        if !self.uses_umu && self.kind == WineKind::Proton {
            vec![bin, self.proton_verb.to_string()]
        } else {
            vec![bin]
        }
    }
}

/// Everything the runtime prepared for a launch: environment, wrapper chain
/// (gamescope, user wrappers, mangohud, gamemoderun — outermost first) and the
/// Wine layer for Windows games.
///
/// `umu-run` is never part of `wrappers`: when umu is used it is
/// [`WineLaunch::bin`] with `uses_umu` set, so stores add it exactly once (as
/// the Proton wrapper of their launch tool, or as the program for direct runs).
#[derive(Debug, Clone, Default)]
pub struct LaunchEnvironment {
    pub env: BTreeMap<String, String>,
    pub env_remove: Vec<String>,
    pub wrappers: Vec<Vec<String>>,
    pub wine: Option<WineLaunch>,
    /// The game's Windows build starts a program of this system (a native
    /// replacement such as OpenJK), or its settings say not to use Wine
    /// (`iroriNoWine`): stores start the program directly, and `wine` is
    /// `None`.
    pub without_wine: bool,
}

impl LaunchEnvironment {
    /// Wrapper chain flattened into one argv prefix.
    pub fn wrapper_argv(&self) -> Vec<String> {
        self.wrappers.iter().flatten().cloned().collect()
    }
}

/// Default per-installer timeout during first-launch preparation so a stalled
/// Windows dialog cannot hang a prefix forever.
pub const DEFAULT_PREPARE_STEP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// How first-launch preparation is being driven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrepareMode {
    /// Explicitly triggered by the user (Prepare action or Play): interactive
    /// installers and Windows UAC elevation are allowed.
    #[default]
    Interactive,
    /// Triggered unattended in the background: interactive installers, Windows
    /// UAC elevation, Rosetta installs, and shared CrossOver bottles are skipped
    /// and never marked as complete.
    Background,
}

/// What the services layer hands a store to prepare a game without starting it.
#[derive(Debug, Clone)]
pub struct PrepareRequest {
    pub settings: GameSettings,
    pub environment: LaunchEnvironment,
    pub offline: bool,
    pub log_file: PathBuf,
    pub mode: PrepareMode,
    /// Per-installer wall-clock timeout.
    pub step_timeout: std::time::Duration,
}

/// Outcome of one prerequisite or prefix-preparation step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareStepOutcome {
    /// Step ran and completed cleanly.
    Installed,
    /// Prerequisite was already installed or superseded (e.g. VC++ exit 1638).
    AlreadyDone,
    /// Step was intentionally skipped (e.g. interactive step in background mode).
    Skipped { reason: String },
    /// Step failed or timed out.
    Failed { reason: String },
}

/// One recorded item inside a [`PrepareReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrepareStep {
    pub label: String,
    pub outcome: PrepareStepOutcome,
    /// Whether this step requires user interaction (e.g. EA App, Ubisoft
    /// Connect, or Windows UAC) and must not be marked complete when skipped
    /// in [`PrepareMode::Background`].
    pub interactive: bool,
}

/// Structured per-item result of preparing a game for first launch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrepareReport {
    pub steps: Vec<PrepareStep>,
    pub log_file: Option<PathBuf>,
}

impl PrepareReport {
    pub fn push(&mut self, label: impl Into<String>, outcome: PrepareStepOutcome) {
        self.steps.push(PrepareStep {
            label: label.into(),
            outcome,
            interactive: false,
        });
    }

    pub fn push_interactive_skipped(
        &mut self,
        label: impl Into<String>,
        reason: impl Into<String>,
    ) {
        self.steps.push(PrepareStep {
            label: label.into(),
            outcome: PrepareStepOutcome::Skipped {
                reason: reason.into(),
            },
            interactive: true,
        });
    }

    pub fn extend(&mut self, other: PrepareReport) {
        self.steps.extend(other.steps);
        if self.log_file.is_none() {
            self.log_file = other.log_file;
        }
    }

    pub fn has_failures(&self) -> bool {
        self.steps
            .iter()
            .any(|s| matches!(s.outcome, PrepareStepOutcome::Failed { .. }))
    }

    pub fn failed_steps(&self) -> impl Iterator<Item = &PrepareStep> {
        self.steps
            .iter()
            .filter(|s| matches!(s.outcome, PrepareStepOutcome::Failed { .. }))
    }

    pub fn skipped_interactive(&self) -> bool {
        self.steps
            .iter()
            .any(|s| s.interactive && matches!(s.outcome, PrepareStepOutcome::Skipped { .. }))
    }
}

/// Classify a Windows installer exit code into a benign [`PrepareStepOutcome`].
///
/// `0`, `3010` (`ERROR_SUCCESS_REBOOT_REQUIRED`), and `1641`
/// (`ERROR_SUCCESS_REBOOT_INITIATED`) count as [`PrepareStepOutcome::Installed`].
/// `1638` (`ERROR_PRODUCT_VERSION`: another, usually newer, version is already
/// installed) counts as [`PrepareStepOutcome::AlreadyDone`].
pub fn classify_installer_exit(code: Option<i32>) -> Option<PrepareStepOutcome> {
    match code {
        Some(0 | 3010 | 1641) => Some(PrepareStepOutcome::Installed),
        Some(1638) => Some(PrepareStepOutcome::AlreadyDone),
        _ => None,
    }
}

/// What the services layer asks a store to launch.
#[derive(Debug, Clone)]
pub struct LaunchRequest {
    pub settings: GameSettings,
    pub environment: LaunchEnvironment,
    pub option: Option<LaunchOption>,
    /// Extra arguments (from a protocol URL or the user).
    pub extra_args: Vec<String>,
    pub offline: bool,
    /// Skip the store's version check (launch outdated install).
    pub skip_version_check: bool,
    pub log_file: PathBuf,
}

/// The command a store wants run for a launch.
#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub command: CommandSpec,
    /// Seconds to wait after the launcher process exits for detached game
    /// processes in the prefix before treating the session as over.
    pub track_wineserver: bool,
    /// For games another program starts and owns (Steam): the command only
    /// hands the game over and exits, so the session lasts while this watch
    /// sees the game, and stopping goes through it.
    pub watch: Option<Arc<dyn GameWatch>>,
}

/// Follows a game that another program started. Both methods block (they may
/// look through the running processes), so callers run them off the async
/// runtime's workers.
pub trait GameWatch: Send + Sync {
    /// Whether the game runs, or is still being prepared to run (a launch-time
    /// update), right now.
    fn running(&self) -> bool;

    /// Whether an actual game process has appeared (as opposed to only a
    /// launch-time update or preparation step). Used to keep the UI in
    /// `Launching` until the game starts and to begin playtime/presence then.
    fn started(&self) -> bool {
        self.running()
    }

    /// Ask the game to quit, never the program that started it.
    fn stop(&self, force: bool);

    /// Block until the tracked game processes exit when the OS provides kernel
    /// exit notifications (`pidfd_open` on Linux). Returns `true` when it
    /// waited (or saw a tracked PID already gone) and `false` when the caller
    /// should sleep for its poll interval instead.
    fn wait_for_exit(&self, _timeout: std::time::Duration) -> bool {
        false
    }

    /// Currently live process IDs belonging to the tracked game, used for
    /// per-game audio control and window focus/minimization.
    fn live_pids(&self) -> Vec<u32> {
        Vec::new()
    }
}

/// An installed game's files weren't there when it was started: a drive not
/// mounted, a folder moved, renamed or deleted. The UI offers to point the
/// install at the files' new place, or to forget the install.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "The game files of {title} were not found{}",
    .path.as_ref().map(|p| format!(" at {}", p.display())).unwrap_or_default()
)]
pub struct GameFilesMissing {
    pub title: String,
    /// Where the files were expected, when the store records it.
    pub path: Option<PathBuf>,
}

impl GameFilesMissing {
    /// The missing files behind `error`, if that is what it is.
    pub fn of(error: &anyhow::Error) -> Option<&GameFilesMissing> {
        error.downcast_ref()
    }
}

/// The game, or the Wine build it runs in, is built for Intel Macs and this
/// Apple silicon Mac doesn't have Rosetta 2. Irori never installs it on its
/// own: the UI asks, then runs Apple's `softwareupdate --install-rosetta`
/// (`Backend::install_rosetta`) and starts the game again.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{what} is built for Intel Macs and needs Rosetta 2, which isn't installed.")]
pub struct RosettaMissing {
    /// What needs it: the game's title or the Wine build's name.
    pub what: String,
}

impl RosettaMissing {
    /// The missing Rosetta behind `error`, if that is what it is.
    pub fn of(error: &anyhow::Error) -> Option<&RosettaMissing> {
        error.downcast_ref()
    }
}

/// Why a game set to run sandboxed could not be: Irori refuses to start it
/// rather than run it without the sandbox the user asked for. The UI turns
/// it into an explanation with the way out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.problem.message())]
pub struct SandboxUnavailable {
    pub problem: SandboxProblem,
}

/// What stands in the way of the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxProblem {
    /// `bwrap` (bubblewrap) is not installed.
    Missing,
    /// Irori runs as a Flatpak, which lets no program inside it build a
    /// sandbox of its own.
    Flatpak,
    /// `bwrap` is there but the system refuses it new namespaces (user
    /// namespaces turned off or restricted). `detail` is bwrap's own error.
    Refused { detail: String },
    /// The Windows restricted sandbox account (`irori-sandbox`) has not been
    /// provisioned yet.
    NotProvisioned,
    /// The Windows sandbox account exists, but its stored password is missing
    /// or unreadable from `irori-secrets`.
    CredentialsMissing,
    /// Setting up or preparing the Windows sandbox failed.
    ProvisionFailed { detail: String },
    /// The target uses a Windows shell-link, URI dispatcher (`.lnk`, `.url`,
    /// `rundll32`), or an external launcher hand-off whose child process cannot
    /// be tracked or safely launched inside the isolated account.
    ExternalLauncher { detail: String },
    /// The sandbox is only available on Linux and Windows.
    Unsupported,
}

impl SandboxProblem {
    /// English text for logs and the command line; the UI shows its own.
    pub fn message(&self) -> String {
        match self {
            SandboxProblem::Missing => "This game is set to run in a sandbox, but bubblewrap (bwrap) isn't installed. Install the bubblewrap package, or turn the sandbox off in the game's settings.".into(),
            SandboxProblem::Flatpak => "This game is set to run in a sandbox, but the Flatpak version of Irori can't start one: Flatpak doesn't let programs inside it create sandboxes. Use Irori's native package, or turn the sandbox off in the game's settings.".into(),
            SandboxProblem::Refused { detail } => format!("This game is set to run in a sandbox, but the system doesn't let bubblewrap create one ({detail}). Allow unprivileged user namespaces, or turn the sandbox off in the game's settings."),
            SandboxProblem::NotProvisioned => "This game is set to run in a sandbox, but the Windows sandbox account (irori-sandbox) is not set up yet. Set up the Windows sandbox in Irori, or turn the sandbox off in the game's settings.".into(),
            SandboxProblem::CredentialsMissing => "This game is set to run in a sandbox, but the stored credentials for the Windows sandbox account (irori-sandbox) are missing. Set up the Windows sandbox again to reset its password, or turn the sandbox off in the game's settings.".into(),
            SandboxProblem::ProvisionFailed { detail } => format!("This game is set to run in a sandbox, but preparing the Windows sandbox failed ({detail}). Try setting up the Windows sandbox again, or turn the sandbox off in the game's settings."),
            SandboxProblem::ExternalLauncher { detail } => format!(
                "This game is set to run in a sandbox, but its target ({detail}) hands off to an external launcher or shortcut that cannot be tracked inside the Windows sandbox. Launch without the sandbox, or choose the game's real .exe in settings."
            ),
            SandboxProblem::Unsupported => "Sandboxed games are only available on Linux and Windows.".into(),
        }
    }
}

impl SandboxUnavailable {
    /// The sandbox problem behind `error`, if that is what it is.
    pub fn of(error: &anyhow::Error) -> Option<&SandboxUnavailable> {
        error.chain().find_map(|e| e.downcast_ref())
    }
}

/// Why a Microsoft Store game can't start or install, in a way the UI
/// explains with its fix. Stores return it anywhere in an `anyhow` chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.problem.message())]
pub struct XboxUnavailable {
    pub problem: XboxProblem,
}

/// What stands in the way of a Microsoft Store game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XboxProblem {
    /// The game's Wine build has no `xgameruntime.dll`: the Nexus Runtime
    /// from the Wine manager is needed.
    RuntimeMissing,
    /// Microsoft refused this device: the account's Store device limit is
    /// reached (licensing code 501).
    DeviceLimit,
}

impl XboxProblem {
    /// English text for logs and the command line; the UI shows its own.
    pub fn message(self) -> &'static str {
        match self {
            XboxProblem::RuntimeMissing => {
                "Microsoft Store games need a Wine build with xgameruntime.dll. Install the Nexus Runtime in the Wine manager and choose it for this game."
            }
            XboxProblem::DeviceLimit => {
                "Microsoft Store device limit reached. Unlink a device you no longer use at account.microsoft.com/devices/content, then try again."
            }
        }
    }
}

impl XboxUnavailable {
    pub fn new(problem: XboxProblem) -> Self {
        Self { problem }
    }

    /// The problem behind `error`, if that is what it is.
    pub fn of(error: &anyhow::Error) -> Option<&XboxUnavailable> {
        error.chain().find_map(|e| e.downcast_ref())
    }
}

/// Switching the local Steam client to the account that owns a game failed
/// because that account does not have "Remember my password" enabled in Steam
/// (either it has not signed in locally yet or `RememberPassword` is off).
/// The UI surfaces an inline 1-click "Open Steam" button on the notification.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.message())]
pub struct SteamAutoLoginRequired {
    /// Display name (or SteamID64) of the target account when known from
    /// `loginusers.vdf`; `None` when the account is not present locally.
    pub account_name: Option<String>,
}

impl SteamAutoLoginRequired {
    pub fn new(account_name: Option<String>) -> Self {
        Self { account_name }
    }

    /// The Steam auto-login problem behind `error`, if that is what it is.
    pub fn of(error: &anyhow::Error) -> Option<&SteamAutoLoginRequired> {
        error.chain().find_map(|e| e.downcast_ref())
    }

    /// Plain English explanation for logs and the command line; the UI shows
    /// its own localized text alongside a 1-click "Open Steam" action.
    pub fn message(&self) -> String {
        match self.account_name.as_deref().filter(|s| !s.is_empty()) {
            Some(name) => format!(
                "“{name}” does not have “Remember my password” enabled in Steam. Open Steam and sign in to this account with “Remember my password” checked to enable automatic switching."
            ),
            None => "Sign in to this account once in the Steam client with “Remember my password” enabled to switch to it automatically.".into(),
        }
    }
}

impl fmt::Debug for dyn GameWatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GameWatch")
    }
}

/// Returned when a game has no confirmed executable to start (missing or
/// ambiguous auto-detection), so the UI opens the ranked executable chooser
/// and retries the launch once the user picks one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.message())]
pub struct ExecutableChoiceRequired {
    pub title: String,
    /// True when multiple plausible executables were found rather than none.
    pub ambiguous: bool,
}

impl ExecutableChoiceRequired {
    pub fn missing(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ambiguous: false,
        }
    }

    pub fn ambiguous(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ambiguous: true,
        }
    }

    pub fn of(error: &anyhow::Error) -> Option<&Self> {
        error.chain().find_map(|e| e.downcast_ref())
    }

    pub fn message(&self) -> String {
        if self.ambiguous {
            format!(
                "Multiple programs could start {}. Choose which executable to launch.",
                self.title
            )
        } else {
            format!(
                "No program to start was found in {}. Choose an executable to launch.",
                self.title
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_installer_exit_codes() {
        assert_eq!(
            classify_installer_exit(Some(0)),
            Some(PrepareStepOutcome::Installed)
        );
        assert_eq!(
            classify_installer_exit(Some(3010)),
            Some(PrepareStepOutcome::Installed)
        );
        assert_eq!(
            classify_installer_exit(Some(1641)),
            Some(PrepareStepOutcome::Installed)
        );
        assert_eq!(
            classify_installer_exit(Some(1638)),
            Some(PrepareStepOutcome::AlreadyDone)
        );
        assert_eq!(classify_installer_exit(Some(1)), None);
        assert_eq!(classify_installer_exit(None), None);
    }

    #[test]
    fn prepare_report_tracks_failures_and_skipped_interactive() {
        let mut report = PrepareReport::default();
        report.push("VC++ 2022", PrepareStepOutcome::Installed);
        assert!(!report.has_failures());
        assert!(!report.skipped_interactive());

        report.push_interactive_skipped("EA App", "interactive installer skipped in background");
        assert!(report.skipped_interactive());
        assert!(!report.has_failures());

        report.push(
            "DirectX",
            PrepareStepOutcome::Failed {
                reason: "exit 1".into(),
            },
        );
        assert!(report.has_failures());
        assert_eq!(report.failed_steps().count(), 1);
    }

    #[test]
    fn sandbox_unavailable_extracts_windows_and_linux_problems_through_context() {
        let cases = [
            SandboxProblem::NotProvisioned,
            SandboxProblem::CredentialsMissing,
            SandboxProblem::ProvisionFailed {
                detail: "access denied".into(),
            },
            SandboxProblem::ExternalLauncher {
                detail: "shortcut.lnk".into(),
            },
            SandboxProblem::Missing,
            SandboxProblem::Unsupported,
        ];
        for problem in cases {
            assert!(!problem.message().is_empty());
            let err = anyhow::Error::from(SandboxUnavailable {
                problem: problem.clone(),
            })
            .context("wrapping launch error");
            let found = SandboxUnavailable::of(&err).expect("downcasts through context");
            assert_eq!(found.problem, problem);
        }
    }

    #[test]
    fn external_launcher_problem_formats_detail_and_guidance() {
        let msg = SandboxProblem::ExternalLauncher {
            detail: "game.lnk".into(),
        }
        .message();
        assert!(msg.contains("game.lnk"));
        assert!(msg.contains("without the sandbox"));
        assert!(msg.contains(".exe"));
    }
}

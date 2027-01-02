//! Pure view-state derivation: which primary action a game shows, and how a
//! DLC toggle maps onto store operations. No views or contexts, so every
//! transition is unit-tested.

use gpui_kit::SharedString;
use irori_core::{GameInfo, Runner, StatusKind};
use irori_services::{DownloadQueueSnapshot, DownloadState};
use irori_ui::i18n::t;

/// Facts about a game that decide its primary action.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActionInputs {
    pub installed: bool,
    /// The store can install it (false for owned-but-uninstallable entries).
    pub installable: bool,
    /// Needs a third-party launcher Irori cannot drive.
    pub unsupported: bool,
    /// Live status from the status registry.
    pub status: Option<StatusKind>,
    /// State of this game's entry in the download queue.
    pub download: Option<DownloadState>,
    /// The whole queue is paused.
    pub queue_paused: bool,
    pub has_update: bool,
    /// Installed files were found (always true while unknown).
    pub files_available: bool,
    /// Play was clicked and the backend has not reported `Launching` yet.
    pub launch_pending: bool,
    /// An added game whose program is gone: Locate points it at the
    /// program's new place.
    pub relocatable: bool,
    /// Read-only library source (such as PlayStation Network): tracked in Irori
    /// with no install, launch, or client actions.
    pub read_only: bool,
}

impl ActionInputs {
    /// Derive inputs from the game, its live status and the download queue.
    pub fn from_game(
        game: &GameInfo,
        status: Option<StatusKind>,
        queue: &DownloadQueueSnapshot,
        has_update: bool,
    ) -> Self {
        let id = game.id();
        let download = queue
            .active
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.state);
        Self {
            installed: game.is_installed,
            installable: game.installable || game.runner() == Runner::Sideload,
            unsupported: is_unsupported_third_party(game),
            status,
            download,
            queue_paused: queue.paused,
            has_update,
            files_available: true,
            launch_pending: false,
            relocatable: game.runner() == Runner::Sideload
                && !game.is_installed
                && !game.installable
                && game.browser_url.is_none(),
            read_only: game.runner().is_read_only(),
        }
    }
}

/// Whether a game needs a third-party launcher Irori cannot drive (anything
/// but the EA app and Ubisoft Connect).
pub fn is_unsupported_third_party(game: &GameInfo) -> bool {
    game.runner() != Runner::Sideload
        && game.third_party_managed_app.is_some()
        && !game.is_ea_managed
        && !game.is_ubisoft_managed
}

/// The main button of the game page (and of any other surface that offers
/// one-click play).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryAction {
    /// Open the install sheet.
    Install,
    /// Launch the game.
    Play,
    /// Queue the pending update (Play stays available next to it).
    Update,
    /// The game is running.
    Stop,
    /// The launch is being prepared.
    Launching,
    /// Its download is running; offers pause and cancel.
    Downloading { update: bool },
    /// Its download is paused (or the queue is); offers resume and cancel.
    Resume,
    /// Waiting in the download queue; offers removal.
    Queued,
    /// Another operation runs (verify, move, uninstall, sync…); nothing to do.
    Busy(StatusKind),
    /// Installed, but the files were not found; offers to locate them.
    Missing,
    /// Owned but not installable (e.g. GOG goodies).
    NotInstallable,
    /// Requires a third-party launcher Irori does not support.
    Unsupported,
    /// Read-only store source (no install or launch button shown).
    ReadOnly,
}

impl PrimaryAction {
    /// Derive the action. Order matters: live operations win over install
    /// state, and a running game wins over everything.
    pub fn from_inputs(i: &ActionInputs) -> Self {
        if i.read_only {
            return PrimaryAction::ReadOnly;
        }
        use StatusKind as S;
        match i.status {
            Some(S::Playing) => return PrimaryAction::Stop,
            Some(S::Launching) => return PrimaryAction::Launching,
            _ => {}
        }
        if i.launch_pending && i.installed {
            return PrimaryAction::Launching;
        }
        match i.download {
            Some(DownloadState::Running) => {
                return PrimaryAction::Downloading {
                    update: i.installed,
                };
            }
            Some(DownloadState::Paused) => return PrimaryAction::Resume,
            Some(DownloadState::Queued) if i.queue_paused => return PrimaryAction::Resume,
            Some(DownloadState::Queued) => return PrimaryAction::Queued,
            _ => {}
        }
        match i.status {
            Some(S::Installing) => {
                return PrimaryAction::Downloading { update: false };
            }
            Some(S::Updating) => return PrimaryAction::Downloading { update: true },
            Some(S::Queued) => return PrimaryAction::Queued,
            Some(kind) if kind.is_busy() => return PrimaryAction::Busy(kind),
            _ => {}
        }
        if !i.installed {
            if i.relocatable {
                return PrimaryAction::Missing;
            }
            if i.unsupported {
                return PrimaryAction::Unsupported;
            }
            if !i.installable {
                return PrimaryAction::NotInstallable;
            }
            return PrimaryAction::Install;
        }
        if !i.files_available {
            return PrimaryAction::Missing;
        }
        if i.has_update {
            return PrimaryAction::Update;
        }
        PrimaryAction::Play
    }

    /// Whether the game is idle enough for management actions (verify, move,
    /// uninstall…).
    pub fn is_idle(self) -> bool {
        matches!(
            self,
            PrimaryAction::Install
                | PrimaryAction::Play
                | PrimaryAction::Update
                | PrimaryAction::Missing
                | PrimaryAction::NotInstallable
                | PrimaryAction::Unsupported
                | PrimaryAction::ReadOnly
        )
    }

    /// Button label, in the interface language.
    pub fn label(self) -> SharedString {
        t(match self {
            PrimaryAction::Install => "game.action.install",
            PrimaryAction::Play => "game.action.play",
            PrimaryAction::Update => "game.action.update",
            PrimaryAction::Stop => "game.action.stop",
            PrimaryAction::Launching => "game.action.launching",
            PrimaryAction::Downloading { update: false } => "game.action.installing",
            PrimaryAction::Downloading { update: true } => "game.action.updating",
            PrimaryAction::Resume => "game.action.resume",
            PrimaryAction::Queued => "game.action.remove_from_queue",
            PrimaryAction::Busy(kind) => return crate::i18n::status_label(kind),
            PrimaryAction::Missing => "game.action.locate_files",
            PrimaryAction::NotInstallable => "game.action.not_installable",
            PrimaryAction::Unsupported => "game.action.not_supported",
            PrimaryAction::ReadOnly => "game.action.read_only",
        })
    }
}

/// How toggling one DLC is carried out by its store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DlcChange {
    /// The DLC is its own installable entry (Epic): install it next to the base game.
    InstallSeparately,
    /// The DLC is its own installed entry (Epic): uninstall it.
    UninstallSeparately,
    /// The DLC is part of the base install (GOG): update the base game with
    /// this DLC list.
    UpdateBase(Vec<String>),
    /// The store cannot change DLCs after install.
    Unsupported,
}

/// Plan a DLC toggle. `installed` are the DLCs currently installed with the
/// base game; `install` is the requested state of `dlc`.
pub fn plan_dlc_change(
    runner: Runner,
    installed: &[String],
    dlc: &str,
    install: bool,
) -> DlcChange {
    match runner {
        Runner::Legendary if install => DlcChange::InstallSeparately,
        Runner::Legendary => DlcChange::UninstallSeparately,
        Runner::Gog => {
            let mut next: Vec<String> = installed.iter().filter(|d| *d != dlc).cloned().collect();
            if install {
                next.push(dlc.to_string());
            }
            next.sort();
            DlcChange::UpdateBase(next)
        }
        _ => DlcChange::Unsupported,
    }
}

/// Completion of an achievement list, rounded percent.
pub fn completion_percent(unlocked: usize, total: usize) -> u32 {
    if total == 0 {
        0
    } else {
        ((unlocked as f64 / total as f64) * 100.0).round() as u32
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;

use super::*;
use irori_core::GameInfo;
use irori_services::{DownloadItem, DownloadKind};

fn base() -> ActionInputs {
    ActionInputs {
        installable: true,
        files_available: true,
        ..Default::default()
    }
}

fn action(f: impl FnOnce(&mut ActionInputs)) -> PrimaryAction {
    let mut i = base();
    f(&mut i);
    PrimaryAction::from_inputs(&i)
}

#[test]
fn idle_states() {
    assert_eq!(action(|_| {}), PrimaryAction::Install);
    assert_eq!(action(|i| i.installed = true), PrimaryAction::Play);
    assert_eq!(
        action(|i| {
            i.installed = true;
            i.has_update = true;
        }),
        PrimaryAction::Update
    );
    assert_eq!(
        action(|i| i.installable = false),
        PrimaryAction::NotInstallable
    );
    assert_eq!(action(|i| i.read_only = true), PrimaryAction::ReadOnly);
    assert_eq!(action(|i| i.unsupported = true), PrimaryAction::Unsupported);
    // An added game whose program is gone offers Locate.
    assert_eq!(action(|i| i.relocatable = true), PrimaryAction::Missing);
    assert_eq!(
        action(|i| {
            i.installed = true;
            i.files_available = false;
            i.has_update = true;
        }),
        PrimaryAction::Missing
    );
}

#[test]
fn running_game_wins() {
    assert_eq!(
        action(|i| {
            i.installed = true;
            i.status = Some(StatusKind::Playing);
            i.download = Some(DownloadState::Queued);
        }),
        PrimaryAction::Stop
    );
    assert_eq!(
        action(|i| {
            i.installed = true;
            i.launch_pending = true;
        }),
        PrimaryAction::Launching
    );
    assert_eq!(
        action(|i| i.status = Some(StatusKind::Launching)),
        PrimaryAction::Launching
    );
    // A stale pending flag on an uninstalled game does not block Install.
    assert_eq!(action(|i| i.launch_pending = true), PrimaryAction::Install);
}

#[test]
fn download_queue_states() {
    assert_eq!(
        action(|i| i.download = Some(DownloadState::Queued)),
        PrimaryAction::Queued
    );
    assert_eq!(
        action(|i| {
            i.download = Some(DownloadState::Queued);
            i.queue_paused = true;
        }),
        PrimaryAction::Resume
    );
    assert_eq!(
        action(|i| i.download = Some(DownloadState::Paused)),
        PrimaryAction::Resume
    );
    assert_eq!(
        action(|i| i.download = Some(DownloadState::Running)),
        PrimaryAction::Downloading { update: false }
    );
    assert_eq!(
        action(|i| {
            i.installed = true;
            i.download = Some(DownloadState::Running);
        }),
        PrimaryAction::Downloading { update: true }
    );
    // Status alone (queue snapshot lagging) still shows progress.
    assert_eq!(
        action(|i| {
            i.installed = true;
            i.status = Some(StatusKind::Updating);
        }),
        PrimaryAction::Downloading { update: true }
    );
    // An installed game with a queued update shows the queue state, not Import.
    assert_eq!(
        action(|i| {
            i.installed = true;
            i.status = Some(StatusKind::Queued);
        }),
        PrimaryAction::Queued
    );
}

#[test]
fn busy_operations() {
    for kind in [
        StatusKind::Repairing,
        StatusKind::Moving,
        StatusKind::Uninstalling,
        StatusKind::SyncingSaves,
        StatusKind::Winetricks,
        StatusKind::Redist,
        StatusKind::Importing,
    ] {
        let a = action(|i| {
            i.installed = true;
            i.status = Some(kind);
        });
        assert_eq!(a, PrimaryAction::Busy(kind));
        assert!(!a.is_idle());
    }
    // Finished statuses are idle.
    assert_eq!(
        action(|i| {
            i.installed = true;
            i.status = Some(StatusKind::Done);
        }),
        PrimaryAction::Play
    );
}

#[test]
fn inputs_from_queue() {
    let game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "1".into(),
        title: "Game".into(),
        installable: true,
        ..Default::default()
    };
    let mut queue = DownloadQueueSnapshot::default();
    queue.active.push(DownloadItem {
        id: game.id(),
        title: game.title.clone(),
        kind: DownloadKind::Install(Default::default()),
        state: DownloadState::Running,
        added_at: 0,
        started_at: None,
        finished_at: None,
        download_size: 0,
        error: None,
        progress: None,
    });
    let i = ActionInputs::from_game(&game, None, &queue, false);
    assert_eq!(i.download, Some(DownloadState::Running));
    assert_eq!(
        PrimaryAction::from_inputs(&i),
        PrimaryAction::Downloading { update: false }
    );
}

#[test]
fn third_party_support() {
    let mut g = GameInfo {
        runner: Some(Runner::Legendary),
        third_party_managed_app: Some("Origin".into()),
        ..Default::default()
    };
    assert!(is_unsupported_third_party(&g));
    g.is_ea_managed = true;
    assert!(!is_unsupported_third_party(&g));
}

#[test]
fn dlc_plans() {
    assert_eq!(
        plan_dlc_change(Runner::Legendary, &[], "d", true),
        DlcChange::InstallSeparately
    );
    assert_eq!(
        plan_dlc_change(Runner::Legendary, &["d".into()], "d", false),
        DlcChange::UninstallSeparately
    );
    assert_eq!(
        plan_dlc_change(Runner::Gog, &["b".into()], "a", true),
        DlcChange::UpdateBase(vec!["a".into(), "b".into()])
    );
    assert_eq!(
        plan_dlc_change(Runner::Gog, &["a".into(), "b".into()], "a", false),
        DlcChange::UpdateBase(vec!["b".into()])
    );
    assert_eq!(
        plan_dlc_change(Runner::Nile, &[], "a", true),
        DlcChange::Unsupported
    );
}

#[test]
fn completion() {
    assert_eq!(completion_percent(0, 0), 0);
    assert_eq!(completion_percent(1, 3), 33);
    assert_eq!(completion_percent(2, 3), 67);
}

/// A PC game from RomM is installed, not located, although it lives among
/// the added games.
#[test]
fn an_added_game_with_a_download_offers_install() {
    let mut game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "romm:7".into(),
        installable: true,
        ..Default::default()
    };
    let queue = DownloadQueueSnapshot::default();
    let main =
        |g: &GameInfo| PrimaryAction::from_inputs(&ActionInputs::from_game(g, None, &queue, false));
    assert_eq!(main(&game), PrimaryAction::Install);
    game.installable = false;
    assert_eq!(main(&game), PrimaryAction::Missing);
}

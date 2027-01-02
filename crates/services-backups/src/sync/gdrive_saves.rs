//! Activate Google Drive save copies only after Ludusavi is available.
//! Keep the request alive when the user leaves the onboarding view.

use anyhow::Result;
use irori_core::{CancellationToken, Notice, NoticeLevel};
use irori_services::Backend;
use irori_settings_schema::{CopyMode, SyncMode};
use parking_lot::Mutex;

use crate::Svc;

#[derive(Default)]
struct PendingSetup(Mutex<Option<CancellationToken>>);

/// Stop a pending install on sign-out or when leaving Google Drive.
pub fn cancel_gdrive_save_setup(backend: &Backend) {
    let pending = backend.get_or_init_extension(PendingSetup::default);
    if let Some(cancel) = pending.0.lock().take() {
        cancel.cancel();
    }
}

/// Register the choice in click order, before dispatching the work. The
/// returned future resolves to true only for a ready, still-current opt-in.
pub fn configure_gdrive_saves(
    backend: &Backend,
    mode: CopyMode,
) -> impl Future<Output = bool> + Send + 'static {
    let svc = Svc(backend.clone());
    configure_with(backend, mode, async move |cancel| {
        let (_, installed) = svc
            .ensure_ludusavi(cancel, || {
                svc.bus
                    .notice(Notice::new(NoticeLevel::Info, "Installing Ludusavi…").keys(
                        "ui.backups.installing",
                        None,
                        &[],
                    ));
            })
            .await?;
        Ok(installed)
    })
}

fn configure_with<F: AsyncFnOnce(CancellationToken) -> Result<bool>>(
    backend: &Backend,
    mode: CopyMode,
    ensure: F,
) -> impl Future<Output = bool> + use<F> {
    let pending = backend.get_or_init_extension(PendingSetup::default);
    let drive = backend.settings.app().sync.mode == SyncMode::GoogleDrive;
    let token = (drive && mode != CopyMode::Off).then(CancellationToken::new);
    if let Some(previous) = std::mem::replace(&mut *pending.0.lock(), token.clone()) {
        previous.cancel();
    }
    if drive && mode == CopyMode::Off {
        backend
            .settings
            .update_app(|s| s.sync.copies.saves = CopyMode::Off);
    }
    let backend = backend.clone();
    async move {
        let Some(cancel) = token.filter(|t| !t.is_cancelled()) else {
            return false;
        };
        let result = ensure(cancel.clone()).await;
        let mut active = pending.0.lock();
        if cancel.is_cancelled() {
            return false;
        }
        active.take();
        if backend.settings.app().sync.mode != SyncMode::GoogleDrive {
            return false;
        }
        backend.settings.update_app(|s| {
            s.sync.copies.saves = if result.is_ok() { mode } else { CopyMode::Off };
            if result.is_ok() && mode == CopyMode::Automatic {
                s.game.ludusavi_auto_backup = true;
            }
        });
        drop(active);
        match result {
            Ok(true) => backend.bus.notice(
                Notice::new(NoticeLevel::Success, "Ludusavi installed").keys(
                    "shell.notice.installed",
                    None,
                    &[("title", "Ludusavi")],
                ),
            ),
            Ok(false) => {}
            Err(e) => {
                backend.bus.notice(
                    Notice::new(NoticeLevel::Error, "Ludusavi failed to install")
                        .keys(
                            "shell.notice.install_failed",
                            None,
                            &[("title", "Ludusavi")],
                        )
                        .message(format!("{e:#}")),
                );
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::SYNC_TEST_LOCK;
    use crate::tests::isolate_paths;
    use irori_core::Event;

    fn with_drive(test: impl FnOnce(&Backend)) {
        let _guard = SYNC_TEST_LOCK.lock();
        isolate_paths();
        let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
        let original = b.settings.app();
        b.settings.update_app(|s| {
            s.sync.mode = SyncMode::GoogleDrive;
            s.sync.copies.saves = CopyMode::Off;
            s.sync.copies.backups = CopyMode::Automatic;
            s.sync.copies.screenshots = CopyMode::Manual;
            s.game.ludusavi_auto_backup = false;
        });
        test(&b);
        b.settings.update_app(|s| *s = (*original).clone());
    }

    #[test]
    fn installs_before_enabling_and_preserves_independent_local_backups() {
        with_drive(|b| {
            let rt = b.runtime();
            let setup = configure_with(b, CopyMode::Automatic, async |_| {
                assert_eq!(b.settings.app().sync.copies.saves, CopyMode::Off);
                assert!(!b.settings.app().game.ludusavi_auto_backup);
                Ok(true)
            });
            assert!(rt.block_on(setup));
            assert_eq!(b.settings.app().sync.copies.saves, CopyMode::Automatic);
            assert!(b.settings.app().game.ludusavi_auto_backup);
            assert!(!rt.block_on(configure_with(b, CopyMode::Off, async |_| {
                panic!("disabling must not run the installer")
            })));
            assert_eq!(b.settings.app().sync.copies.saves, CopyMode::Off);
            assert!(b.settings.app().game.ludusavi_auto_backup);
        });
    }

    #[test]
    fn manual_reuses_ludusavi_without_enabling_post_session_backups() {
        with_drive(|b| {
            let tmp = tempfile::NamedTempFile::new().unwrap();
            b.settings
                .update_app(|s| s.ludusavi_path = tmp.path().display().to_string());
            let mut events = b.bus.subscribe();
            assert!(
                b.runtime()
                    .block_on(configure_gdrive_saves(b, CopyMode::Manual))
            );
            assert_eq!(b.settings.app().sync.copies.saves, CopyMode::Manual);
            assert!(!b.settings.app().game.ludusavi_auto_backup);
            while let Ok(e) = events.try_recv() {
                assert!(!matches!(e, Event::Notice(_)));
            }
        });
    }

    #[test]
    fn failed_install_keeps_other_copies_and_reports_the_error() {
        with_drive(|b| {
            let mut events = b.bus.subscribe();
            let setup = configure_with(b, CopyMode::Automatic, async |_| anyhow::bail!("offline"));
            assert!(!b.runtime().block_on(setup));
            let app = b.settings.app();
            assert_eq!(app.sync.copies.saves, CopyMode::Off);
            assert!(!app.game.ludusavi_auto_backup);
            assert_eq!(app.sync.copies.backups, CopyMode::Automatic);
            assert_eq!(app.sync.copies.screenshots, CopyMode::Manual);
            let notice = std::iter::from_fn(|| events.try_recv().ok())
                .find_map(|e| match e {
                    Event::Notice(n) if n.level == NoticeLevel::Error => Some(n),
                    _ => None,
                })
                .unwrap();
            assert_eq!(notice.message.as_deref(), Some("offline"));
        });
    }

    #[test]
    fn a_late_install_cannot_undo_a_new_choice_or_sign_out() {
        with_drive(|b| {
            let stale = configure_with(b, CopyMode::Automatic, async |token| {
                assert!(configure_with(b, CopyMode::Manual, async |_| Ok(false)).await);
                assert!(token.is_cancelled());
                Ok(true)
            });
            assert!(!b.runtime().block_on(stale));
            assert_eq!(b.settings.app().sync.copies.saves, CopyMode::Manual);
            assert!(!b.settings.app().game.ludusavi_auto_backup);
            let setup = configure_with(b, CopyMode::Automatic, async |_| {
                cancel_gdrive_save_setup(b);
                Ok(true)
            });
            assert!(!b.runtime().block_on(setup));
            assert_eq!(b.settings.app().sync.copies.saves, CopyMode::Manual);
        });
    }
}

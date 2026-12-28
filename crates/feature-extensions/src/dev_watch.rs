//! Event-driven developer sessions. A one-value channel folds editor bursts.
//! The timer is created only after an OS event, never while the user is idle.
use anyhow::{Context as _, Result};
use gpui_kit::{App, Window};
use irori_core::fs_watch::{self, EventKind, RecursiveMode, WatchGuard};
use irori_packs::composition::PreviewStamp;
use irori_ui::{backend, i18n::t, toast::notify_error};
use std::{path::Path, time::Duration};
use tokio::sync::watch;

const SETTLE: Duration = Duration::from_millis(160);

fn edits(dir: &Path) -> Result<(WatchGuard, watch::Receiver<()>)> {
    let (tx, rx) = watch::channel(());
    let mut guard = fs_watch::subscribe(move |event| {
        if !matches!(event.kind, EventKind::Access(_)) {
            tx.send_replace(());
        }
    })?;
    guard.watch(dir, RecursiveMode::Recursive)?;
    Ok((guard, rx))
}

pub fn watch_pack_edits(window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let mut stamp = b.packs.preview_stamp();
    if !matches!(stamp, PreviewStamp::Dev(_)) || b.boot_guard.is_suppressed() {
        return;
    }
    let Some(dev) = b.packs.preview_mode().dev_watch().cloned() else {
        return;
    };
    let dir = dev.dir;
    let source = dir.clone();
    let svc = b.packs.clone();
    let setup = irori_ui::run(cx, async move {
        b.spawn_blocking(move || -> Result<_> {
            let (guard, rx) = edits(&source)?;
            Ok(svc.attach_dev_watch(stamp, guard).then_some(rx))
        })
        .await
        .context("watch --pack-dev")?
    });
    window
        .spawn(cx, async move |cx| {
            let mut rx = match setup.await {
                Ok(Some(rx)) => rx,
                Ok(None) => return,
                Err(err) => {
                    if let Err(e) = cx.update(|w, cx| {
                        notify_error(t("settings.addons.packs.apply_failed"), &err, w, cx)
                    }) {
                        tracing::debug!("pack watch window closed: {e:#}");
                    }
                    return;
                }
            };
            while rx.changed().await.is_ok() {
                cx.background_executor().timer(SETTLE).await;
                if rx.has_changed().is_err() {
                    break;
                }
                rx.borrow_and_update();
                let path = dir.clone();
                let Ok(Some(task)) = cx.update(|_, cx| {
                    let b = backend(cx);
                    if b.boot_guard.is_suppressed() || b.packs.preview_stamp() != stamp {
                        return None;
                    }
                    let svc = b.packs.clone();
                    Some(irori_ui::run(cx, async move {
                        b.spawn_blocking(move || svc.reload_dev_watch(&path, stamp))
                            .await
                            .context("reload --pack-dev")?
                    }))
                }) else {
                    break;
                };
                let result = task.await;
                if let Ok(Some(new)) = result {
                    stamp = new;
                }
                if !matches!(
                    cx.update(|w, cx| {
                        let b = backend(cx);
                        if b.boot_guard.is_suppressed() || b.packs.preview_stamp() != stamp {
                            return false;
                        }
                        match result {
                            Ok(Some(_)) => {
                                let slots = b.settings.app().ui.pack_slots.clone();
                                crate::slots_prefs::apply_pack_slots_live(
                                    &b,
                                    irori_ui::hooks::pack_apply_callbacks(cx),
                                    slots,
                                    w,
                                    cx,
                                );
                                crate::view::notify_addons_changed(cx);
                            }
                            Ok(None) => return false,
                            Err(err) => {
                                notify_error(t("settings.addons.packs.apply_failed"), &err, w, cx)
                            }
                        }
                        true
                    }),
                    Ok(true)
                ) {
                    break;
                }
            }
        })
        .detach();
}

/// Wait for an explicit decision. An unrelated modal stays on top. Dropping
/// either the dialog or the window denies access by default.
fn review(
    report: irori_extensions::ExtensionConsentReport,
    w: &mut Window,
    cx: &mut App,
) -> tokio::sync::oneshot::Receiver<bool> {
    use crate::consent_modal::{ConsentMode, OnAddonsChanged, open_consent_modal};
    use gpui_kit::component::WindowExt as _;
    use std::{cell::RefCell, rc::Rc};
    let (tx, rx) = tokio::sync::oneshot::channel();
    if w.has_active_dialog(cx) {
        irori_ui::toast::notify_warning(
            irori_ui::i18n::t_args(
                "settings.addons.consent.dev_title",
                &[("name", &report.name)],
            ),
            w,
            cx,
        );
        return rx;
    }
    let sender = Rc::new(RefCell::new(Some(tx)));
    let reply = |approved: bool| -> OnAddonsChanged {
        let sender = sender.clone();
        Rc::new(move |_, _| {
            if let Some(tx) = sender.take()
                && tx.send(approved).is_err()
            {
                tracing::debug!("development review closed");
            }
        })
    };
    open_consent_modal(
        report,
        ConsentMode::DevSession,
        reply(true),
        Some(reply(false)),
        w,
        cx,
    );
    rx
}

pub(super) fn extension(id: String, w: &mut Window, cx: &mut App) {
    use crate::dev_extension::Edit;
    let b = backend(cx);
    let Some(project) = b.ext_host.dev_project(&id) else {
        return;
    };
    let host = b.ext_host.clone();
    let setup = irori_ui::run(cx, async move {
        b.spawn_blocking(move || -> Result<_> {
            let (guard, rx) = edits(&project.dir)?;
            Ok(host
                .watch_dev_session(&project.manifest.id, guard)
                .then_some(rx))
        })
        .await
        .context("watch --ext-dev")?
    });
    let failed = |err: anyhow::Error, w: &mut Window, cx: &mut App| {
        notify_error(t("settings.addons.toast.dev_load_failed"), &err, w, cx)
    };
    w.spawn(cx, async move |cx| {
        let mut rx = match setup.await {
            Ok(Some(rx)) => rx,
            Ok(None) => return,
            Err(e) => {
                if let Err(error) = cx.update(|w, cx| failed(e, w, cx)) {
                    tracing::debug!("dev window closed: {error:#}");
                }
                return;
            }
        };
        while rx.changed().await.is_ok() {
            cx.background_executor().timer(SETTLE).await;
            if rx.has_changed().is_err() {
                break;
            }
            rx.borrow_and_update();
            let Ok(read) =
                cx.update(|_, cx| irori_ui::run(cx, Edit::inspect(id.clone(), backend(cx))))
            else {
                break;
            };
            let edit = match read.await {
                Ok(None) => continue,
                Ok(Some(edit)) => edit,
                Err(e) => {
                    if cx.update(|w, cx| failed(e, w, cx)).is_err() {
                        break;
                    }
                    continue;
                }
            };
            let approved = if edit.report.requires_consent {
                let Ok(answer) = cx.update(|w, cx| review(edit.report.clone(), w, cx)) else {
                    break;
                };
                if !matches!(answer.await, Ok(true)) {
                    continue;
                }
                true
            } else {
                false
            };
            if rx.has_changed().unwrap_or(true) {
                continue;
            }
            let Ok(task) = cx.update(|_, cx| {
                irori_ui::run(
                    cx,
                    edit.apply(
                        approved,
                        backend(cx),
                        irori_ui::store_ports::extensions_port(cx),
                    ),
                )
            }) else {
                break;
            };
            let result = task.await;
            if cx
                .update(|w, cx| match result {
                    Ok(()) => {
                        crate::view::notify_addons_changed(cx);
                        cx.refresh_windows();
                    }
                    Err(e) => failed(e, w, cx),
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn developer_watch_coalesces_replacement_and_ignores_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("draft");
        fs::create_dir(&dir).unwrap();
        let file = dir.join("manifest.json");
        let new_manifest = |n: usize| {
            format!(r#"{{"manifest_version":2,"name":"Draft {n}","targets":["desktop"]}}"#)
        };
        fs::write(&file, new_manifest(0)).unwrap();
        let svc = irori_packs::PacksService::new(tmp.path().join("packs"));
        svc.start_dev_watch(&dir).unwrap();
        let first = svc.preview_stamp();
        let (guard, mut rx) = edits(&dir).unwrap();
        assert!(svc.attach_dev_watch(first, guard));
        let start = std::time::Instant::now();
        for n in 1..=40 {
            fs::write(&file, new_manifest(n)).unwrap();
        }
        let staged = dir.join("replacement.json");
        fs::write(&staged, new_manifest(41)).unwrap();
        fs::rename(&staged, &file).unwrap();
        let limit = Duration::from_secs(5);
        tokio::time::timeout(limit, rx.changed())
            .await
            .unwrap()
            .unwrap();
        tokio::time::sleep(SETTLE).await;
        rx.borrow_and_update();
        svc.reload_dev_watch(&dir, first).unwrap().unwrap();
        assert_eq!(
            svc.preview_mode().dev_watch().unwrap().manifest.name,
            "Draft 41"
        );
        eprintln!("41 edits to checked preview: {:?}", start.elapsed());
        // Some platforms deliver earlier writes in a second notification batch.
        // Drain it before isolating the read-only interval.
        tokio::time::timeout(limit, async {
            while let Ok(Ok(())) = tokio::time::timeout(SETTLE, rx.changed()).await {}
        })
        .await
        .unwrap();
        for _ in 0..20 {
            assert!(!fs::read(&file).unwrap().is_empty());
        }
        assert!(tokio::time::timeout(SETTLE, rx.changed()).await.is_err());
        assert!(svc.stop_dev_watch());
        assert!(
            tokio::time::timeout(limit, rx.changed())
                .await
                .unwrap()
                .is_err()
        );
    }
}

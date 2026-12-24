//! Multi-archive local mod batch installation for [`ModsQuickPanel`], with
//! FOMOD pause/resume and final summary notifications.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, Window};
use irori_services_mods::mod_batch::{ArchiveBatch, ArchiveBatchSummary};
use irori_services_mods::{InstallOutcome, ModsServiceExt as _};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

use super::{ModsQuickPanel, fomod};

impl ModsQuickPanel {
    pub(super) fn install_local_archives(
        &mut self,
        mut paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.installing.is_some()
            || self.archive_batch.is_some()
            || backend(cx).is_running(&self.id)
        {
            return;
        }
        if paths.len() == 1
            && let Some(path) = paths.pop()
        {
            self.install_local_archive(path, window, cx);
            return;
        }
        let Some(batch) = ArchiveBatch::new(paths) else {
            return;
        };
        self.archive_batch = Some(batch);
        self.advance_archive_batch(window, cx);
    }

    fn advance_archive_batch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if backend(cx).is_running(&self.id) {
            if let Some(batch) = self.archive_batch.take() {
                self.installing = None;
                report_quick_batch_summary(&batch.finish(), window, cx);
                self.reload(window, cx);
            }
            cx.notify();
            return;
        }
        let next = self.archive_batch.as_mut().and_then(|b| {
            let (path, name) = b.pop_next()?;
            Some((path, name, b.step(), b.total()))
        });
        let Some((path, name, step, total)) = next else {
            let done = self
                .archive_batch
                .as_ref()
                .is_some_and(ArchiveBatch::is_done);
            if done && let Some(batch) = self.archive_batch.take() {
                self.installing = None;
                report_quick_batch_summary(&batch.finish(), window, cx);
                self.reload(window, cx);
            }
            cx.notify();
            return;
        };
        self.installing = Some(t_args(
            "settings.mods_quick.batch_installing",
            &[
                ("step", &step.to_string()),
                ("total", &total.to_string()),
                ("name", name.as_str()),
            ],
        ));
        cx.notify();
        let (b, gid) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.install_mod_archive(&gid, path).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                this.on_archive_batch_step(res, w, cx);
            }) {
                tracing::debug!("mods quick closed during archive batch: {e:#}");
            }
        })
        .detach();
    }

    fn on_archive_batch_step(
        &mut self,
        res: anyhow::Result<InstallOutcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.installing = None;
        let Some(batch) = self.archive_batch.as_mut() else {
            return;
        };
        match res {
            Ok(InstallOutcome::Installed { .. }) => {
                batch.record_ok();
                self.advance_archive_batch(window, cx);
            }
            Ok(InstallOutcome::Choose(prompt)) => {
                batch.pause_fomod();
                let weak_done = cx.entity().downgrade();
                let weak_closed = cx.entity().downgrade();
                fomod::open_fomod_dialog_with_hooks(
                    prompt,
                    Some(Rc::new(move |_, _, cx| {
                        if let Err(e) = weak_done.update(cx, |this, _| {
                            if let Some(b) = this.archive_batch.as_mut() {
                                b.mark_fomod_installed();
                            }
                        }) {
                            tracing::debug!("mods quick closed during FOMOD batch install: {e:#}");
                        }
                    })),
                    Some(Rc::new(move |w, cx| {
                        if let Err(e) = weak_closed.update(cx, |this, cx| {
                            if let Some(b) = this.archive_batch.as_mut() {
                                b.resume_fomod();
                            }
                            this.advance_archive_batch(w, cx);
                        }) {
                            tracing::debug!("mods quick closed after FOMOD batch step: {e:#}");
                        }
                    })),
                    window,
                    cx,
                );
                cx.notify();
            }
            Err(e) => {
                batch.record_err(format!("{e:#}"));
                self.advance_archive_batch(window, cx);
            }
        }
    }
}

fn report_quick_batch_summary(summary: &ArchiveBatchSummary, window: &mut Window, cx: &mut App) {
    if summary.failed.is_empty() && summary.skipped_fomod == 0 {
        let msg = if summary.installed == 1 {
            t("settings.mods_quick.batch_done_one")
        } else {
            t_args(
                "settings.mods_quick.batch_done_other",
                &[("count", &summary.installed.to_string())],
            )
        };
        window.push_notification(Notification::success(msg), cx);
    } else if summary.installed == 0 && !summary.failed.is_empty() {
        let title = if summary.failed.len() == 1 {
            t("settings.mods_quick.batch_all_failed_one")
        } else {
            t_args(
                "settings.mods_quick.batch_all_failed_other",
                &[("count", &summary.failed.len().to_string())],
            )
        };
        let msg = match summary.failed.first() {
            Some((name, err)) => format!("{title} ({name}: {err})"),
            None => title.to_string(),
        };
        window.push_notification(Notification::error(msg), cx);
    } else {
        let msg = t_args(
            "settings.mods_quick.batch_partial",
            &[
                ("installed", &summary.installed.to_string()),
                ("total", &summary.total.to_string()),
                ("failed", &summary.failed.len().to_string()),
            ],
        );
        window.push_notification(Notification::warning(msg), cx);
    }
}

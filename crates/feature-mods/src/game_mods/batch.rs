//! Multi-archive local mod batch installation for [`ModsPanel`], with FOMOD
//! pause/resume and final summary notifications.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, Window};
use irori_services_mods::mod_batch::{ArchiveBatch, ArchiveBatchSummary};
use irori_services_mods::{InstallOutcome, ModsServiceExt as _};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use super::helpers::{notify_error, notify_success};
use super::{Busy, ModsPanel, fomod, handle_install_outcome};

impl ModsPanel {
    pub(super) fn install_archives(
        &mut self,
        mut paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy() || self.running(cx) {
            return;
        }
        if paths.len() == 1
            && let Some(path) = paths.pop()
        {
            self.install_file(path, window, cx);
            return;
        }
        let Some(batch) = ArchiveBatch::new(paths) else {
            return;
        };
        self.archive_batch = Some(batch);
        self.advance_archive_batch(window, cx);
    }

    fn advance_archive_batch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running(cx) {
            if let Some(batch) = self.archive_batch.take() {
                self.busy = None;
                report_archive_batch_summary(&batch.finish(), window, cx);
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
                self.busy = None;
                report_archive_batch_summary(&batch.finish(), window, cx);
            }
            cx.notify();
            return;
        };
        let label = t_args(
            "game.mods.batch_installing",
            &[
                ("step", &step.to_string()),
                ("total", &total.to_string()),
                ("name", name.as_str()),
            ],
        );
        self.busy = Some(Busy {
            label,
            progress: None,
        });
        cx.notify();
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { b.install_mod_archive(&id, path).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ok = this
                .update_in(cx, |this, w, cx| {
                    this.on_archive_batch_step(result, w, cx);
                })
                .is_ok();
        })
        .detach();
    }

    fn on_archive_batch_step(
        &mut self,
        result: anyhow::Result<InstallOutcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = None;
        let Some(batch) = self.archive_batch.as_mut() else {
            handle_install_outcome(result, false, window, cx);
            return;
        };
        match result {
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
                        let _ok = weak_done
                            .update(cx, |this, _| {
                                if let Some(b) = this.archive_batch.as_mut() {
                                    b.mark_fomod_installed();
                                }
                            })
                            .is_ok();
                    })),
                    Some(Rc::new(move |w, cx| {
                        let _ok = weak_closed
                            .update(cx, |this, cx| {
                                if let Some(b) = this.archive_batch.as_mut() {
                                    b.resume_fomod();
                                }
                                this.advance_archive_batch(w, cx);
                            })
                            .is_ok();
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

fn report_archive_batch_summary(summary: &ArchiveBatchSummary, window: &mut Window, cx: &mut App) {
    if summary.failed.is_empty() && summary.skipped_fomod == 0 {
        let msg = if summary.installed == 1 {
            t("game.mods.batch_done_one")
        } else {
            t_args(
                "game.mods.batch_done_other",
                &[("count", &summary.installed.to_string())],
            )
        };
        notify_success(msg, window, cx);
    } else if summary.installed == 0 && !summary.failed.is_empty() {
        let title = if summary.failed.len() == 1 {
            t("game.mods.batch_all_failed_one")
        } else {
            t_args(
                "game.mods.batch_all_failed_other",
                &[("count", &summary.failed.len().to_string())],
            )
        };
        let detail = summary
            .failed
            .first()
            .map(|(n, e)| anyhow::anyhow!("{n}: {e}"))
            .unwrap_or_else(|| anyhow::anyhow!("archive install failed"));
        notify_error(title, &detail, window, cx);
    } else {
        let msg = t_args(
            "game.mods.batch_partial",
            &[
                ("installed", &summary.installed.to_string()),
                ("total", &summary.total.to_string()),
                ("failed", &summary.failed.len().to_string()),
            ],
        );
        window.push_notification(Notification::warning(msg), cx);
    }
}

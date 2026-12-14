//! Windows installer execution, prefix scanning, and candidate picker UI.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_core::process::CancellationToken;
use irori_core::{GameId, Runner, Store as _};
use irori_services::InstallerFailure;
use irori_sideload::SideloadPlatform;
use irori_sideload::scan::{
    DetectionOutcome, InstalledCandidate, PrefixSnapshot, detect_installed_executables,
};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use crate::dialogs::{pick_path, text};

use super::SideloadDialog;
use super::helpers::{InstallerRun, InstallerState, title_from_executable};
use super::openers::installer_error;

impl SideloadDialog {
    /// Pick a Windows installer and run it in the app's prefix.
    pub(super) fn run_installer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installer.is_busy() {
            return;
        }
        let picked = pick_path(false, t("library.sideload.picker.run_installer"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(installer) = picked.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.start_installer(installer, window, cx)
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn start_installer(
        &mut self,
        installer: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_title = text(&self.title, cx);
        if (current_title.is_empty()
            || matches!(
                current_title.to_ascii_lowercase().as_str(),
                "setup" | "install" | "installer"
            ))
            && let Some(suggested) = title_from_executable(&installer)
        {
            self.title
                .update(cx, |s, cx| s.set_value(suggested, window, cx));
        }
        if text(&self.title, cx).is_empty() {
            self.error = Some(t("library.sideload.error.title_first"));
            cx.notify();
            return;
        }
        let Some(store) = crate::sideload_store(cx) else {
            self.error = Some(t("library.sideload.error.unavailable"));
            cx.notify();
            return;
        };
        let existing = self.editing.clone().or_else(|| self.provisional.clone());
        let mut app = self.collect(cx);
        let extra_dir = app.install_folder.clone();
        app.platform = SideloadPlatform::Windows;
        if app.executable.is_none() {
            app.executable = Some(installer.clone());
        }
        let setup = self.wine.as_ref().map(|w| w.read(cx).setup(cx));
        self.installer = InstallerState::Starting;
        self.error = None;
        cx.notify();

        let b = backend(cx);
        let extra_for_snap = extra_dir.clone();
        let prep = irori_ui::run(cx, async move {
            let (id, created) = match existing {
                Some(name) => (GameId::new(Runner::Sideload, name.as_str()), None),
                None => {
                    let id = store.add_app(app).await?;
                    (id.clone(), Some(id.app_name.to_string()))
                }
            };
            let game = store.game(&id.app_name).ok_or_else(|| {
                anyhow::anyhow!(t("library.sideload.error.not_found").to_string())
            })?;
            // The installer runs with the build and in the prefix chosen.
            if let Some(setup) = &setup {
                setup.apply(&b, &id, &game);
            }
            let app_settings = b.settings.app();
            let game_settings = b.settings.game(&id);
            let prefix = irori_runtime::prefix_path(&app_settings, &game_settings, &game);
            let log_file = (!app_settings.disable_logs)
                .then(|| irori_core::Paths::get().operation_log_file(&id));
            let snap_prefix = prefix.clone();
            let snapshot = b
                .spawn_blocking(move || {
                    PrefixSnapshot::capture(&snap_prefix, extra_for_snap.as_deref())
                })
                .await?;
            Ok((id, created, prefix, log_file, Arc::new(snapshot)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let prepared = prep.await;
            let Some((run_info, cancel, run_task)) = this
                .update_in(cx, |this, window, cx| match prepared {
                    Ok((id, created, prefix, log_file, snapshot)) => {
                        if created.is_some() {
                            this.provisional = created;
                        }
                        // Keep the prefix placeholder showing the prefix the installer uses.
                        if let Some(wine) = &this.wine {
                            wine.update(cx, |w, cx| w.set_default_prefix(&prefix, window, cx));
                        }
                        let cancel = CancellationToken::new();
                        let run_info = InstallerRun {
                            prefix,
                            snapshot,
                            installer: installer.clone(),
                            extra_dir: extra_dir.clone(),
                            log_file,
                        };
                        this.installer = InstallerState::Running {
                            run: run_info.clone(),
                            cancel: cancel.clone(),
                        };
                        let b = backend(cx);
                        let installer_for_run = installer.clone();
                        let cancel_for_run = cancel.clone();
                        let run_task = irori_ui::run(cx, async move {
                            b.run_installer_in_prefix(&id, &installer_for_run, cancel_for_run)
                                .await
                        });
                        cx.notify();
                        Some((run_info, cancel, run_task))
                    }
                    Err(e) => {
                        this.installer = InstallerState::Idle;
                        this.error = Some(installer_error(&e));
                        cx.notify();
                        None
                    }
                })
                .ok()
                .flatten()
            else {
                return;
            };

            let run = run_task.await;

            this.update_in(cx, |this, window, cx| {
                if cancel.is_cancelled() {
                    return;
                }
                match run {
                    Ok(res) => {
                        let exit_error = irori_services::analyze_installer_failure(
                            &res,
                            &run_info.installer,
                            cfg!(target_os = "macos"),
                        );
                        this.scan_prefix_after_installer(run_info, exit_error, window, cx);
                    }
                    Err(e) => {
                        this.installer = InstallerState::Idle;
                        this.error = Some(installer_error(&e));
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Scan the prefix now for executables installed since `snapshot`.
    pub(super) fn scan_prefix_after_installer(
        &mut self,
        mut run_info: InstallerRun,
        exit_error: Option<InstallerFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = text(&self.title, cx);
        let scan_info = run_info.clone();
        let scan = backend(cx).spawn_blocking(move || {
            let outcome = detect_installed_executables(
                &scan_info.prefix,
                &title,
                &scan_info.installer,
                scan_info.extra_dir.as_deref(),
                &scan_info.snapshot,
            );
            let log_exists = scan_info.log_file.as_deref().is_some_and(Path::is_file);
            (outcome, log_exists)
        });
        let task = irori_ui::run(cx, async move { Ok(scan.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let (outcome, log_exists) = task.await.unwrap_or((DetectionOutcome::None, false));
            if !log_exists {
                run_info.log_file = None;
            }
            this.update_in(cx, |this, window, cx| {
                this.apply_detection_with_exit(run_info, outcome, exit_error, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Apply the outcome of a post-installer scan to the form.
    #[cfg_attr(not(test), allow(dead_code))] // Test-friendly wrapper delegating to `apply_detection_with_exit`.
    pub(crate) fn apply_detection(
        &mut self,
        run: InstallerRun,
        outcome: DetectionOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_detection_with_exit(run, outcome, None, window, cx);
    }

    /// Apply the outcome of a post-installer scan along with any non-zero
    /// installer exit summary. A detected executable wins over benign non-zero
    /// setup codes (such as `3010` reboot-required); if nothing was installed
    /// and setup exited non-zero, surface the failure reason instead of failing
    /// silently.
    pub(crate) fn apply_detection_with_exit(
        &mut self,
        run: InstallerRun,
        outcome: DetectionOutcome,
        exit_error: Option<InstallerFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            DetectionOutcome::Picked(picked) => {
                self.apply_candidate(&picked, window, cx);
                self.installer = InstallerState::Picked {
                    run,
                    picked,
                    alternatives: Vec::new(),
                };
            }
            DetectionOutcome::Ambiguous(candidates) => {
                self.error = None;
                self.installer = InstallerState::Choose { run, candidates };
            }
            DetectionOutcome::None => {
                self.error = None;
                self.installer = InstallerState::Manual { run, exit_error };
            }
        }
        cx.notify();
    }

    /// Fill the form from a detected or user-chosen installed executable.
    pub(super) fn apply_candidate(
        &mut self,
        candidate: &InstalledCandidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let exe = candidate.executable.to_string_lossy().into_owned();
        self.executable
            .update(cx, |s, cx| s.set_value(exe, window, cx));
        if text(&self.arguments, cx).is_empty() && !candidate.args.is_empty() {
            let args = candidate.args.clone();
            self.arguments
                .update(cx, |s, cx| s.set_value(args, window, cx));
        }
        if text(&self.install_folder, cx).is_empty()
            && let Some(folder) = &candidate.install_folder
        {
            let folder = folder.to_string_lossy().into_owned();
            self.install_folder
                .update(cx, |s, cx| s.set_value(folder, window, cx));
        }
        self.error = None;
    }

    /// Choose candidate `ix` from [`InstallerState::Choose`].
    pub(crate) fn choose_installer_candidate(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let InstallerState::Choose { run, candidates } = &self.installer else {
            return;
        };
        let Some(picked) = candidates.get(ix).cloned() else {
            return;
        };
        let (run, alternatives) = (run.clone(), candidates.clone());
        self.apply_candidate(&picked, window, cx);
        self.installer = InstallerState::Picked {
            run,
            picked,
            alternatives,
        };
        cx.notify();
    }

    /// Re-open the candidate list when more than one executable was found.
    pub(super) fn reopen_candidate_chooser(&mut self, cx: &mut Context<Self>) {
        if let InstallerState::Picked {
            run, alternatives, ..
        } = &self.installer
            && alternatives.len() > 1
        {
            self.installer = InstallerState::Choose {
                run: run.clone(),
                candidates: alternatives.clone(),
            };
            cx.notify();
        }
    }

    /// Stop waiting for the installer process and scan immediately.
    pub(super) fn scan_installer_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let run = match &self.installer {
            InstallerState::Running { run, cancel } => {
                cancel.cancel();
                Some(run.clone())
            }
            InstallerState::Manual { run, .. } | InstallerState::Choose { run, .. } => {
                Some(run.clone())
            }
            _ => None,
        };
        if let Some(run) = run {
            self.scan_prefix_after_installer(run, None, window, cx);
        }
    }

    /// Stop waiting for the installer process and fall back to manual Browse….
    pub(super) fn stop_waiting_installer(&mut self, cx: &mut Context<Self>) {
        if let InstallerState::Running { run, cancel } = &self.installer {
            cancel.cancel();
            self.installer = InstallerState::Manual {
                run: run.clone(),
                exit_error: None,
            };
            cx.notify();
        }
    }

    /// Status banner or executable selector shown below the Executable row
    /// while or after running a Windows installer.
    pub(super) fn render_installer_state(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let muted = cx.theme().muted_foreground;
        match &self.installer {
            InstallerState::Idle | InstallerState::Starting => None,
            InstallerState::Running { .. } => Some(
                v_flex()
                    .gap_2()
                    .child(
                        Alert::info(
                            "sideload-installer-running",
                            t("library.sideload.installer_running.body"),
                        )
                        .title(t("library.sideload.installer_running.title")),
                    )
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("sideload-installer-stop")
                                    .small()
                                    .ghost()
                                    .label(t("library.sideload.installer_running.stop"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.stop_waiting_installer(cx);
                                    })),
                            )
                            .child(
                                Button::new("sideload-installer-scan-now")
                                    .small()
                                    .outline()
                                    .label(t("library.sideload.installer_running.scan_now"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.scan_installer_now(window, cx);
                                    })),
                            ),
                    )
                    .into_any_element(),
            ),
            InstallerState::Picked {
                run,
                picked,
                alternatives,
            } => {
                let program = candidate_display(&picked.executable, &run.prefix);
                let has_more = alternatives.len() > 1;
                Some(
                    v_flex()
                        .gap_2()
                        .child(
                            Alert::info(
                                "sideload-installer-picked",
                                t_args(
                                    "library.sideload.installer_picked.body",
                                    &[("program", &program)],
                                ),
                            )
                            .title(t("library.sideload.installer_picked.title")),
                        )
                        .when(has_more, |d| {
                            d.child(
                                h_flex().justify_end().child(
                                    Button::new("sideload-installer-change")
                                        .small()
                                        .ghost()
                                        .label(t("library.sideload.installer_picked.change"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reopen_candidate_chooser(cx);
                                        })),
                                ),
                            )
                        })
                        .into_any_element(),
                )
            }
            InstallerState::Choose { run, candidates } => {
                let rows = candidates.iter().enumerate().map(|(ix, c)| {
                    let name = c
                        .executable
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| c.executable.display().to_string());
                    let detail = candidate_display(&c.executable, &run.prefix);
                    ListItem::new(ElementId::Name(
                        format!("sideload-installer-candidate-{ix}").into(),
                    ))
                    .py_2()
                    .accessibility_label(name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_installer_candidate(ix, window, cx);
                    }))
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .child(div().text_sm().font_medium().truncate().child(name))
                            .child(div().text_xs().text_color(muted).truncate().child(detail)),
                    )
                });
                Some(
                    v_flex()
                        .id("sideload-installer-choose")
                        .gap_2()
                        .child(
                            Alert::info(
                                "sideload-installer-choose-alert",
                                t("library.sideload.installer_choose.body"),
                            )
                            .title(t("library.sideload.installer_choose.title")),
                        )
                        .child(
                            v_flex()
                                .id("sideload-installer-candidates")
                                .max_h_48()
                                .overflow_y_scroll()
                                .gap_1()
                                .children(rows),
                        )
                        .into_any_element(),
                )
            }
            InstallerState::Manual { run, exit_error } => {
                let log_file = run.log_file.clone();
                let alert = match exit_error {
                    Some(failure) => div()
                        .id("sideload-installer-failed-exit")
                        .debug_selector(|| "sideload-installer-failed-exit".into())
                        .child(
                            Alert::error(
                                "sideload-installer-failed-exit-alert",
                                format_sideload_installer_failure(failure),
                            )
                            .title(t("library.sideload.installer_failed.title")),
                        )
                        .into_any_element(),
                    None => {
                        let prefix_str = run.prefix.to_string_lossy().into_owned();
                        div()
                            .id("sideload-installer-started-box")
                            .debug_selector(|| "sideload-installer-started".into())
                            .child(
                                Alert::info(
                                    "sideload-installer-started",
                                    t_args(
                                        "library.sideload.installer_started.body",
                                        &[("prefix", &prefix_str)],
                                    ),
                                )
                                .title(t("library.sideload.installer_started.title")),
                            )
                            .into_any_element()
                    }
                };
                Some(
                    v_flex()
                        .gap_2()
                        .child(alert)
                        .child(
                            h_flex()
                                .justify_end()
                                .flex_wrap()
                                .gap_2()
                                .when_some(log_file, |row, log_path| {
                                    row.child(
                                        Button::new("sideload-installer-open-log")
                                            .debug_selector(|| "sideload-installer-open-log".into())
                                            .small()
                                            .ghost()
                                            .rounded_full()
                                            .label(t("library.sideload.installer_open_log"))
                                            .on_click(move |_, _, cx| {
                                                cx.reveal_path(&log_path);
                                            }),
                                    )
                                })
                                .child(
                                    Button::new("sideload-installer-scan-again")
                                        .small()
                                        .outline()
                                        .rounded_full()
                                        .label(t("library.sideload.installer_scan_again"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.scan_installer_now(window, cx);
                                        })),
                                ),
                        )
                        .into_any_element(),
                )
            }
        }
    }
}

/// Format an [`InstallerFailure`] into a clean multi-line body for the
/// inline error alert, keeping the exit summary, raw Wine error line, and
/// optional macOS TCC hint visually separated.
pub(super) fn format_sideload_installer_failure(
    failure: &InstallerFailure,
) -> gpui_kit::SharedString {
    let mut parts: Vec<String> = Vec::with_capacity(3);
    let summary = match failure.code {
        Some(code) => t_args(
            "library.sideload.installer_failed.code",
            &[("code", &code.to_string())],
        ),
        None => t("library.sideload.installer_failed.unexpected"),
    };
    parts.push(summary.to_string());
    if let Some(detail) = &failure.detail {
        parts.push(detail.clone());
    }
    if failure.macos_tcc_hint {
        parts.push(t("library.sideload.installer_failed.macos_hint").to_string());
    }
    parts.join("\n").into()
}

/// Human-friendly path of an installed executable, relative to the prefix's
/// `drive_c` when inside it.
fn candidate_display(executable: &Path, prefix: &Path) -> String {
    for base in [
        prefix.join("pfx/drive_c"),
        prefix.join("drive_c"),
        prefix.to_path_buf(),
    ] {
        if let Ok(rel) = executable.strip_prefix(&base) {
            return rel.display().to_string();
        }
    }
    executable.display().to_string()
}

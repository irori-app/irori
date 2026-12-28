//! Windows installer execution, prefix scanning, and candidate picker UI.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::{StyledExt as _, v_flex};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_core::cmd_spec::CancellationToken;
use irori_core::{GameId, Runner};
use irori_services::InstallerFailure;
use irori_ui::backend;
use irori_ui::components::PillTone;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::sideload::{DetectionOutcome, InstalledCandidate, SideloadPlatform};

use crate::dialogs::{CapsuleBtnExt as _, ghost_btn, muted_xs, outline_btn, pick_path, text};

use super::SideloadDialog;
use super::helpers::{
    InstallerRun, InstallerState, hero_card, path_str, set_input, title_from_executable,
};
use super::openers::installer_error;

impl SideloadDialog {
    pub(super) fn run_installer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installer.is_busy() {
            return;
        }
        let picked = pick_path(false, t("library.sideload.picker.run_installer"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(installer) = picked.await else {
                return;
            };
            let _ = this.update_in(cx, |this, w, cx| this.start_installer(installer, w, cx));
        })
        .detach();
    }

    pub(super) fn start_installer(
        &mut self,
        installer: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cur = text(&self.title, cx);
        if (cur.is_empty()
            || matches!(
                cur.to_ascii_lowercase().as_str(),
                "setup" | "install" | "installer"
            ))
            && let Some(suggested) = title_from_executable(&installer)
        {
            set_input(&self.title, suggested, window, cx);
        }
        if text(&self.title, cx).is_empty() {
            return self.set_error(t("library.sideload.error.title_first"), cx);
        }
        let Some(store) = crate::sideload_store(cx) else {
            return self.set_error(t("library.sideload.error.unavailable"), cx);
        };
        let existing = self.editing.clone().or_else(|| self.s.provisional.clone());
        let mut app = self.collect(cx);
        let extra_dir = app.install_folder.clone();
        app.platform = SideloadPlatform::Windows;
        app.executable.get_or_insert_with(|| installer.clone());
        let setup = self.wine.as_ref().map(|w| w.read(cx).setup(cx));
        (self.installer, self.error) = (InstallerState::Starting, None);
        cx.notify();

        let (b, extra_snap) = (backend(cx), extra_dir.clone());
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
            if let Some(setup) = &setup {
                setup.apply(&b, &id, &game);
            }
            let (app_s, game_s) = (b.settings.app(), b.settings.game(&id));
            let prefix = irori_runtime::prefix_path(&app_s, &game_s, &game);
            let log_file =
                (!app_s.disable_logs).then(|| irori_core::Paths::get().operation_log_file(&id));
            let snap_prefix = prefix.clone();
            let snap_store = store.clone();
            let snapshot = b
                .spawn_blocking(move || {
                    snap_store.capture_prefix_snapshot(&snap_prefix, extra_snap.as_deref())
                })
                .await?;
            Ok((id, created, prefix, log_file, Arc::new(snapshot)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let prepared = prep.await;
            let Some((run_info, cancel, run_task)) = this
                .update_in(cx, |this, w, cx| match prepared {
                    Ok((id, created, prefix, log_file, snapshot)) => {
                        if created.is_some() {
                            this.s.provisional = created;
                        }
                        if let Some(wine) = &this.wine {
                            wine.update(cx, |wn, cx| wn.set_default_prefix(&prefix, w, cx));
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
                        let (b, inst, c_run) = (backend(cx), installer.clone(), cancel.clone());
                        let run_task = irori_ui::run(cx, async move {
                            b.run_installer_in_prefix(&id, &inst, c_run).await
                        });
                        cx.notify();
                        Some((run_info, cancel, run_task))
                    }
                    Err(e) => {
                        this.installer = InstallerState::Idle;
                        this.set_error(installer_error(&e), cx);
                        None
                    }
                })
                .ok()
                .flatten()
            else {
                return;
            };
            let run = run_task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if cancel.is_cancelled() {
                    return;
                }
                match run {
                    Ok(res) => {
                        let exit_err = irori_services::analyze_installer_failure(
                            &res,
                            &run_info.installer,
                            cfg!(target_os = "macos"),
                        );
                        this.scan_prefix_after_installer(run_info, exit_err, w, cx);
                    }
                    Err(e) => {
                        this.installer = InstallerState::Idle;
                        this.set_error(installer_error(&e), cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn scan_prefix_after_installer(
        &mut self,
        mut run_info: InstallerRun,
        exit_error: Option<InstallerFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, info, store) = (
            text(&self.title, cx),
            run_info.clone(),
            crate::sideload_store(cx),
        );
        let scan = backend(cx).spawn_blocking(move || {
            let outcome = store
                .map(|s| {
                    s.detect_installed_executables(
                        &info.prefix,
                        &title,
                        &info.installer,
                        info.extra_dir.as_deref(),
                        &info.snapshot,
                    )
                })
                .unwrap_or(DetectionOutcome::None);
            (outcome, info.log_file.as_deref().is_some_and(Path::is_file))
        });
        let task = irori_ui::run(cx, async move { Ok(scan.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let (outcome, log_exists) = task.await.unwrap_or((DetectionOutcome::None, false));
            if !log_exists {
                run_info.log_file = None;
            }
            let _ = this.update_in(cx, |this, w, cx| {
                this.apply_detection_with_exit(run_info, outcome, exit_error, w, cx)
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn apply_detection(
        &mut self,
        run: InstallerRun,
        outcome: DetectionOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_detection_with_exit(run, outcome, None, window, cx);
    }

    pub(crate) fn apply_detection_with_exit(
        &mut self,
        run: InstallerRun,
        outcome: DetectionOutcome,
        exit_error: Option<InstallerFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.installer = match outcome {
            DetectionOutcome::Picked(picked) => {
                self.apply_candidate(&picked, window, cx);
                InstallerState::Picked {
                    run,
                    picked,
                    alternatives: Vec::new(),
                }
            }
            DetectionOutcome::Ambiguous(candidates) => InstallerState::Choose { run, candidates },
            DetectionOutcome::None => InstallerState::Manual { run, exit_error },
        };
        cx.notify();
    }

    pub(super) fn apply_candidate(
        &mut self,
        candidate: &InstalledCandidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        set_input(
            &self.executable,
            path_str(&candidate.executable),
            window,
            cx,
        );
        if text(&self.arguments, cx).is_empty() && !candidate.args.is_empty() {
            set_input(&self.arguments, candidate.args.clone(), window, cx);
        }
        if text(&self.install_folder, cx).is_empty()
            && let Some(folder) = &candidate.install_folder
        {
            set_input(&self.install_folder, path_str(folder), window, cx);
        }
        self.error = None;
    }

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

    pub(super) fn render_installer_state(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = match &self.installer {
            InstallerState::Idle | InstallerState::Starting => return None,
            InstallerState::Running { .. } => {
                let mut c = hero_card(
                    "sideload-installer-running",
                    IconName::Info,
                    PillTone::Info,
                    t("library.sideload.installer_running.title"),
                    t("library.sideload.installer_running.body"),
                );
                c.actions = vec![
                    ghost_btn(
                        "sideload-installer-stop",
                        t("library.sideload.installer_running.stop"),
                        cx.listener(|t, _, _, cx| t.stop_waiting_installer(cx)),
                    )
                    .into_any_element(),
                    outline_btn(
                        "sideload-installer-scan-now",
                        t("library.sideload.installer_running.scan_now"),
                        cx.listener(|t, _, w, cx| t.scan_installer_now(w, cx)),
                    )
                    .into_any_element(),
                ];
                c
            }
            InstallerState::Picked {
                run,
                picked,
                alternatives,
            } => {
                let program = candidate_display(&picked.executable, &run.prefix);
                let mut c = hero_card(
                    "sideload-installer-picked",
                    IconName::Check,
                    PillTone::Success,
                    t("library.sideload.installer_picked.title"),
                    t_args(
                        "library.sideload.installer_picked.body",
                        &[("program", &program)],
                    ),
                );
                if alternatives.len() > 1 {
                    c.actions.push(
                        ghost_btn(
                            "sideload-installer-change",
                            t("library.sideload.installer_picked.change"),
                            cx.listener(|t, _, _, cx| t.reopen_candidate_chooser(cx)),
                        )
                        .into_any_element(),
                    );
                }
                c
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
                    .on_click(
                        cx.listener(move |t, _, w, cx| t.choose_installer_candidate(ix, w, cx)),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .child(div().text_sm().font_medium().truncate().child(name))
                            .child(muted_xs(detail.into(), cx).truncate()),
                    )
                });
                let mut c = hero_card(
                    "sideload-installer-choose",
                    IconName::Info,
                    PillTone::Info,
                    t("library.sideload.installer_choose.title"),
                    t("library.sideload.installer_choose.body"),
                );
                c.footer = Some(
                    v_flex()
                        .id("sideload-installer-candidates")
                        .max_h_48()
                        .overflow_y_scroll()
                        .p_2()
                        .gap_1()
                        .children(rows)
                        .into_any_element(),
                );
                c
            }
            InstallerState::Manual { run, exit_error } => {
                let mut c = match exit_error {
                    Some(f) => hero_card(
                        "sideload-installer-failed-exit",
                        IconName::CircleAlert,
                        PillTone::Danger,
                        t("library.sideload.installer_failed.title"),
                        format_sideload_installer_failure(f),
                    ),
                    None => hero_card(
                        "sideload-installer-started",
                        IconName::Info,
                        PillTone::Info,
                        t("library.sideload.installer_started.title"),
                        t_args(
                            "library.sideload.installer_started.body",
                            &[("prefix", &run.prefix.to_string_lossy())],
                        ),
                    ),
                };
                if let Some(log_path) = run.log_file.clone() {
                    c.actions.push(
                        ghost_btn(
                            "sideload-installer-open-log",
                            t("library.sideload.installer_open_log"),
                            move |_, _, cx| cx.reveal_path(&log_path),
                        )
                        .with_debug("sideload-installer-open-log")
                        .into_any_element(),
                    );
                }
                c.actions.push(
                    outline_btn(
                        "sideload-installer-scan-again",
                        t("library.sideload.installer_scan_again"),
                        cx.listener(|t, _, w, cx| t.scan_installer_now(w, cx)),
                    )
                    .into_any_element(),
                );
                c
            }
        };
        Some(card.into_any_element())
    }
}

pub(super) fn format_sideload_installer_failure(failure: &InstallerFailure) -> SharedString {
    let summary = match failure.code {
        Some(code) => t_args(
            "library.sideload.installer_failed.code",
            &[("code", &code.to_string())],
        ),
        None => t("library.sideload.installer_failed.unexpected"),
    };
    let mut parts = vec![summary.to_string()];
    parts.extend(failure.detail.clone());
    if failure.macos_tcc_hint {
        parts.push(t("library.sideload.installer_failed.macos_hint").to_string());
    }
    parts.join("\n").into()
}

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

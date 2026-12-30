//! Run an offline installer for a store game inside its Wine prefix (or
//! natively on Windows), detect the newly installed folder/executable, and
//! register it with the store via [`irori_services::Backend::import`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div,
};
use irori_core::cmd_spec::CancellationToken;
use irori_core::{InstallPlatform, InstallRequest};
use irori_services::InstallerFailure;
use irori_ui::backend;
use irori_ui::components::CAPSULE_RADIUS;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use super::InstallSheet;
use super::offline_detect::{
    DetectedInstall, OfflineRun, OfflineSnapshot, can_run_offline_installer_for,
    detect_installed_folders, folder_display, folder_name, native_installer_platform,
    target_exe_value, uses_target_exe_fallback,
};
use crate::ops::{notify_success, pick_path};

/// Lifecycle of the "Run Installer" action inside [`InstallSheet`].
#[derive(Debug, Default, Clone)]
pub(super) enum OfflineInstallerState {
    #[default]
    Idle,
    Starting,
    Running {
        run: OfflineRun,
        cancel: CancellationToken,
    },
    Scanning,
    Importing {
        folder: PathBuf,
    },
    Choose {
        run: OfflineRun,
        installs: Vec<DetectedInstall>,
    },
    Manual {
        run: OfflineRun,
        exit_error: Option<InstallerFailure>,
    },
    Failed {
        error: SharedString,
    },
    ImportFailed {
        run: OfflineRun,
        error: SharedString,
        alternatives: Vec<DetectedInstall>,
    },
}

impl OfflineInstallerState {
    pub(super) fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Running { .. } | Self::Scanning | Self::Importing { .. }
        )
    }

    pub(super) fn cancel(&self) {
        if let Self::Running { cancel, .. } = self {
            cancel.cancel();
        }
    }

    fn run_and_alternatives(&self) -> Option<(OfflineRun, Vec<DetectedInstall>)> {
        match self {
            Self::Choose { run, installs } => Some((run.clone(), installs.clone())),
            Self::Manual { run, .. } => Some((run.clone(), Vec::new())),
            Self::ImportFailed {
                run, alternatives, ..
            } => Some((run.clone(), alternatives.clone())),
            _ => None,
        }
    }
}

fn offline_btn(id: &'static str, label: SharedString) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .small()
        .rounded(CAPSULE_RADIUS)
        .label(label)
}

fn info_alert(id: &'static str, title: SharedString, body: SharedString) -> AnyElement {
    Alert::info(id, body).title(title).into_any_element()
}

fn offline_section(id: &'static str, children: Vec<AnyElement>) -> AnyElement {
    v_flex()
        .id(id)
        .debug_selector(move || id.into())
        .gap_2()
        .children(children)
        .into_any_element()
}

fn action_row() -> gpui_kit::Div {
    h_flex().justify_end().flex_wrap().gap_2()
}

impl InstallSheet {
    fn fail_offline(
        &mut self,
        error: anyhow::Error,
        expand_if_no_wine: bool,
        cx: &mut Context<Self>,
    ) {
        self.offline = OfflineInstallerState::Failed {
            error: format!("{error:#}").into(),
        };
        if expand_if_no_wine
            && InstallPlatform::Windows.needs_wine()
            && self.wines.ready().is_some_and(|w| w.is_empty())
        {
            self.options_expanded = true;
        }
        cx.notify();
    }
    pub(super) fn can_run_offline_installer(&self) -> bool {
        !self.is_modify() && can_run_offline_installer_for(self.id.runner.clone(), self.platform)
    }

    pub(super) fn cancel_offline_installer(&mut self) {
        self.offline.cancel();
    }

    /// Pick an offline installer file and run it for this store game.
    pub(super) fn run_offline_installer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.offline.is_busy() || self.submitting || !self.can_run_offline_installer() {
            return;
        }
        let picked = pick_path(
            window,
            cx,
            false,
            t("game.install.offline_installer.picker"),
        );
        cx.spawn_in(window, async move |this, cx| {
            if let Some(installer) = picked.await {
                let _ = this.update_in(cx, |this, w, cx| {
                    this.start_offline_installer(installer, w, cx);
                });
            }
        })
        .detach();
    }

    fn start_offline_installer(
        &mut self,
        installer: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(platform) =
            native_installer_platform(self.id.runner.clone(), self.platform, &installer)
        {
            self.enqueue_native_installer(installer, platform, window, cx);
            return;
        }
        if InstallPlatform::Windows.needs_wine() {
            self.persist_wine(cx);
        }

        let b = backend(cx);
        let app = b.settings.app();
        let prefix = irori_runtime::prefix_path(&app, &b.settings.game(&self.id), &self.game);
        let log_file =
            (!app.disable_logs).then(|| irori_core::Paths::get().operation_log_file(&self.id));
        let dir = self.install_dir(cx);
        let container_dir = (!dir.as_os_str().is_empty()).then_some(dir);
        self.offline = OfflineInstallerState::Starting;
        cx.notify();

        let (snap_prefix, snap_container, sideload) = (
            prefix.clone(),
            container_dir.clone(),
            irori_ui::store_ports::sideload_port(cx),
        );
        let snap_task = b.spawn_blocking(move || {
            OfflineSnapshot::capture(sideload.as_ref(), &snap_prefix, snap_container.as_deref())
        });
        let prep = irori_ui::run(cx, async move { Ok(snap_task.await?) });

        cx.spawn_in(window, async move |this, cx| {
            let prepared = prep.await;
            let Some((run_info, cancel, run_task)) = this
                .update_in(cx, |this, _, cx| match prepared {
                    Ok(snapshot) => {
                        let cancel = CancellationToken::new();
                        let run_info = OfflineRun {
                            prefix,
                            container_dir,
                            installer: installer.clone(),
                            log_file,
                            snapshot: Arc::new(snapshot),
                        };
                        this.offline = OfflineInstallerState::Running {
                            run: run_info.clone(),
                            cancel: cancel.clone(),
                        };
                        let (b, id, tok) = (backend(cx), this.id.clone(), cancel.clone());
                        let task = irori_ui::run(cx, async move {
                            b.run_installer_in_prefix(&id, &installer, tok).await
                        });
                        cx.notify();
                        Some((run_info, cancel, task))
                    }
                    Err(e) => {
                        this.fail_offline(e, false, cx);
                        None
                    }
                })
                .ok()
                .flatten()
            else {
                return;
            };

            let result = run_task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if cancel.is_cancelled() {
                    return;
                }
                match result {
                    Ok(res) => {
                        let exit_error = irori_services::analyze_installer_failure(
                            &res,
                            &run_info.installer,
                            cfg!(target_os = "macos"),
                        );
                        this.scan_after_offline_installer(run_info, exit_error, w, cx);
                    }
                    Err(e) => this.fail_offline(e, true, cx),
                }
            });
        })
        .detach();
    }

    fn enqueue_native_installer(
        &mut self,
        installer: PathBuf,
        platform: InstallPlatform,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = self.install_dir(cx);
        if dir.as_os_str().is_empty() {
            self.offline = OfflineInstallerState::Failed {
                error: t("game.install.blocker.choose_folder"),
            };
            cx.notify();
            return;
        }
        let request = InstallRequest {
            path: dir,
            platform,
            installer: Some(installer),
            account: self.account.clone(),
            ..Default::default()
        };
        self.enqueue_install_request(request, 0, window, cx);
    }

    fn scan_after_offline_installer(
        &mut self,
        mut run_info: OfflineRun,
        exit_error: Option<InstallerFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.offline = OfflineInstallerState::Scanning;
        cx.notify();
        let (id, title, scan_info, sideload) = (
            self.id.clone(),
            self.game.title.clone(),
            run_info.clone(),
            irori_ui::store_ports::sideload_port(cx),
        );
        let scan = backend(cx).spawn_blocking(move || {
            let found = detect_installed_folders(sideload.as_ref(), &scan_info, &id, &title);
            let log_exists = scan_info.log_file.as_deref().is_some_and(Path::is_file);
            (found, log_exists)
        });
        let task = irori_ui::run(cx, async move { Ok(scan.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let (folders, log_exists) = task.await.unwrap_or_default();
            if !log_exists {
                run_info.log_file = None;
            }
            let _ = this.update_in(cx, |this, w, cx| {
                this.apply_offline_detection(run_info, folders, exit_error, w, cx);
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn apply_offline_detection_for_test(
        &mut self,
        prefix: PathBuf,
        folders: Vec<PathBuf>,
        log_file: Option<PathBuf>,
        exit_error: Option<InstallerFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let run = OfflineRun {
            prefix,
            container_dir: None,
            installer: PathBuf::from("setup.exe"),
            log_file,
            snapshot: Arc::new(OfflineSnapshot::default()),
        };
        let installs = folders
            .into_iter()
            .map(DetectedInstall::from_folder)
            .collect();
        self.apply_offline_detection(run, installs, exit_error, window, cx);
    }

    pub(super) fn apply_offline_detection(
        &mut self,
        run: OfflineRun,
        mut installs: Vec<DetectedInstall>,
        exit_error: Option<InstallerFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match installs.len() {
            0 => {
                self.offline = OfflineInstallerState::Manual { run, exit_error };
                cx.notify();
            }
            1 => {
                let detected = installs.remove(0);
                self.import_offline_install(run, detected, Vec::new(), window, cx);
            }
            _ => {
                self.offline = OfflineInstallerState::Choose { run, installs };
                cx.notify();
            }
        }
    }

    fn import_offline_install(
        &mut self,
        run: OfflineRun,
        detected: DetectedInstall,
        alternatives: Vec<DetectedInstall>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, id, title) = (backend(cx), self.id.clone(), self.game.title.clone());
        self.offline = OfflineInstallerState::Importing {
            folder: detected.folder.clone(),
        };
        cx.notify();

        let task = irori_ui::run(cx, async move {
            if !tokio::fs::metadata(&detected.folder)
                .await
                .is_ok_and(|m| m.is_dir())
            {
                anyhow::bail!(t_args(
                    "game.import.not_a_folder",
                    &[("path", &detected.folder.display().to_string())]
                ));
            }
            b.import(&id, &detected.folder, InstallPlatform::Windows)
                .await?;
            if uses_target_exe_fallback(id.runner.clone())
                && let Some(exe) = detected.executable.as_deref()
                && exe.is_file()
            {
                let needs_exe = b
                    .game(&id)
                    .and_then(|g| g.install.clone())
                    .is_some_and(|i| i.executable.trim().is_empty());
                let current = b.settings.game(&id);
                if needs_exe && current.target_exe.trim().is_empty() {
                    let set_str = |k, v| {
                        b.settings
                            .set_game_value(&id, k, Some(serde_json::Value::String(v)));
                    };
                    set_str("targetExe", target_exe_value(&detected.folder, exe));
                    if !detected.args.trim().is_empty() && current.launcher_args.trim().is_empty() {
                        set_str("launcherArgs", detected.args);
                    }
                }
            }
            Ok(())
        });

        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| match result {
                Ok(()) => {
                    this.offline = OfflineInstallerState::Idle;
                    w.close_dialog(cx);
                    notify_success(t_args("game.import.done", &[("title", &title)]), w, cx);
                }
                Err(e) => {
                    this.offline = OfflineInstallerState::ImportFailed {
                        run,
                        error: format!("{e:#}").into(),
                        alternatives,
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn choose_offline_folder(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((run, installs)) = self.offline.run_and_alternatives()
            && let Some(chosen) = installs.get(ix).cloned()
        {
            self.import_offline_install(run, chosen, installs, window, cx);
        }
    }

    fn locate_offline_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((run, alternatives)) = self.offline.run_and_alternatives() else {
            return;
        };
        let picked = pick_path(window, cx, true, t("game.common.select"));
        cx.spawn_in(window, async move |this, cx| {
            if let Some(folder) = picked.await {
                let _ = this.update_in(cx, |this, w, cx| {
                    this.import_offline_install(
                        run,
                        DetectedInstall::from_folder(folder),
                        alternatives,
                        w,
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    fn scan_offline_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let run = match &self.offline {
            OfflineInstallerState::Running { run, cancel } => {
                cancel.cancel();
                Some(run.clone())
            }
            other => other.run_and_alternatives().map(|(run, _)| run),
        };
        if let Some(run) = run {
            self.scan_after_offline_installer(run, None, window, cx);
        }
    }

    fn stop_waiting_offline(&mut self, cx: &mut Context<Self>) {
        if let OfflineInstallerState::Running { run, cancel } = &self.offline {
            cancel.cancel();
            self.offline = OfflineInstallerState::Manual {
                run: run.clone(),
                exit_error: None,
            };
            cx.notify();
        }
    }

    fn render_spinner_row(id: &'static str, label: SharedString, cx: &Context<Self>) -> AnyElement {
        h_flex()
            .id(id)
            .debug_selector(move || id.into())
            .gap_2()
            .items_center()
            .text_sm()
            .text_color(UiColors::of(cx).muted)
            .child(Spinner::new().small())
            .child(div().min_w_0().truncate().child(label))
            .into_any_element()
    }

    pub(super) fn render_offline_installer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match &self.offline {
            OfflineInstallerState::Idle => None,
            OfflineInstallerState::Starting => Some(Self::render_spinner_row(
                "offline-installer-starting",
                t("game.install.offline_installer.starting"),
                cx,
            )),
            OfflineInstallerState::Running { .. } => {
                let stop = offline_btn(
                    "offline-installer-stop",
                    t("game.install.offline_installer.stop"),
                )
                .ghost()
                .on_click(cx.listener(|this, _, _, cx| this.stop_waiting_offline(cx)));
                let scan = offline_btn(
                    "offline-installer-scan-now",
                    t("game.install.offline_installer.scan_now"),
                )
                .outline()
                .on_click(cx.listener(|this, _, w, cx| this.scan_offline_now(w, cx)));
                Some(offline_section(
                    "offline-installer-running",
                    vec![
                        info_alert(
                            "offline-installer-running-alert",
                            t("game.install.offline_installer.running_title"),
                            t("game.install.offline_installer.running_body"),
                        ),
                        action_row().child(stop).child(scan).into_any_element(),
                    ],
                ))
            }
            OfflineInstallerState::Scanning => Some(Self::render_spinner_row(
                "offline-installer-scanning",
                t("game.install.offline_installer.scanning"),
                cx,
            )),
            OfflineInstallerState::Importing { folder } => Some(Self::render_spinner_row(
                "offline-installer-importing",
                t_args(
                    "game.install.offline_installer.importing",
                    &[("path", &folder.display().to_string())],
                ),
                cx,
            )),
            OfflineInstallerState::Choose { run, installs } => Some(offline_section(
                "offline-installer-choose",
                vec![
                    info_alert(
                        "offline-installer-choose-alert",
                        t("game.install.offline_installer.choose_title"),
                        t("game.install.offline_installer.choose_body"),
                    ),
                    self.render_folder_candidates(run, installs, cx),
                    self.render_recovery_actions(run.log_file.clone(), cx),
                ],
            )),
            OfflineInstallerState::Manual { run, exit_error } => {
                let alert = match exit_error {
                    Some(failure) => div()
                        .id("offline-installer-failed-exit")
                        .debug_selector(|| "offline-installer-failed-exit".into())
                        .child(
                            Alert::error(
                                "offline-installer-failed-exit-alert",
                                format_offline_installer_failure(failure),
                            )
                            .title(t("game.install.offline_installer.failed_exit_title")),
                        )
                        .into_any_element(),
                    None => {
                        let body = if InstallPlatform::Windows.needs_wine() {
                            t_args(
                                "game.install.offline_installer.manual_body_prefix",
                                &[("prefix", &run.prefix.display().to_string())],
                            )
                        } else {
                            t_args(
                                "game.install.offline_installer.manual_body",
                                &[("title", &self.game.title)],
                            )
                        };
                        info_alert(
                            "offline-installer-manual-alert",
                            t("game.install.offline_installer.manual_title"),
                            body,
                        )
                    }
                };
                Some(offline_section(
                    "offline-installer-manual",
                    vec![
                        alert,
                        self.render_recovery_actions(run.log_file.clone(), cx),
                    ],
                ))
            }
            OfflineInstallerState::Failed { error } => Some(
                Alert::error(
                    "offline-installer-failed",
                    t_args(
                        "game.install.offline_installer.failed",
                        &[("error", error.as_ref())],
                    ),
                )
                .into_any_element(),
            ),
            OfflineInstallerState::ImportFailed {
                run,
                error,
                alternatives,
            } => {
                let mut items = vec![
                    Alert::error(
                        "offline-installer-import-failed-alert",
                        t_args(
                            "game.install.offline_installer.import_failed",
                            &[("error", error.as_ref())],
                        ),
                    )
                    .into_any_element(),
                ];
                if !alternatives.is_empty() {
                    items.push(self.render_folder_candidates(run, alternatives, cx));
                }
                items.push(self.render_recovery_actions(run.log_file.clone(), cx));
                Some(offline_section("offline-installer-import-failed", items))
            }
        }
    }

    fn render_folder_candidates(
        &self,
        run: &OfflineRun,
        installs: &[DetectedInstall],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = UiColors::of(cx).muted;
        let rows = installs.iter().enumerate().map(|(ix, item)| {
            let name = folder_name(&item.folder);
            let path = folder_display(&item.folder, &run.prefix);
            let detail = match item
                .executable
                .as_deref()
                .map(folder_name)
                .filter(|e| !e.is_empty())
            {
                Some(exe) => format!("{exe} · {path}"),
                None => path,
            };
            ListItem::new(ElementId::Name(
                format!("offline-installer-folder-{ix}").into(),
            ))
            .py_2()
            .accessibility_label(name.clone())
            .on_click(cx.listener(move |this, _, w, cx| this.choose_offline_folder(ix, w, cx)))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .child(div().text_sm().font_medium().truncate().child(name))
                    .child(div().text_xs().text_color(muted).truncate().child(detail)),
            )
        });
        v_flex()
            .id("offline-installer-folders")
            .max_h_48()
            .overflow_y_scroll()
            .gap_1()
            .children(rows)
            .into_any_element()
    }

    fn render_recovery_actions(
        &self,
        log_file: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open_log = log_file.map(|log_path| {
            offline_btn(
                "offline-installer-open-log",
                t("game.install.offline_installer.open_log"),
            )
            .ghost()
            .on_click(move |_, _, cx| cx.reveal_path(&log_path))
        });
        let scan_again = offline_btn(
            "offline-installer-scan-again",
            t("game.install.offline_installer.scan_again"),
        )
        .ghost()
        .on_click(cx.listener(|this, _, w, cx| this.scan_offline_now(w, cx)));
        let locate = offline_btn(
            "offline-installer-locate",
            t("game.install.offline_installer.locate"),
        )
        .outline()
        .icon(IconName::FolderOpen)
        .on_click(cx.listener(|this, _, w, cx| this.locate_offline_folder(w, cx)));
        action_row()
            .children(open_log)
            .child(scan_again)
            .child(locate)
            .into_any_element()
    }
}

fn format_offline_installer_failure(failure: &InstallerFailure) -> SharedString {
    let mut parts = Vec::with_capacity(3);
    let summary = match failure.code {
        Some(code) => t_args(
            "game.install.offline_installer.failed_exit_code",
            &[("code", &code.to_string())],
        ),
        None => t("game.install.offline_installer.failed_exit_unexpected"),
    };
    parts.push(summary.to_string());
    if let Some(detail) = &failure.detail {
        parts.push(detail.clone());
    }
    if failure.macos_tcc_hint {
        parts.push(t("game.install.offline_installer.failed_exit_macos_hint").to_string());
    }
    parts.join("\n").into()
}

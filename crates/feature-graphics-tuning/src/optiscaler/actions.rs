//! Install, update, apply, enable/disable, and removal actions for [`OptiscalerPanel`].

use super::switching::disable_fg;
use super::*;

pub(super) use irori_services_media_tuning::tuning_controller::discard_optiscaler_edits as discard_edits;
use irori_services_media_tuning::tuning_controller::{
    OptiscalerChangeRequest, OptiscalerInstallOutcome, apply_optiscaler_change,
};
use irori_ui::components::{ConfirmModalSpec, open_confirm_for_entity};

impl OptiscalerPanel {
    pub(super) fn ask_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let anticheat = self
            .status()
            .map(|s| s.anticheat.join(", "))
            .unwrap_or_default();
        let installed = self.status().is_some_and(|s| s.manifest.is_some());
        if installed {
            self.install(window, cx);
            return;
        }
        if self.block_incompatible(&self.config, window, cx) {
            return;
        }
        let title = self.title(cx);
        let Some(status) = self.status() else {
            return;
        };
        let exe = target_parts(status, self.chosen_exe.as_deref())
            .map(|(program, _, _)| SharedString::from(program))
            .unwrap_or_else(|| t("settings.optiscaler.target.auto"));
        let mut description = t_args(
            "settings.optiscaler.install_summary",
            &[
                ("exe", exe.as_ref()),
                ("channel", channel_label(self.config.channel).as_ref()),
                ("dll", self.config.proxy_dll.file_name()),
            ],
        );
        if !anticheat.is_empty() {
            let warning = t_args(
                "settings.optiscaler.anticheat.description",
                &[("title", &title), ("anticheat", &anticheat)],
            );
            description = format!("{description}\n\n{warning}").into();
        }
        open_confirm_for_entity(
            ConfirmModalSpec::new(
                "optiscaler-anticheat",
                if anticheat.is_empty() {
                    IconName::Package
                } else {
                    IconName::TriangleAlert
                },
                t_args("settings.optiscaler.anticheat.title", &[("title", &title)]),
                description,
                t("settings.common.cancel"),
                if anticheat.is_empty() {
                    t("settings.optiscaler.install")
                } else {
                    t("settings.optiscaler.anticheat.confirm")
                },
            )
            .danger(!anticheat.is_empty()),
            window,
            cx,
            Self::install,
        );
    }

    pub(super) fn choose_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.optiscaler.choose_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(exe) = paths.into_iter().next()
            {
                this.update(cx, |this, cx| {
                    this.chosen_exe = Some(exe);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_change(true, false, None, window, cx);
    }

    pub(super) fn apply_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_change(false, false, None, window, cx);
    }

    pub fn discard_pending_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(manifest) = self.current_manifest() else {
            return;
        };
        let installed = manifest.optiscaler.clone();
        let channel_changed = discard_edits(&mut self.config, &mut self.chosen_exe, installed);
        self.manual_fg = self.saved_manual_fg;
        self.sync_selects(window, cx);
        if channel_changed && self.busy.is_none() {
            self.reload(window, cx);
            return;
        }
        cx.notify();
    }

    pub(super) fn reset_lane(&mut self, lane: OptiLane, cx: &mut Context<Self>) {
        let g = &self.global_config;
        match lane {
            OptiLane::Upscaling => {
                self.config.dx12_upscaler = g.dx12_upscaler;
                self.config.dx11_upscaler = g.dx11_upscaler;
                let fsr4 = g.effective_fsr4_mode();
                self.config.fsr4_gpu_mode = fsr4;
                self.config.force_fsr4_i8 = fsr4.uses_int8();
                self.config.spoof_dxgi = g.spoof_dxgi;
            }
            OptiLane::FrameGen => {
                self.manual_fg = None;
                self.config.enable_anr_fg = false;
                self.config.anr_fg_max_generated = 0;
                self.config.anr_fg_scene_cut = None;
                self.config.fg_input = g.fg_input;
                self.config.fg_output = g.fg_output;
                self.config.streamline_spoofing = g.streamline_spoofing;
                self.config.force_mlfg_rdna3 = g.force_mlfg_rdna3;
            }
            OptiLane::Latency => {
                let ll = g.effective_low_latency();
                self.config.low_latency_output = ll;
                self.config.force_latency_flex = ll == LowLatencyOutput::LatencyFlex;
                self.config.latency_flex_mode = g.latency_flex_mode;
                self.config.force_reflex = g.force_reflex;
            }
        }
        self.config_initialized = true;
        cx.notify();
    }

    pub(super) fn set_busy(&mut self, busy: Option<Busy>, cx: &mut Context<Self>) {
        self.busy = busy;
        let disabled = busy.is_some();
        self.key_capture
            .update(cx, |k, cx| k.set_disabled(disabled, cx));
    }

    /// Ask the user in a prominent centered AlertDialog whether to overwrite an
    /// unmanaged DLL already occupying the target proxy slot.
    pub(super) fn confirm_overwrite_proxy(
        &mut self,
        file: String,
        kind: ExistingDllKind,
        update_version: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.title(cx);
        let desc_key = match kind {
            ExistingDllKind::Optiscaler => "settings.optiscaler.overwrite.description_optiscaler",
            ExistingDllKind::Reshade => "settings.optiscaler.overwrite.description_reshade",
            ExistingDllKind::Unknown => "settings.optiscaler.overwrite.description_unknown",
        };
        let description = t_args(desc_key, &[("file", &file), ("title", &title)]);
        let dialog_title = t_args("settings.optiscaler.overwrite.title", &[("file", &file)]);
        open_confirm_for_entity(
            ConfirmModalSpec::new(
                "optiscaler-overwrite",
                IconName::TriangleAlert,
                dialog_title,
                description,
                t("settings.common.cancel"),
                t("settings.optiscaler.overwrite.confirm"),
            )
            .danger(true),
            window,
            cx,
            move |this, window, cx| this.run_change(update_version, true, None, window, cx),
        );
    }

    pub(super) fn run_change(
        &mut self,
        update_version: bool,
        overwrite_proxy: bool,
        switch: Option<crate::frame_gen::Method>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let mut config = self.config.clone();
        if switch.is_some() {
            disable_fg(&mut config);
        }
        if self.block_incompatible(&config, window, cx) {
            return;
        }
        self.set_busy(Some(Busy::Installing), cx);
        self.step = None;
        self.percent = None;
        let cancel = CancellationToken::new();
        self.cancel = Some(cancel.clone());
        let (step, progress, mut rx) = progress_channel();
        let b = backend(cx);
        let id = self.id.clone();
        let req = OptiscalerChangeRequest {
            params: OptiscalerInstallParams {
                config,
                chosen_exe: self.chosen_exe.clone(),
                overwrite_proxy,
            },
            update_version,
            detect_conflict: switch.is_none(),
            on_step: step,
            on_progress: progress,
            cancel,
        };
        let task = irori_ui::run(cx, async move {
            Ok(apply_optiscaler_change(&b, &id, req).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(report) = rx.recv().await {
                let alive = this.update(cx, |this, cx| {
                    match report {
                        Report::Step(s) => {
                            this.step = Some(s);
                            this.percent = None;
                        }
                        Report::Percent(p) => this.percent = p,
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let title = self.title(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.set_busy(None, cx);
                this.cancel = None;
                this.step = None;
                match result {
                    Ok(OptiscalerInstallOutcome::Installed(_)) => {
                        if let Some(method) = switch {
                            disable_fg(&mut this.config);
                            this.manual_fg = None;
                            crate::frame_gen::save_method(&this.id, method, cx);
                        }
                        this.saved_manual_fg = this.manual_fg;
                        this.chosen_exe = None;
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.optiscaler.installed_notice",
                                &[("title", &title)],
                            )),
                            cx,
                        );
                    }
                    Ok(OptiscalerInstallOutcome::ProxyConflict { file, kind }) => {
                        this.confirm_overwrite_proxy(file, kind, update_version, window, cx);
                        return;
                    }
                    Ok(OptiscalerInstallOutcome::Failed(e)) | Err(e)
                        if irori_runtime::is_cancelled(&e) =>
                    {
                        window.push_notification(
                            Notification::info(t("settings.optiscaler.cancelled")),
                            cx,
                        );
                    }
                    Ok(OptiscalerInstallOutcome::Failed(e)) | Err(e) => window.push_notification(
                        Notification::error(error_text(&e))
                            .title(t("settings.optiscaler.install_failed")),
                        cx,
                    ),
                }
                if update_version {
                    this.reload(window, cx);
                } else {
                    this.reload_local(window, cx);
                }
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn set_enabled(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        if enabled
            && let Some(conf) = self.current_manifest().and_then(|m| m.optiscaler.as_ref())
            && self.block_incompatible(conf, window, cx)
        {
            return;
        }
        self.set_busy(Some(Busy::Toggling), cx);
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(
            cx,
            async move { b.set_optiscaler_enabled(&id, enabled).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.set_busy(None, cx);
                if let Err(e) = result {
                    window.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.optiscaler.failed")),
                        cx,
                    );
                }
                this.reload_local(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        open_confirm_for_entity(
            ConfirmModalSpec::destructive(
                "optiscaler-remove",
                t_args("settings.optiscaler.remove.title", &[("title", &title)]),
                t("settings.optiscaler.remove.description"),
                t("settings.common.cancel"),
                t("settings.optiscaler.remove.confirm"),
            ),
            window,
            cx,
            Self::remove,
        );
    }

    pub(super) fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.set_busy(Some(Busy::Removing), cx);
        let b = backend(cx);
        let id = self.id.clone();
        let title = self.title(cx);
        let task = irori_ui::run(cx, async move { b.remove_optiscaler(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.set_busy(None, cx);
                match result {
                    Ok(report) => {
                        this.manual_fg = None;
                        this.saved_manual_fg = None;
                        this.chosen_exe = None;
                        let removed =
                            t_args("settings.optiscaler.removed_notice", &[("title", &title)]);
                        window.push_notification(removed_notification(removed, &report), cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.optiscaler.failed")),
                        cx,
                    ),
                }
                this.reload_local(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn confirm_shortcut(&self, window: &mut Window, cx: &mut Context<Self>) {
        let key = vk_display_name(self.config.shortcut_key.as_deref().unwrap_or(""));
        open_confirm_for_entity(
            ConfirmModalSpec::new(
                "optiscaler-global-shortcut",
                IconName::Keyboard,
                t("settings.optiscaler.shortcut.apply_all"),
                t_args(
                    "settings.optiscaler.shortcut.confirm",
                    &[("key", key.as_ref())],
                ),
                t("settings.common.cancel"),
                t("settings.optiscaler.shortcut.apply_all"),
            ),
            window,
            cx,
            Self::apply_shortcut_to_all_games,
        );
    }

    fn apply_shortcut_to_all_games(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next_opt = self.config.shortcut_key.clone();
        let next_str = next_opt.clone().unwrap_or_default();
        let b = backend(cx);
        b.settings
            .update_app(|app| app.game.optiscaler.shortcut_key = next_str);
        self.global_shortcut = next_opt.clone();
        self.key_capture
            .update(cx, |k, cx| k.set_inherited(next_opt.clone(), cx));
        let key_name = vk_display_name(next_opt.as_deref().unwrap_or(""));
        let task = irori_ui::run(cx, async move {
            b.sync_global_optiscaler_shortcut(next_opt).await
        });
        cx.spawn_in(window, async move |_, cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(_) => window.push_notification(
                    Notification::success(t_args(
                        "settings.optiscaler.shortcut.applied_all",
                        &[("key", key_name.as_ref())],
                    )),
                    cx,
                ),
                Err(e) => window.push_notification(
                    Notification::error(error_text(&e)).title(t("settings.optiscaler.failed")),
                    cx,
                ),
            });
        })
        .detach();
        cx.notify();
    }
}
